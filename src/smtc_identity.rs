//! Explicit Windows AppUserModelID (`Bong.SoundCloud.Desktop`), Start Menu `.lnk` identity
//! registration, multi-size `.ico` encoder from embedded `assets/bong_icon.png`, and Win32
//! `HICON` builder so Windows 11 Quick Settings / SMTC, Taskbar, and System Tray display
//! **"Bông"** and its frameless pink cloud-wave icon cleanly.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use image::imageops::FilterType;
use image::{ImageFormat, RgbaImage};

pub const APP_USER_MODEL_ID: &str = "Bong.SoundCloud.Desktop";
pub const APP_DISPLAY_NAME: &str = "Bông";
pub const ICO_SIZES: &[u32] = &[16, 24, 32, 48, 64, 128, 256];

const BONG_ICON_PNG: &[u8] = include_bytes!("../assets/bong_icon.png");

fn source_icon_rgba() -> &'static RgbaImage {
    static SOURCE: OnceLock<RgbaImage> = OnceLock::new();
    SOURCE.get_or_init(|| {
        let mut img = image::load_from_memory_with_format(BONG_ICON_PNG, ImageFormat::Png)
            .map(|d| d.to_rgba8())
            .unwrap_or_else(|_| RgbaImage::new(1, 1));
        // Clear stale RGB on fully transparent pixels so downscaling never bleeds fringe colors.
        for px in img.pixels_mut() {
            if px.0[3] == 0 {
                px.0 = [0, 0, 0, 0];
            }
        }
        img
    })
}

/// Downscales Bông's embedded `assets/bong_icon.png` to `size x size` straight RGBA8.
/// Performs resizing in premultiplied alpha space so semi-transparent edges have zero
/// dark/white halo on Windows 11 dark and light taskbars.
pub fn render_app_icon_rgba(size: u32) -> Vec<u8> {
    let dim = size.clamp(1, 256);
    let src = source_icon_rgba();
    if src.width() == dim && src.height() == dim {
        return src.as_raw().clone();
    }

    let mut premul = RgbaImage::new(src.width(), src.height());
    for (dst_px, src_px) in premul.pixels_mut().zip(src.pixels()) {
        let [r, g, b, a] = src_px.0;
        if a == 0 {
            dst_px.0 = [0, 0, 0, 0];
        } else {
            let a16 = u16::from(a);
            dst_px.0 = [
                ((u16::from(r) * a16 + 127) / 255) as u8,
                ((u16::from(g) * a16 + 127) / 255) as u8,
                ((u16::from(b) * a16 + 127) / 255) as u8,
                a,
            ];
        }
    }

    let resized = image::imageops::resize(&premul, dim, dim, FilterType::Lanczos3);
    let mut out = Vec::with_capacity((dim * dim * 4) as usize);
    for px in resized.pixels() {
        let [rp, gp, bp, a] = px.0;
        if a == 0 {
            out.extend_from_slice(&[0, 0, 0, 0]);
        } else {
            let a32 = u32::from(a);
            let half = a32 / 2;
            // Clamp premultiplied channels to `a` to suppress Lanczos ringing overshoot.
            let r = ((u32::from(rp.min(a)) * 255 + half) / a32).min(255) as u8;
            let g = ((u32::from(gp.min(a)) * 255 + half) / a32).min(255) as u8;
            let b = ((u32::from(bp.min(a)) * 255 + half) / a32).min(255) as u8;
            out.extend_from_slice(&[r, g, b, a]);
        }
    }
    out
}

/// Encodes a valid multi-size `.ico` file from `assets/bong_icon.png`:
/// - Sizes `< 256` use 32-bit BGRA BMP-DIB + 1-bpp alpha-derived AND mask.
/// - Size `256` embeds the lossless 256x256 PNG directly (standard Vista+ ICO format).
pub fn encode_ico(sizes: &[u32]) -> Vec<u8> {
    let count = sizes.len().min(u16::MAX as usize);
    let header_len = 6 + count * 16;
    let mut out = Vec::with_capacity(header_len + count * 4096);

    // ICONDIR (6 bytes)
    out.extend_from_slice(&0u16.to_le_bytes()); // idReserved
    out.extend_from_slice(&1u16.to_le_bytes()); // idType = 1 (ICO)
    out.extend_from_slice(&(count as u16).to_le_bytes()); // idCount

    let src = source_icon_rgba();
    let mut payloads: Vec<Vec<u8>> = Vec::with_capacity(count);
    for &raw_size in sizes.iter().take(count) {
        let s = raw_size.clamp(1, 256);
        if s == 256 && src.width() == 256 && src.height() == 256 {
            payloads.push(BONG_ICON_PNG.to_vec());
            continue;
        }

        let rgba = render_app_icon_rgba(s);
        let side = s as usize;
        let xor_bytes = side * side * 4;
        let and_row_bytes = side.div_ceil(32) * 4;
        let and_bytes = and_row_bytes * side;
        let image_size = (xor_bytes + and_bytes) as u32;

        let mut entry = Vec::with_capacity(40 + xor_bytes + and_bytes);
        // BITMAPINFOHEADER (40 bytes)
        entry.extend_from_slice(&40u32.to_le_bytes()); // biSize
        entry.extend_from_slice(&(s as i32).to_le_bytes()); // biWidth
        entry.extend_from_slice(&((s * 2) as i32).to_le_bytes()); // biHeight (XOR + AND)
        entry.extend_from_slice(&1u16.to_le_bytes()); // biPlanes
        entry.extend_from_slice(&32u16.to_le_bytes()); // biBitCount
        entry.extend_from_slice(&0u32.to_le_bytes()); // biCompression = BI_RGB
        entry.extend_from_slice(&image_size.to_le_bytes()); // biSizeImage
        entry.extend_from_slice(&0i32.to_le_bytes()); // biXPelsPerMeter
        entry.extend_from_slice(&0i32.to_le_bytes()); // biYPelsPerMeter
        entry.extend_from_slice(&0u32.to_le_bytes()); // biClrUsed
        entry.extend_from_slice(&0u32.to_le_bytes()); // biClrImportant

        // Bottom-up BGRA XOR bitmap
        for row in (0..side).rev() {
            let row_start = row * side * 4;
            for col in 0..side {
                let p = &rgba[row_start + col * 4..row_start + col * 4 + 4];
                entry.push(p[2]); // B
                entry.push(p[1]); // G
                entry.push(p[0]); // R
                entry.push(p[3]); // A
            }
        }

        // Bottom-up 1-bpp AND mask (bit=1 where alpha==0 for crisp fallback transparency)
        let mut and_mask = vec![0u8; and_bytes];
        for (mask_row, src_row) in (0..side).rev().enumerate() {
            let row_start = src_row * side * 4;
            let mask_row_start = mask_row * and_row_bytes;
            for col in 0..side {
                if rgba[row_start + col * 4 + 3] == 0 {
                    and_mask[mask_row_start + (col / 8)] |= 0x80 >> (col % 8);
                }
            }
        }
        entry.extend_from_slice(&and_mask);
        payloads.push(entry);
    }

    let mut offset = header_len as u32;
    for (&raw_size, payload) in sizes.iter().take(count).zip(&payloads) {
        let s = raw_size.clamp(1, 256);
        let dim_byte = if s >= 256 { 0u8 } else { s as u8 };
        let res_len = payload.len() as u32;

        out.push(dim_byte); // bWidth
        out.push(dim_byte); // bHeight
        out.push(0); // bColorCount
        out.push(0); // bReserved
        out.extend_from_slice(&1u16.to_le_bytes()); // wPlanes
        out.extend_from_slice(&32u16.to_le_bytes()); // wBitCount
        out.extend_from_slice(&res_len.to_le_bytes()); // dwBytesInRes
        out.extend_from_slice(&offset.to_le_bytes()); // dwImageOffset

        offset += res_len;
    }

    for payload in payloads {
        out.extend_from_slice(&payload);
    }
    out
}

pub fn resolve_icon_path() -> PathBuf {
    if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
        let trimmed = local_app_data.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed).join("bong").join("bong.ico");
        }
    }
    PathBuf::from("bong.ico")
}

pub fn start_menu_shortcut_path_from_appdata(appdata: &str) -> Option<PathBuf> {
    let trimmed = appdata.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(
        PathBuf::from(trimmed)
            .join("Microsoft")
            .join("Windows")
            .join("Start Menu")
            .join("Programs")
            .join(format!("{APP_DISPLAY_NAME}.lnk")),
    )
}

pub fn resolve_start_menu_shortcut_path() -> Option<PathBuf> {
    let appdata = std::env::var("APPDATA").ok()?;
    start_menu_shortcut_path_from_appdata(&appdata)
}

/// Writes `ico_bytes` to `path` only when the file is missing or its contents differ.
/// Returns `Ok(true)` if written, `Ok(false)` if unchanged.
pub fn write_ico_if_needed(path: &Path, ico_bytes: &[u8]) -> std::io::Result<bool> {
    if let Ok(existing) = std::fs::read(path) {
        if existing == ico_bytes {
            return Ok(false);
        }
    }
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, ico_bytes)?;
    Ok(true)
}

pub fn aumid_registry_subkey(aumid: &str) -> String {
    format!(r"Software\Classes\AppUserModelId\{aumid}")
}

pub fn encode_utf16_nul_bytes(value: &str) -> Vec<u8> {
    let mut bytes = Vec::with_capacity((value.len() + 1) * 2);
    for unit in value.encode_utf16().chain(std::iter::once(0u16)) {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    bytes
}

#[cfg(windows)]
fn to_wide_nul(value: &std::ffi::OsStr) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    value.encode_wide().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
fn wide_buf_to_string(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len])
}

#[cfg(windows)]
fn normalize_windows_path(p: &Path) -> String {
    let raw = p.to_string_lossy();
    let trimmed = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
    trimmed.replace('/', r"\").to_ascii_lowercase()
}

#[cfg(windows)]
struct ComInitGuard {
    should_uninit: bool,
}

#[cfg(windows)]
impl Drop for ComInitGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            // SAFETY: Paired with a successful `CoInitializeEx` on this thread.
            unsafe { windows::Win32::System::Com::CoUninitialize() };
        }
    }
}

/// Ensures `shortcut_path` exists and points to `target_exe` with `icon_path` (index 0) and
/// `PKEY_AppUserModel_ID = aumid`. Returns `Ok(true)` if written/updated, `Ok(false)` if unchanged.
#[cfg(windows)]
pub fn ensure_start_menu_shortcut(
    shortcut_path: &Path,
    target_exe: &Path,
    icon_path: &Path,
    aumid: &str,
) -> Result<bool, String> {
    use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
    use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        IPersistFile, STGM_READ,
    };
    use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
    use windows::Win32::UI::Shell::{IShellLinkW, SLGP_RAWPATH, ShellLink};
    use windows::core::{BSTR, Interface, PCWSTR, PROPVARIANT};

    // SAFETY: Standard STA COM initialization for shell link interfaces on the calling thread.
    let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let _com_guard = if hr.is_ok() {
        ComInitGuard {
            should_uninit: true,
        }
    } else if hr == RPC_E_CHANGED_MODE {
        ComInitGuard {
            should_uninit: false,
        }
    } else {
        return Err(format!("CoInitializeEx failed: {hr:?}"));
    };

    let lnk_w = to_wide_nul(shortcut_path.as_os_str());
    let expected_exe = normalize_windows_path(target_exe);
    let expected_icon = normalize_windows_path(icon_path);

    // Check if an existing shortcut already matches target exe, icon, and AUMID.
    if shortcut_path.exists() {
        // SAFETY: Valid COM interfaces created in STA/MTA with properly sized UTF-16 buffers.
        let already_matches = unsafe {
            let check = (|| -> windows::core::Result<bool> {
                let existing: IShellLinkW =
                    CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
                let persist: IPersistFile = existing.cast()?;
                persist.Load(PCWSTR(lnk_w.as_ptr()), STGM_READ)?;

                let mut path_buf = [0u16; 1024];
                existing.GetPath(
                    &mut path_buf,
                    std::ptr::null_mut(),
                    SLGP_RAWPATH.0 as u32,
                )?;
                let cur_exe = normalize_windows_path(Path::new(&wide_buf_to_string(&path_buf)));

                let mut icon_buf = [0u16; 1024];
                let mut icon_idx = -1i32;
                existing.GetIconLocation(&mut icon_buf, &mut icon_idx)?;
                let cur_icon = normalize_windows_path(Path::new(&wide_buf_to_string(&icon_buf)));

                let props: IPropertyStore = existing.cast()?;
                let pv = props.GetValue(&PKEY_AppUserModel_ID)?;
                let cur_aumid = BSTR::try_from(&pv).ok().map(|b| b.to_string());

                Ok(cur_exe == expected_exe
                    && cur_icon == expected_icon
                    && icon_idx == 0
                    && cur_aumid.as_deref() == Some(aumid))
            })();
            check.unwrap_or(false)
        };
        if already_matches {
            return Ok(false);
        }
    }

    if let Some(parent) = shortcut_path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("create_dir_all({}): {e}", parent.display()))?;
    }

    let exe_w = to_wide_nul(target_exe.as_os_str());
    let icon_w = to_wide_nul(icon_path.as_os_str());
    let desc_w = to_wide_nul(std::ffi::OsStr::new(APP_DISPLAY_NAME));
    let work_dir_w = target_exe
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| to_wide_nul(p.as_os_str()));

    // SAFETY: All pointers are NUL-terminated UTF-16 slices live for the duration of the COM calls.
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)
            .map_err(|e| format!("CoCreateInstance(ShellLink) failed: {e}"))?;
        link.SetPath(PCWSTR(exe_w.as_ptr()))
            .map_err(|e| format!("IShellLinkW::SetPath failed: {e}"))?;
        if let Some(ref wd) = work_dir_w {
            link.SetWorkingDirectory(PCWSTR(wd.as_ptr()))
                .map_err(|e| format!("IShellLinkW::SetWorkingDirectory failed: {e}"))?;
        }
        link.SetDescription(PCWSTR(desc_w.as_ptr()))
            .map_err(|e| format!("IShellLinkW::SetDescription failed: {e}"))?;
        link.SetIconLocation(PCWSTR(icon_w.as_ptr()), 0)
            .map_err(|e| format!("IShellLinkW::SetIconLocation failed: {e}"))?;

        let props: IPropertyStore = link
            .cast()
            .map_err(|e| format!("QueryInterface(IPropertyStore) failed: {e}"))?;
        let propvar = PROPVARIANT::from(aumid);
        props
            .SetValue(&PKEY_AppUserModel_ID, &propvar)
            .map_err(|e| format!("IPropertyStore::SetValue(AUMID) failed: {e}"))?;
        props
            .Commit()
            .map_err(|e| format!("IPropertyStore::Commit failed: {e}"))?;

        let persist: IPersistFile = link
            .cast()
            .map_err(|e| format!("QueryInterface(IPersistFile) failed: {e}"))?;
        persist
            .Save(PCWSTR(lnk_w.as_ptr()), true)
            .map_err(|e| format!("IPersistFile::Save failed: {e}"))?;
    }

    Ok(true)
}

#[cfg(windows)]
pub fn create_app_hicon(px: i32) -> Option<windows::Win32::UI::WindowsAndMessaging::HICON> {
    use std::mem::size_of;
    use windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS,
        DeleteObject, HDC,
    };
    use windows::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, ICONINFO};

    let side = px.clamp(16, 256);
    let rgba = render_app_icon_rgba(side as u32);
    // SAFETY: `CreateDIBSection`, `CreateBitmap`, and `CreateIconIndirect` receive valid headers/buffers
    // matching `side x side`, and both temporary bitmaps are deleted immediately afterwards.
    unsafe {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: side,
                biHeight: -side,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let color =
            CreateDIBSection(HDC::default(), &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        if bits.is_null() {
            let _ = DeleteObject(color);
            return None;
        }
        let dim = side as usize;
        let dst = std::slice::from_raw_parts_mut(bits as *mut u32, dim * dim);
        let row_bytes = dim.div_ceil(16) * 2;
        let mut mask_bits = vec![0u8; row_bytes * dim];
        for row in 0..dim {
            let row_px = row * dim;
            let mask_row = row * row_bytes;
            for col in 0..dim {
                let idx = (row_px + col) * 4;
                let (r, g, b, a) = (rgba[idx], rgba[idx + 1], rgba[idx + 2], rgba[idx + 3]);
                dst[row_px + col] = (u32::from(a) << 24)
                    | (u32::from(r) << 16)
                    | (u32::from(g) << 8)
                    | u32::from(b);
                if a == 0 {
                    mask_bits[mask_row + (col / 8)] |= 0x80 >> (col % 8);
                }
            }
        }
        let mask = CreateBitmap(side, side, 1, 1, Some(mask_bits.as_ptr().cast()));
        let icon = CreateIconIndirect(&ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask,
            hbmColor: color,
        })
        .ok();
        let _ = DeleteObject(color);
        let _ = DeleteObject(mask);
        icon
    }
}

/// Registers the process explicit AppUserModelID, writes the multi-size `%LOCALAPPDATA%\bong\bong.ico`,
/// creates/updates the Start Menu `.lnk` shortcut with `PKEY_AppUserModel_ID` (required by Windows 11
/// SMTC for unpackaged Win32 apps), and updates HKCU `AppUserModelId` metadata as a fallback.
/// Must run at the very start of `main()` before creating any window or SMTC worker.
#[cfg(windows)]
pub fn register_process_aumid_and_icon() {
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey,
        RegCreateKeyExW, RegSetValueExW,
    };
    use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
    use windows::core::PCWSTR;

    let aumid_w = to_wide_nul(std::ffi::OsStr::new(APP_USER_MODEL_ID));
    // SAFETY: `aumid_w` is NUL-terminated UTF-16.
    if let Err(err) = unsafe { SetCurrentProcessExplicitAppUserModelID(PCWSTR(aumid_w.as_ptr())) } {
        tracing::warn!("SetCurrentProcessExplicitAppUserModelID failed: {err}");
    }

    let icon_path = resolve_icon_path();
    let ico_bytes = encode_ico(ICO_SIZES);
    if let Err(err) = write_ico_if_needed(&icon_path, &ico_bytes) {
        tracing::warn!(
            "Failed to write SMTC app icon at {}: {err}",
            icon_path.display()
        );
    }

    if let (Some(shortcut_path), Ok(exe_path)) =
        (resolve_start_menu_shortcut_path(), std::env::current_exe())
    {
        match ensure_start_menu_shortcut(&shortcut_path, &exe_path, &icon_path, APP_USER_MODEL_ID) {
            Ok(true) => tracing::info!(
                "Updated Start Menu SMTC shortcut at {}",
                shortcut_path.display()
            ),
            Ok(false) => {}
            Err(err) => tracing::warn!(
                "Failed to register Start Menu SMTC shortcut at {}: {err}",
                shortcut_path.display()
            ),
        }
    }

    let subkey = aumid_registry_subkey(APP_USER_MODEL_ID);
    let subkey_w = to_wide_nul(std::ffi::OsStr::new(&subkey));
    let mut hkey = HKEY::default();
    // SAFETY: `subkey_w` is NUL-terminated UTF-16 and `hkey` receives the opened HKCU handle.
    let open_res = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey_w.as_ptr()),
            0,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut hkey,
            None,
        )
    };
    if open_res.is_err() {
        tracing::warn!("RegCreateKeyExW for AUMID failed: {open_res:?}");
        return;
    }

    let set_reg_sz = |name: &str, value: &str| {
        let name_w = to_wide_nul(std::ffi::OsStr::new(name));
        let data = encode_utf16_nul_bytes(value);
        // SAFETY: `hkey` is a valid open HKCU registry handle and `data` includes the trailing UTF-16 NUL.
        let res = unsafe { RegSetValueExW(hkey, PCWSTR(name_w.as_ptr()), 0, REG_SZ, Some(&data)) };
        if res.is_err() {
            tracing::warn!("RegSetValueExW({name}) failed: {res:?}");
        }
    };

    set_reg_sz("DisplayName", APP_DISPLAY_NAME);
    set_reg_sz("IconUri", &icon_path.to_string_lossy());

    // SAFETY: `hkey` was opened by `RegCreateKeyExW` above.
    let _ = unsafe { RegCloseKey(hkey) };
}

#[cfg(not(windows))]
pub fn register_process_aumid_and_icon() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_icon_decodes_as_256x256_pink_cloud_with_transparent_corners() {
        let src = source_icon_rgba();
        assert_eq!((src.width(), src.height()), (256, 256));
        assert_eq!(src.get_pixel(0, 0).0, [0, 0, 0, 0]);
        let center = src.get_pixel(128, 128).0;
        assert_eq!(center[3], 255, "center of icon must be opaque");
        assert!(
            center[0] > 180 && center[2] > 100,
            "expected pink cloud center pixel, got {center:?}"
        );

        let small = render_app_icon_rgba(24);
        assert_eq!(small.len(), 24 * 24 * 4);
        assert_eq!(&small[0..4], &[0, 0, 0, 0]);
        assert!(
            small.as_chunks::<4>().0.iter().any(|p| p[3] == 255),
            "24px downscale must retain opaque pixels"
        );
        assert!(
            small
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[3] == 0)
                .all(|p| p[0] == 0 && p[1] == 0 && p[2] == 0),
            "transparent pixels must have zeroed RGB to avoid fringe"
        );
    }

    #[test]
    fn ico_encoder_produces_valid_multi_size_header_and_payload() {
        let ico = encode_ico(ICO_SIZES);

        // ICONDIR
        assert_eq!(u16::from_le_bytes([ico[0], ico[1]]), 0);
        assert_eq!(u16::from_le_bytes([ico[2], ico[3]]), 1);
        assert_eq!(u16::from_le_bytes([ico[4], ico[5]]), ICO_SIZES.len() as u16);

        let mut expected_offset = 6 + ICO_SIZES.len() * 16;
        for (idx, &size) in ICO_SIZES.iter().enumerate() {
            let entry = &ico[6 + idx * 16..6 + (idx + 1) * 16];
            let expected_dim = if size >= 256 { 0u8 } else { size as u8 };
            assert_eq!(entry[0], expected_dim);
            assert_eq!(entry[1], expected_dim);
            assert_eq!(u16::from_le_bytes([entry[4], entry[5]]), 1);
            assert_eq!(u16::from_le_bytes([entry[6], entry[7]]), 32);

            let bytes_in_res = u32::from_le_bytes(entry[8..12].try_into().unwrap()) as usize;
            let offset = u32::from_le_bytes(entry[12..16].try_into().unwrap()) as usize;
            assert_eq!(offset, expected_offset);

            if size == 256 {
                let png = &ico[offset..offset + bytes_in_res];
                assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
                let decoded =
                    image::load_from_memory_with_format(png, ImageFormat::Png).expect("valid PNG");
                assert_eq!((decoded.width(), decoded.height()), (256, 256));
            } else {
                let and_row = (size as usize).div_ceil(32) * 4;
                let expected_res =
                    40 + (size as usize * size as usize * 4) + (and_row * size as usize);
                assert_eq!(bytes_in_res, expected_res);

                let dib = &ico[offset..offset + 40];
                assert_eq!(u32::from_le_bytes(dib[0..4].try_into().unwrap()), 40);
                assert_eq!(i32::from_le_bytes(dib[4..8].try_into().unwrap()), size as i32);
                assert_eq!(
                    i32::from_le_bytes(dib[8..12].try_into().unwrap()),
                    (size * 2) as i32
                );
                assert_eq!(u16::from_le_bytes(dib[14..16].try_into().unwrap()), 32);

                let xor_len = size as usize * size as usize * 4;
                let xor_pixels = &ico[offset + 40..offset + 40 + xor_len];
                assert!(
                    xor_pixels.as_chunks::<4>().0.iter().any(|p| p[3] == 255),
                    "expected opaque center pixels in {size}px icon"
                );
                assert!(
                    xor_pixels.as_chunks::<4>().0.iter().any(|p| p[3] == 0),
                    "expected transparent corners in {size}px icon"
                );
                let and_mask = &ico[offset + 40 + xor_len..offset + bytes_in_res];
                assert!(
                    and_mask.iter().any(|&b| b != 0),
                    "expected AND mask transparent bits set in {size}px icon"
                );
            }

            expected_offset += bytes_in_res;
        }
        assert_eq!(ico.len(), expected_offset);
    }

    #[test]
    fn start_menu_shortcut_path_resolves_under_programs_folder() {
        assert_eq!(start_menu_shortcut_path_from_appdata("   "), None);
        let path = start_menu_shortcut_path_from_appdata(r"C:\Users\demo\AppData\Roaming")
            .expect("shortcut path");
        assert_eq!(
            path,
            PathBuf::from(r"C:\Users\demo\AppData\Roaming")
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs")
                .join("Bông.lnk")
        );
    }

    #[test]
    fn write_ico_if_needed_skips_unchanged_and_rewrites_on_diff() {
        let dir = std::env::temp_dir().join(format!(
            "bong_smtc_ico_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let path = dir.join("nested").join("bong.ico");
        let ico = encode_ico(&[16, 32]);

        assert!(write_ico_if_needed(&path, &ico).expect("initial write"));
        assert!(!write_ico_if_needed(&path, &ico).expect("unchanged skip"));

        let mut modified = ico.clone();
        modified.push(0xAA);
        assert!(write_ico_if_needed(&path, &modified).expect("rewrite on diff"));
        assert_eq!(std::fs::read(&path).expect("read back"), modified);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn aumid_subkey_and_utf16_nul_encoding_preserve_vietnamese() {
        assert_eq!(
            aumid_registry_subkey(APP_USER_MODEL_ID),
            r"Software\Classes\AppUserModelId\Bong.SoundCloud.Desktop"
        );
        let bytes = encode_utf16_nul_bytes(APP_DISPLAY_NAME);
        assert!(bytes.len() >= 2 && bytes.len().is_multiple_of(2));
        let units: Vec<u16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        assert_eq!(units.last().copied(), Some(0));
        assert_eq!(
            String::from_utf16(&units[..units.len() - 1]).unwrap(),
            "Bông"
        );
    }

    #[cfg(windows)]
    #[test]
    fn ensure_start_menu_shortcut_is_idempotent_and_updates_on_change() {
        let dir = std::env::temp_dir().join(format!(
            "bong_smtc_lnk_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let shortcut = dir.join("Programs").join("Bông.lnk");
        let exe_a = std::env::current_exe().expect("current exe");
        let icon_a = dir.join("bong.ico");
        let ico = encode_ico(&[16, 32]);
        std::fs::write(&icon_a, &ico).expect("write ico");

        assert!(
            ensure_start_menu_shortcut(&shortcut, &exe_a, &icon_a, APP_USER_MODEL_ID)
                .expect("create shortcut")
        );
        assert!(shortcut.exists());

        // Second call with identical target/icon/AUMID must be a no-op.
        assert!(
            !ensure_start_menu_shortcut(&shortcut, &exe_a, &icon_a, APP_USER_MODEL_ID)
                .expect("idempotent skip")
        );

        // Changing icon path or AUMID must rewrite the shortcut.
        let icon_b = dir.join("bong_v2.ico");
        std::fs::write(&icon_b, &ico).expect("write ico v2");
        assert!(
            ensure_start_menu_shortcut(&shortcut, &exe_a, &icon_b, APP_USER_MODEL_ID)
                .expect("rewrite on icon diff")
        );
        assert!(
            !ensure_start_menu_shortcut(&shortcut, &exe_a, &icon_b, APP_USER_MODEL_ID)
                .expect("idempotent after icon update")
        );
        assert!(
            ensure_start_menu_shortcut(&shortcut, &exe_a, &icon_b, "Bong.Test.Updated")
                .expect("rewrite on AUMID diff")
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn create_app_hicon_builds_and_destroys_cleanly() {
        let icon = create_app_hicon(32).expect("HICON creation should succeed");
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::DestroyIcon(icon);
        }
    }

    #[test]
    fn assets_bong_ico_matches_embedded_png() {
        let ico_path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("assets")
            .join("bong.ico");
        let expected = encode_ico(ICO_SIZES);
        if std::env::var_os("BONG_REGEN_ICO").is_some() {
            std::fs::write(&ico_path, &expected).expect("write assets/bong.ico");
        }
        let on_disk = std::fs::read(&ico_path).expect("assets/bong.ico must exist");
        assert_eq!(
            on_disk, expected,
            "assets/bong.ico is out of sync with assets/bong_icon.png"
        );
    }
}
