pub mod webview;

use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};

use tracing::warn;

pub use webview::spawn_soundcloud_signin;

const AUTH_FILE_NAME: &str = "auth.bin";
const AUTH_TEMP_FILE_NAME: &str = "auth.bin.part";
const WEBVIEW_DATA_DIR_NAME: &str = "webview2_auth";

/// Redacted OAuth token wrapper that never prints its inner value in `Debug`/`Display`
/// and volatile-zeroizes its heap buffer on drop.
#[derive(Clone, PartialEq, Eq)]
pub struct SecretToken(String);

impl SecretToken {
    /// Trims surrounding whitespace and rejects empty tokens or strings containing
    /// non-ASCII/whitespace/control characters that cannot safely appear in an `Authorization` header.
    pub fn new(raw: impl Into<String>) -> Option<Self> {
        let mut s = raw.into();
        let trimmed = s.trim();
        if trimmed.is_empty() || !trimmed.bytes().all(|b| b.is_ascii_graphic()) {
            zeroize_string(&mut s);
            return None;
        }
        if trimmed.len() == s.len() {
            Some(Self(s))
        } else {
            let clean = trimmed.to_string();
            zeroize_string(&mut s);
            Some(Self(clean))
        }
    }

    /// Validates a cookie value token (such as `datadome`): non-empty ASCII-graphic bytes
    /// with no `;` separator so it cannot inject extra cookies into a `Cookie` header.
    pub fn new_cookie_value(raw: impl Into<String>) -> Option<Self> {
        let mut s = raw.into();
        let trimmed = s.trim();
        if trimmed.is_empty()
            || !trimmed
                .bytes()
                .all(|b| b.is_ascii_graphic() && b != b';')
        {
            zeroize_string(&mut s);
            return None;
        }
        if trimmed.len() == s.len() {
            Some(Self(s))
        } else {
            let clean = trimmed.to_string();
            zeroize_string(&mut s);
            Some(Self(clean))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SecretToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretToken([REDACTED])")
    }
}

impl fmt::Display for SecretToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[REDACTED]")
    }
}

impl Drop for SecretToken {
    fn drop(&mut self) {
        zeroize_string(&mut self.0);
    }
}

fn zeroize_bytes(bytes: &mut [u8]) {
    // SAFETY: Each element is within `bytes` and `AtomicU8` has size/align 1, so volatile writes
    // overwrite the buffer without leaving a dead store optimized away by LLVM.
    let ptr = bytes.as_mut_ptr();
    for i in 0..bytes.len() {
        unsafe {
            let cell = &*(ptr.add(i).cast::<AtomicU8>());
            cell.store(0, Ordering::SeqCst);
        }
    }
    std::sync::atomic::compiler_fence(Ordering::SeqCst);
}

fn zeroize_string(s: &mut String) {
    // SAFETY: Overwriting UTF-8 bytes with ASCII `0x00` keeps valid UTF-8 before `clear()`.
    unsafe {
        zeroize_bytes(s.as_bytes_mut());
    }
    s.clear();
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthCredentials {
    pub oauth_token: SecretToken,
    pub datadome: Option<SecretToken>,
}

impl AuthCredentials {
    pub fn new(oauth_token: SecretToken, datadome: Option<SecretToken>) -> Self {
        Self {
            oauth_token,
            datadome,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignInResult {
    Success(AuthCredentials),
    Cancelled,
    Unavailable(String),
    Failed(String),
}

pub fn default_data_dir() -> PathBuf {
    if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
        let trimmed = local_app_data.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed).join("bong");
        }
    }
    PathBuf::from(".")
}

pub fn auth_file_path(data_dir: &Path) -> PathBuf {
    data_dir.join(AUTH_FILE_NAME)
}

pub fn webview_data_dir(data_dir: &Path) -> PathBuf {
    data_dir.join(WEBVIEW_DATA_DIR_NAME)
}

#[cfg(windows)]
pub fn dpapi_encrypt(plaintext: &[u8]) -> io::Result<Vec<u8>> {
    use core::ffi::c_void;
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData,
    };

    if plaintext.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "cannot encrypt empty token",
        ));
    }
    let len = u32::try_from(plaintext.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "plaintext too large"))?;
    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: len,
        pbData: plaintext.as_ptr().cast_mut(),
    };
    let mut out_blob = CRYPT_INTEGER_BLOB::default();

    // SAFETY: `in_blob` points to valid `plaintext` bytes; `out_blob` is allocated by DPAPI
    // and unconditionally released below via `LocalFree`.
    let ok = unsafe {
        CryptProtectData(
            &in_blob,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
    };
    if let Err(err) = ok {
        if !out_blob.pbData.is_null() {
            unsafe {
                let _ = LocalFree(HLOCAL(out_blob.pbData.cast::<c_void>()));
            }
        }
        return Err(io::Error::other(format!("CryptProtectData failed: {err}")));
    }

    let encrypted = if out_blob.pbData.is_null() || out_blob.cbData == 0 {
        Vec::new()
    } else {
        // SAFETY: `out_blob.pbData` holds `out_blob.cbData` valid bytes until `LocalFree`.
        unsafe { std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize) }.to_vec()
    };
    if !out_blob.pbData.is_null() {
        // SAFETY: `out_blob.pbData` was allocated by `CryptProtectData`.
        unsafe {
            let _ = LocalFree(HLOCAL(out_blob.pbData.cast::<c_void>()));
        }
    }
    if encrypted.is_empty() {
        return Err(io::Error::other("CryptProtectData returned empty buffer"));
    }
    Ok(encrypted)
}

#[cfg(not(windows))]
pub fn dpapi_encrypt(_plaintext: &[u8]) -> io::Result<Vec<u8>> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "DPAPI encryption is only supported on Windows",
    ))
}

#[cfg(windows)]
pub fn dpapi_decrypt(ciphertext: &[u8]) -> io::Result<Vec<u8>> {
    use core::ffi::c_void;
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptUnprotectData,
    };

    if ciphertext.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "cannot decrypt empty buffer",
        ));
    }
    let len = u32::try_from(ciphertext.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "ciphertext too large"))?;
    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: len,
        pbData: ciphertext.as_ptr().cast_mut(),
    };
    let mut out_blob = CRYPT_INTEGER_BLOB::default();

    // SAFETY: `in_blob` points to `ciphertext`; `out_blob` is allocated by DPAPI and zeroized +
    // released via `LocalFree` before returning.
    let ok = unsafe {
        CryptUnprotectData(
            &in_blob,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
    };
    if let Err(err) = ok {
        if !out_blob.pbData.is_null() {
            unsafe {
                let _ = LocalFree(HLOCAL(out_blob.pbData.cast::<c_void>()));
            }
        }
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("CryptUnprotectData failed: {err}"),
        ));
    }

    let decrypted = if out_blob.pbData.is_null() || out_blob.cbData == 0 {
        Vec::new()
    } else {
        // SAFETY: `out_blob.pbData` holds `out_blob.cbData` valid bytes; zeroize before `LocalFree`.
        let slice =
            unsafe { std::slice::from_raw_parts_mut(out_blob.pbData, out_blob.cbData as usize) };
        let copy = slice.to_vec();
        zeroize_bytes(slice);
        copy
    };
    if !out_blob.pbData.is_null() {
        // SAFETY: `out_blob.pbData` was allocated by `CryptUnprotectData`.
        unsafe {
            let _ = LocalFree(HLOCAL(out_blob.pbData.cast::<c_void>()));
        }
    }
    if decrypted.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "CryptUnprotectData returned empty buffer",
        ));
    }
    Ok(decrypted)
}

#[cfg(not(windows))]
pub fn dpapi_decrypt(_ciphertext: &[u8]) -> io::Result<Vec<u8>> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "DPAPI decryption is only supported on Windows",
    ))
}

#[derive(serde::Serialize, serde::Deserialize)]
struct PersistedAuthPayload {
    oauth_token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    datadome: Option<String>,
}

fn parse_auth_payload(mut text: String) -> Option<AuthCredentials> {
    let trimmed = text.trim();
    if trimmed.starts_with('{') {
        let parsed = serde_json::from_str::<PersistedAuthPayload>(trimmed);
        zeroize_string(&mut text);
        let mut payload = parsed.ok()?;
        let oauth_raw = std::mem::take(&mut payload.oauth_token);
        let datadome_raw = payload.datadome.take();
        let Some(oauth_token) = SecretToken::new(oauth_raw) else {
            if let Some(mut dd) = datadome_raw {
                zeroize_string(&mut dd);
            }
            return None;
        };
        let datadome = datadome_raw.and_then(SecretToken::new_cookie_value);
        return Some(AuthCredentials {
            oauth_token,
            datadome,
        });
    }
    // Backward compatibility: legacy auth.bin stored raw oauth_token plaintext.
    let oauth_token = SecretToken::new(text)?;
    Some(AuthCredentials {
        oauth_token,
        datadome: None,
    })
}

pub fn save_auth_at(path: &Path, creds: &AuthCredentials) -> io::Result<()> {
    let oauth_secret = SecretToken::new(creds.oauth_token.as_str())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid oauth_token"))?;
    let datadome_secret = creds
        .datadome
        .as_ref()
        .and_then(|d| SecretToken::new_cookie_value(d.as_str()));
    let mut payload = PersistedAuthPayload {
        oauth_token: oauth_secret.as_str().to_string(),
        datadome: datadome_secret.as_ref().map(|d| d.as_str().to_string()),
    };
    let mut json = serde_json::to_string(&payload)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidInput, err))?;
    zeroize_string(&mut payload.oauth_token);
    if let Some(ref mut dd) = payload.datadome {
        zeroize_string(dd);
    }
    let encrypted = dpapi_encrypt(json.as_bytes());
    zeroize_string(&mut json);
    let encrypted = encrypted?;

    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;

    let temp_path = parent.join(AUTH_TEMP_FILE_NAME);
    let write_res = (|| -> io::Result<()> {
        let mut file = fs::File::create(&temp_path)?;
        file.write_all(&encrypted)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp_path, path)?;
        Ok(())
    })();
    if write_res.is_err() {
        let _ = fs::remove_file(&temp_path);
    }
    write_res
}

pub fn load_saved_auth_at(path: &Path) -> io::Result<Option<AuthCredentials>> {
    let bytes = match fs::read(path) {
        Ok(b) => b,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => {
            warn!("Failed to read auth file at {}: {err}", path.display());
            return Ok(None);
        }
    };
    if bytes.is_empty() {
        warn!("Ignoring empty auth file at {}", path.display());
        return Ok(None);
    }
    let mut plaintext = match dpapi_decrypt(&bytes) {
        Ok(pt) => pt,
        Err(err) => {
            warn!("Ignoring unreadable auth file at {}: {err}", path.display());
            return Ok(None);
        }
    };
    let text = match String::from_utf8(std::mem::take(&mut plaintext)) {
        Ok(s) => s,
        Err(err) => {
            let mut bad = err.into_bytes();
            zeroize_bytes(&mut bad);
            warn!("Ignoring non-UTF-8 auth file at {}", path.display());
            return Ok(None);
        }
    };
    let creds = parse_auth_payload(text);
    if creds.is_none() {
        warn!("Ignoring malformed auth payload at {}", path.display());
    }
    Ok(creds)
}

pub fn save_token_at(path: &Path, token: &str) -> io::Result<()> {
    let secret = SecretToken::new(token)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid oauth_token"))?;
    save_auth_at(path, &AuthCredentials::new(secret, None))
}

pub fn load_saved_token_at(path: &Path) -> io::Result<Option<SecretToken>> {
    Ok(load_saved_auth_at(path)?.map(|creds| creds.oauth_token))
}

pub fn delete_saved_token_at(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
    }
}

pub fn clear_auth_data_at(data_dir: &Path) {
    let auth_path = auth_file_path(data_dir);
    if let Err(err) = delete_saved_token_at(&auth_path) {
        warn!("Failed to delete auth file {}: {err}", auth_path.display());
    }
    let wv_dir = webview_data_dir(data_dir);
    for attempt in 0..3 {
        match fs::remove_dir_all(&wv_dir) {
            Ok(()) => break,
            Err(err) if err.kind() == io::ErrorKind::NotFound => break,
            Err(err) if attempt < 2 => {
                std::thread::sleep(std::time::Duration::from_millis(80));
                let _ = err;
            }
            Err(err) => {
                warn!("Failed to remove WebView2 dir {}: {err}", wv_dir.display());
            }
        }
    }
}

pub fn load_saved_token() -> io::Result<Option<SecretToken>> {
    load_saved_token_at(&auth_file_path(&default_data_dir()))
}

pub fn save_token(token: &str) -> io::Result<()> {
    save_token_at(&auth_file_path(&default_data_dir()), token)
}

pub fn delete_saved_token() -> io::Result<()> {
    delete_saved_token_at(&auth_file_path(&default_data_dir()))
}

pub fn clear_auth_data() {
    clear_auth_data_at(&default_data_dir());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unique_test_dir(name: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        std::env::temp_dir().join(format!("bong_auth_test_{name}_{}_{nanos}", std::process::id()))
    }

    #[test]
    fn secret_token_redacts_debug_display_and_rejects_control_chars() {
        assert!(SecretToken::new("").is_none());
        assert!(SecretToken::new("   \t\n  ").is_none());
        assert!(SecretToken::new("tok\r\nX-Evil: 1").is_none());
        assert!(SecretToken::new("tok\0bad").is_none());
        assert!(SecretToken::new("oauth_token: 2-123456").is_none());
        assert!(SecretToken::new("2-123-tiếng-việt").is_none());
        assert!(SecretToken::new("\u{200b}2-123456").is_none());

        let tok = SecretToken::new("  2-123456-7890-AbCdEf  ").expect("valid token");
        assert_eq!(tok.as_str(), "2-123456-7890-AbCdEf");
        let dbg = format!("{tok:?}");
        let disp = format!("{tok}");
        assert!(!dbg.contains("123456"));
        assert!(!disp.contains("123456"));
        assert!(dbg.contains("REDACTED"));
        assert_eq!(disp, "[REDACTED]");

        assert!(SecretToken::new_cookie_value("").is_none());
        assert!(SecretToken::new_cookie_value("   ").is_none());
        assert!(SecretToken::new_cookie_value("dd\r\nEvil: 1").is_none());
        assert!(SecretToken::new_cookie_value("dd; other=1").is_none());
        assert!(SecretToken::new_cookie_value("dd with space").is_none());
        assert!(SecretToken::new_cookie_value("dd-tiếng-việt").is_none());
        let dd = SecretToken::new_cookie_value("  dd_token~AbC-123.XYZ  ").expect("valid datadome");
        assert_eq!(dd.as_str(), "dd_token~AbC-123.XYZ");
        assert!(!format!("{dd:?}").contains("dd_token"));
    }

    #[test]
    fn parse_auth_payload_is_backward_compatible_with_and_without_datadome() {
        // Legacy raw oauth_token string (pre-DataDome auth.bin)
        let legacy = parse_auth_payload("2-111111-222222-LegacyRawToken".to_string())
            .expect("legacy raw payload");
        assert_eq!(legacy.oauth_token.as_str(), "2-111111-222222-LegacyRawToken");
        assert_eq!(legacy.datadome, None);

        // JSON payload without datadome field
        let json_no_dd =
            parse_auth_payload(r#"{"oauth_token":"2-333333-444444-JsonNoDd"}"#.to_string())
                .expect("json without datadome");
        assert_eq!(json_no_dd.oauth_token.as_str(), "2-333333-444444-JsonNoDd");
        assert_eq!(json_no_dd.datadome, None);

        // JSON payload with valid datadome cookie
        let json_with_dd = parse_auth_payload(
            r#"{"oauth_token":"2-555555-666666-JsonWithDd","datadome":"dd~ValidCookie_123"}"#
                .to_string(),
        )
        .expect("json with datadome");
        assert_eq!(
            json_with_dd.oauth_token.as_str(),
            "2-555555-666666-JsonWithDd"
        );
        assert_eq!(
            json_with_dd.datadome.as_ref().map(SecretToken::as_str),
            Some("dd~ValidCookie_123")
        );

        // JSON payload with invalid datadome drops datadome cleanly while preserving valid oauth_token
        let json_bad_dd = parse_auth_payload(
            r#"{"oauth_token":"2-777777-888888-GoodOauth","datadome":"bad;injected=1"}"#.to_string(),
        )
        .expect("json with invalid datadome");
        assert_eq!(
            json_bad_dd.oauth_token.as_str(),
            "2-777777-888888-GoodOauth"
        );
        assert_eq!(json_bad_dd.datadome, None);

        // Malformed JSON object returns None
        assert!(parse_auth_payload("{not-valid-json".to_string()).is_none());
    }

    #[cfg(windows)]
    #[test]
    fn dpapi_roundtrip_and_corrupt_missing_auth_file_handling() {
        let plain = "2-999999-12345678-SecretTestToken";
        let dd_plain = "dd~SecretDataDomeCookie_987654";
        let cipher = dpapi_encrypt(plain.as_bytes()).expect("DPAPI encrypt");
        assert_ne!(cipher.as_slice(), plain.as_bytes());
        assert!(!String::from_utf8_lossy(&cipher).contains("SecretTestToken"));

        let decoded = dpapi_decrypt(&cipher).expect("DPAPI decrypt");
        assert_eq!(decoded, plain.as_bytes());

        let dir = unique_test_dir("roundtrip");
        let auth_path = auth_file_path(&dir);
        assert_eq!(load_saved_token_at(&auth_path).expect("missing"), None);
        assert_eq!(load_saved_auth_at(&auth_path).expect("missing auth"), None);

        // Legacy raw-token DPAPI blob must deserialize cleanly with datadome = None.
        fs::create_dir_all(&dir).expect("create test dir");
        fs::write(&auth_path, &cipher).expect("write legacy auth.bin");
        let legacy_loaded = load_saved_auth_at(&auth_path)
            .expect("load legacy auth")
            .expect("legacy creds");
        assert_eq!(legacy_loaded.oauth_token.as_str(), plain);
        assert_eq!(legacy_loaded.datadome, None);

        // Save with datadome and verify both secrets are encrypted on disk and round-trip cleanly.
        let creds_with_dd = AuthCredentials::new(
            SecretToken::new(plain).expect("oauth"),
            SecretToken::new_cookie_value(dd_plain),
        );
        save_auth_at(&auth_path, &creds_with_dd).expect("save_auth_at with datadome");
        let raw_disk_dd = fs::read(&auth_path).expect("read auth.bin with datadome");
        assert!(!String::from_utf8_lossy(&raw_disk_dd).contains("SecretTestToken"));
        assert!(!String::from_utf8_lossy(&raw_disk_dd).contains("SecretDataDomeCookie"));
        let loaded_dd = load_saved_auth_at(&auth_path)
            .expect("load_saved_auth_at with datadome")
            .expect("saved creds with datadome");
        assert_eq!(loaded_dd.oauth_token.as_str(), plain);
        assert_eq!(
            loaded_dd.datadome.as_ref().map(SecretToken::as_str),
            Some(dd_plain)
        );

        // Save without datadome via save_token_at and verify backward-compatible load.
        save_token_at(&auth_path, plain).expect("save_token_at");
        let raw_disk = fs::read(&auth_path).expect("read auth.bin");
        assert!(!String::from_utf8_lossy(&raw_disk).contains("SecretTestToken"));
        let loaded = load_saved_token_at(&auth_path)
            .expect("load_saved_token_at")
            .expect("saved token");
        assert_eq!(loaded.as_str(), plain);
        let loaded_no_dd = load_saved_auth_at(&auth_path)
            .expect("load_saved_auth_at without datadome")
            .expect("saved creds without datadome");
        assert_eq!(loaded_no_dd.oauth_token.as_str(), plain);
        assert_eq!(loaded_no_dd.datadome, None);

        // Corrupt auth.bin must return Ok(None) safely without crashing.
        fs::write(&auth_path, b"not-a-valid-dpapi-blob").expect("corrupt auth.bin");
        assert_eq!(load_saved_token_at(&auth_path).expect("corrupt"), None);
        assert_eq!(load_saved_auth_at(&auth_path).expect("corrupt auth"), None);

        // Clear auth data removes auth.bin (both oauth_token + datadome) and webview2_auth dir.
        save_auth_at(&auth_path, &creds_with_dd).expect("re-save before clear");
        let wv_dir = webview_data_dir(&dir);
        fs::create_dir_all(&wv_dir).expect("create wv dir");
        fs::write(wv_dir.join("dummy.txt"), b"x").expect("dummy file");
        clear_auth_data_at(&dir);
        assert!(!auth_path.exists());
        assert!(!wv_dir.exists());

        let _ = fs::remove_dir_all(&dir);
    }
}
