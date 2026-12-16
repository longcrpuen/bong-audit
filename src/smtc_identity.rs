//! Explicit Windows AppUserModelID (`Bong.SoundCloud.Desktop`), HKCU identity registration,
//! procedural multi-size `.ico` generator, and Win32 `HICON` builder so Windows 11 Quick Settings /
//! SMTC, Taskbar, and System Tray display **"Bông"** and its app icon cleanly.

use std::path::{Path, PathBuf};

pub const APP_USER_MODEL_ID: &str = "Bong.SoundCloud.Desktop";
pub const APP_DISPLAY_NAME: &str = "Bông";

/// Renders Bông's warm sunset squircle + cloud & 3-bar soundwave motif at `size x size` RGBA8.
/// Uses 4x4 supersampling so edges stay crisp at 16px, 32px, and 48px.
pub fn render_app_icon_rgba(size: u32) -> Vec<u8> {
    let dim = size.max(1) as usize;
    let mut rgba = vec![0u8; dim * dim * 4];
    let inv_dim = 1.0 / dim as f32;

    // Squircle SDF (superellipse n=4.2) in normalized [-1, 1] coords.
    let squircle_sdf = |nx: f32, ny: f32| -> f32 {
        let ax = (nx.abs() / 0.90).powf(4.2);
        let ay = (ny.abs() / 0.90).powf(4.2);
        (ax + ay).powf(1.0 / 4.2) - 1.0
    };

    // Rounded pill/capsule helper for the cloud base & sound bars in normalized [0, 1] coords.
    let inside_round_rect = |u: f32, v: f32, x0: f32, y0: f32, x1: f32, y1: f32, r: f32| -> bool {
        let cx = u.clamp(x0 + r, x1 - r);
        let cy = v.clamp(y0 + r, y1 - r);
        let dx = u - cx;
        let dy = v - cy;
        dx * dx + dy * dy <= r * r
    };

    let inside_circle = |u: f32, v: f32, cx: f32, cy: f32, r: f32| -> bool {
        let dx = u - cx;
        let dy = v - cy;
        dx * dx + dy * dy <= r * r
    };

    for y in 0..dim {
        for x in 0..dim {
            let mut acc_r = 0.0f32;
            let mut acc_g = 0.0f32;
            let mut acc_b = 0.0f32;
            let mut acc_a = 0.0f32;

            for sy in 0..4 {
                for sx in 0..4 {
                    let u = (x as f32 + (sx as f32 + 0.5) * 0.25) * inv_dim;
                    let v = (y as f32 + (sy as f32 + 0.5) * 0.25) * inv_dim;
                    let nx = u * 2.0 - 1.0;
                    let ny = v * 2.0 - 1.0;

                    if squircle_sdf(nx, ny) > 0.0 {
                        continue;
                    }

                    // Diagonal sunset gradient: #FF5500 -> #FF3048.
                    let gt = (u * 0.35 + v * 0.65).clamp(0.0, 1.0);
                    let bg_r = 255.0;
                    let bg_g = 85.0 + (48.0 - 85.0) * gt;
                    let bg_b = 0.0 + 72.0 * gt;

                    // Soft cloud puff silhouette in the upper-center, with 3 acoustic wave bars inside.
                    let in_cloud = inside_circle(u, v, 0.36, 0.53, 0.14)
                        || inside_circle(u, v, 0.50, 0.43, 0.185)
                        || inside_circle(u, v, 0.64, 0.54, 0.13)
                        || inside_round_rect(u, v, 0.24, 0.48, 0.76, 0.68, 0.10);

                    let in_bars = inside_round_rect(u, v, 0.36, 0.50, 0.42, 0.63, 0.028)
                        || inside_round_rect(u, v, 0.47, 0.42, 0.53, 0.63, 0.028)
                        || inside_round_rect(u, v, 0.58, 0.48, 0.64, 0.63, 0.028);

                    if in_cloud && !in_bars {
                        acc_r += 255.0;
                        acc_g += 250.0;
                        acc_b += 245.0;
                    } else if in_bars {
                        // Subtle warm coral cutout inside cloud so bars stay legible at 16px.
                        acc_r += bg_r * 0.92;
                        acc_g += bg_g * 0.92;
                        acc_b += bg_b * 0.92;
                    } else {
                        acc_r += bg_r;
                        acc_g += bg_g;
                        acc_b += bg_b;
                    }
                    acc_a += 255.0;
                }
            }

            let idx = (y * dim + x) * 4;
            let a = (acc_a / 16.0).round().clamp(0.0, 255.0) as u8;
            if a == 0 {
                rgba[idx..idx + 4].fill(0);
            } else {
                // Convert accumulated premultiplied RGB back to straight RGBA8 for Win32/winit.
                let inv_samples = 1.0 / acc_a;
                rgba[idx] = ((acc_r * inv_samples) * 255.0).round().clamp(0.0, 255.0) as u8;
                rgba[idx + 1] = ((acc_g * inv_samples) * 255.0).round().clamp(0.0, 255.0) as u8;
                rgba[idx + 2] = ((acc_b * inv_samples) * 255.0).round().clamp(0.0, 255.0) as u8;
                rgba[idx + 3] = a;
            }
        }
    }

    rgba
}

/// Encodes a valid multi-size 32-bit BGRA BMP-DIB `.ico` file from `render_app_icon_rgba`.
pub fn encode_ico(sizes: &[u32]) -> Vec<u8> {
    let count = sizes.len().min(u16::MAX as usize);
    let header_len = 6 + count * 16;
    let mut out = Vec::with_capacity(header_len + count * 4096);

    // ICONDIR (6 bytes)
    out.extend_from_slice(&0u16.to_le_bytes()); // idReserved
    out.extend_from_slice(&1u16.to_le_bytes()); // idType = 1 (ICO)
    out.extend_from_slice(&(count as u16).to_le_bytes()); // idCount

    let mut payloads: Vec<Vec<u8>> = Vec::with_capacity(count);
    for &raw_size in sizes.iter().take(count) {
        let s = raw_size.clamp(1, 256);
        let rgba = render_app_icon_rgba(s);
        let xor_bytes = (s * s * 4) as usize;
        let and_row_bytes = (s as usize).div_ceil(32) * 4;
        let and_bytes = and_row_bytes * s as usize;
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
        let side = s as usize;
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

        // 1-bpp AND mask (all 0 since 32-bit alpha channel carries transparency)
        entry.resize(entry.len() + and_bytes, 0u8);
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
        let dst = std::slice::from_raw_parts_mut(bits as *mut u32, (side * side) as usize);
        for (d, px_rgba) in dst.iter_mut().zip(rgba.as_chunks::<4>().0.iter()) {
            *d = (u32::from(px_rgba[3]) << 24)
                | (u32::from(px_rgba[0]) << 16)
                | (u32::from(px_rgba[1]) << 8)
                | u32::from(px_rgba[2]);
        }
        let row_bytes = (side as usize).div_ceil(16) * 2;
        let mask_bits = vec![0u8; row_bytes * side as usize];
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

/// Registers the process explicit AppUserModelID and best-effort HKCU `DisplayName` + `IconUri`
/// so Windows 11 Quick Settings / SMTC shows **"Bông"** and its icon instead of `"Unknown app"`.
/// Must run at the very start of `main()` before creating any window or SMTC worker.
#[cfg(windows)]
pub fn register_process_aumid_and_icon() {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey,
        RegCreateKeyExW, RegSetValueExW,
    };
    use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
    use windows::core::PCWSTR;

    let aumid_w: Vec<u16> = std::ffi::OsStr::new(APP_USER_MODEL_ID)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: `aumid_w` is NUL-terminated UTF-16.
    if let Err(err) = unsafe { SetCurrentProcessExplicitAppUserModelID(PCWSTR(aumid_w.as_ptr())) } {
        tracing::warn!("SetCurrentProcessExplicitAppUserModelID failed: {err}");
    }

    let icon_path = resolve_icon_path();
    let ico_bytes = encode_ico(&[16, 32, 48]);
    if let Err(err) = write_ico_if_needed(&icon_path, &ico_bytes) {
        tracing::warn!(
            "Failed to write SMTC app icon at {}: {err}",
            icon_path.display()
        );
    }

    let subkey = aumid_registry_subkey(APP_USER_MODEL_ID);
    let subkey_w: Vec<u16> = std::ffi::OsStr::new(&subkey)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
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
        let name_w: Vec<u16> = std::ffi::OsStr::new(name)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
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
    fn ico_encoder_produces_valid_multi_size_header_and_payload() {
        let sizes = [16u32, 32, 48];
        let ico = encode_ico(&sizes);

        // ICONDIR
        assert_eq!(u16::from_le_bytes([ico[0], ico[1]]), 0);
        assert_eq!(u16::from_le_bytes([ico[2], ico[3]]), 1);
        assert_eq!(u16::from_le_bytes([ico[4], ico[5]]), 3);

        let mut expected_offset = 6 + 3 * 16;
        for (idx, &size) in sizes.iter().enumerate() {
            let entry = &ico[6 + idx * 16..6 + (idx + 1) * 16];
            assert_eq!(entry[0], size as u8);
            assert_eq!(entry[1], size as u8);
            assert_eq!(u16::from_le_bytes([entry[4], entry[5]]), 1);
            assert_eq!(u16::from_le_bytes([entry[6], entry[7]]), 32);

            let bytes_in_res = u32::from_le_bytes(entry[8..12].try_into().unwrap()) as usize;
            let offset = u32::from_le_bytes(entry[12..16].try_into().unwrap()) as usize;
            assert_eq!(offset, expected_offset);

            let and_row = (size as usize).div_ceil(32) * 4;
            let expected_res = 40 + (size as usize * size as usize * 4) + (and_row * size as usize);
            assert_eq!(bytes_in_res, expected_res);

            let dib = &ico[offset..offset + 40];
            assert_eq!(u32::from_le_bytes(dib[0..4].try_into().unwrap()), 40);
            assert_eq!(i32::from_le_bytes(dib[4..8].try_into().unwrap()), size as i32);
            assert_eq!(
                i32::from_le_bytes(dib[8..12].try_into().unwrap()),
                (size * 2) as i32
            );
            assert_eq!(u16::from_le_bytes(dib[14..16].try_into().unwrap()), 32);

            let xor_pixels = &ico[offset + 40..offset + 40 + (size as usize * size as usize * 4)];
            assert!(
                xor_pixels.as_chunks::<4>().0.iter().any(|p| p[3] == 255),
                "expected opaque center pixels in {size}px icon"
            );
            assert!(
                xor_pixels.as_chunks::<4>().0.iter().any(|p| p[3] == 0),
                "expected transparent corners in {size}px squircle icon"
            );

            expected_offset += bytes_in_res;
        }
        assert_eq!(ico.len(), expected_offset);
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
    fn create_app_hicon_builds_and_destroys_cleanly() {
        let icon = create_app_hicon(32).expect("HICON creation should succeed");
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::DestroyIcon(icon);
        }
    }
}
