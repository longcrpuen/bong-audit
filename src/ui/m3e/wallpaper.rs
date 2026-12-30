//! Safe, on-demand static wallpaper loader for the M3E shell.
//!
//! Enforces local-file path safety (no UNC/network/device paths, regular files only,
//! allowed image extensions, `<= 25 MiB` cap), downscales to respect the `1024px`
//! Intel UHD UMA texture budget, and extracts the dominant OKLCH seed in the same pass.

use std::fs::{self, File};
use std::io::Read;
use std::path::{Component, Path, Prefix};

use egui::{Color32, ColorImage, TextureHandle, TextureOptions};
use thiserror::Error;

use bong::config::{has_allowed_wallpaper_ext, is_unsafe_wallpaper_path};

use crate::ui::m3e::color;

pub const DEFAULT_MAX_WALLPAPER_DIM: u32 = 1024;
pub const MIN_WALLPAPER_DIM: u32 = 64;
pub const MAX_WALLPAPER_DIM: u32 = 1024;
pub const MAX_WALLPAPER_BYTES: u64 = 25 * 1024 * 1024;

/// Decoded, aspect-preserving RGBA8 wallpaper ready for one-time GPU upload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedWallpaper {
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub dominant_seed: [u8; 3],
}

#[derive(Debug, Error)]
pub enum WallpaperError {
    #[error("wallpaper path is empty")]
    EmptyPath,
    #[error("network, UNC, or device paths are not allowed for wallpapers")]
    UnsafePath,
    #[error("unsupported wallpaper extension: {0}")]
    UnsupportedExtension(String),
    #[error("wallpaper path must point to a regular local file")]
    NotRegularFile,
    #[error("wallpaper file is too large ({size} bytes; max {max} bytes)")]
    TooLarge { size: u64, max: u64 },
    #[error("I/O error reading wallpaper: {0}")]
    Io(#[from] std::io::Error),
    #[error("failed to decode wallpaper image: {0}")]
    Decode(String),
}

fn validate_path_syntax(path: &Path) -> Result<(), WallpaperError> {
    let raw = path.to_string_lossy();
    if raw.trim().is_empty() {
        return Err(WallpaperError::EmptyPath);
    }
    if is_unsafe_wallpaper_path(&raw) {
        return Err(WallpaperError::UnsafePath);
    }
    for comp in path.components() {
        if let Component::Prefix(prefix) = comp {
            match prefix.kind() {
                Prefix::UNC(_, _) | Prefix::VerbatimUNC(_, _) | Prefix::DeviceNS(_) => {
                    return Err(WallpaperError::UnsafePath);
                }
                _ => {}
            }
        }
    }
    if !has_allowed_wallpaper_ext(path) {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("<none>")
            .to_string();
        return Err(WallpaperError::UnsupportedExtension(ext));
    }
    Ok(())
}

fn is_unsafe_symlink_target(target: &Path) -> bool {
    let raw = target.to_string_lossy();
    let trimmed = raw.trim();
    if trimmed.contains('\0') || trimmed.starts_with("//") || trimmed.starts_with(r"\??\") {
        return true;
    }
    for comp in target.components() {
        if let Component::Prefix(prefix) = comp {
            if matches!(
                prefix.kind(),
                Prefix::UNC(_, _) | Prefix::VerbatimUNC(_, _) | Prefix::DeviceNS(_)
            ) {
                return true;
            }
        }
    }
    false
}

/// Validates, reads, decodes, downscales, and extracts the dominant OKLCH seed of a local wallpaper.
/// Safe to execute on a background/blocking thread without touching `egui::Context`.
pub fn load_wallpaper(path: &Path, max_dim: u32) -> Result<LoadedWallpaper, WallpaperError> {
    validate_path_syntax(path)?;

    let sym_meta = fs::symlink_metadata(path)?;
    let meta = if sym_meta.file_type().is_symlink() {
        let target = fs::read_link(path)?;
        if is_unsafe_symlink_target(&target) {
            return Err(WallpaperError::UnsafePath);
        }
        let target_meta = fs::metadata(path)?;
        if !target_meta.is_file() {
            return Err(WallpaperError::NotRegularFile);
        }
        target_meta
    } else if sym_meta.is_file() {
        sym_meta
    } else {
        return Err(WallpaperError::NotRegularFile);
    };

    if meta.len() > MAX_WALLPAPER_BYTES {
        return Err(WallpaperError::TooLarge {
            size: meta.len(),
            max: MAX_WALLPAPER_BYTES,
        });
    }

    let file = File::open(path)?;
    let mut bytes = Vec::with_capacity((meta.len() as usize).min(4 * 1024 * 1024));
    file.take(MAX_WALLPAPER_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_WALLPAPER_BYTES {
        return Err(WallpaperError::TooLarge {
            size: bytes.len() as u64,
            max: MAX_WALLPAPER_BYTES,
        });
    }

    // Decode PNG or JPEG bytes off the UI thread.
    let img = bong::downloads::decode_image_bytes(&bytes, bong::downloads::WALLPAPER_DECODE_BYTES)
        .map_err(|e| WallpaperError::Decode(e.to_string()))?;
    if img.width() == 0 || img.height() == 0 {
        return Err(WallpaperError::Decode("image has zero dimension".to_string()));
    }

    let max_side = max_dim.clamp(MIN_WALLPAPER_DIM, MAX_WALLPAPER_DIM);
    let resized = if img.width() > max_side || img.height() > max_side {
        img.resize(max_side, max_side, image::imageops::FilterType::Triangle)
    } else {
        img
    };

    let rgba8 = resized.to_rgba8();
    let (width, height) = (rgba8.width(), rgba8.height());
    let rgba = rgba8.into_raw();
    let dominant_seed = color::extract_dominant_seed(&rgba, width, height);

    Ok(LoadedWallpaper {
        rgba,
        width,
        height,
        dominant_seed,
    })
}

/// Converts a decoded `LoadedWallpaper` into a D3D11 UNORM-safe premultiplied `ColorImage`.
/// Returns `None` if dimensions are zero or `rgba` length does not match `width * height * 4`.
fn to_unorm_color_image(wp: &LoadedWallpaper) -> Option<ColorImage> {
    let w = wp.width as usize;
    let h = wp.height as usize;
    let expected = w.checked_mul(h).and_then(|px| px.checked_mul(4))?;
    if w == 0 || h == 0 || wp.rgba.len() != expected {
        return None;
    }
    let mut pixels = Vec::with_capacity(w * h);
    for px in wp.rgba.as_chunks::<4>().0 {
        let a = px[3];
        if a == 255 {
            pixels.push(Color32::from_rgb(px[0], px[1], px[2]));
        } else {
            let af = f32::from(a) / 255.0;
            pixels.push(Color32::from_rgba_premultiplied(
                (f32::from(px[0]) * af).round() as u8,
                (f32::from(px[1]) * af).round() as u8,
                (f32::from(px[2]) * af).round() as u8,
                a,
            ));
        }
    }
    Some(ColorImage {
        size: [w, h],
        pixels,
    })
}

/// Lightweight holder for M3E static wallpaper CPU/GPU state with clean buffer release.
#[derive(Default)]
pub struct WallpaperState {
    loaded: Option<LoadedWallpaper>,
    texture: Option<TextureHandle>,
    source_path: Option<String>,
    dominant_seed: Option<[u8; 3]>,
}

impl WallpaperState {
    pub fn set_loaded(&mut self, path: String, wallpaper: LoadedWallpaper) {
        self.dominant_seed = Some(wallpaper.dominant_seed);
        self.source_path = Some(path);
        self.loaded = Some(wallpaper);
        self.texture = None;
    }

    /// Uploads the pending CPU RGBA buffer to the GPU once, then drops the CPU buffer to avoid double RAM usage.
    pub fn ensure_texture(&mut self, ctx: &egui::Context) -> Option<&TextureHandle> {
        if self.texture.is_none() {
            if let Some(wp) = self.loaded.take() {
                if let Some(image) = to_unorm_color_image(&wp) {
                    self.texture = Some(ctx.load_texture(
                        "bong_m3e_static_wallpaper",
                        image,
                        TextureOptions::LINEAR,
                    ));
                }
            }
        }
        self.texture.as_ref()
    }

    /// Releases both CPU and GPU image buffers (e.g., when disabled, minimized, or occluded)
    /// while preserving `dominant_seed` and `source_path` metadata.
    pub fn release_buffers(&mut self) {
        self.loaded = None;
        self.texture = None;
    }

    /// Drops all buffers and clears path/seed metadata (e.g., when user clears wallpaper).
    pub fn clear(&mut self) {
        self.release_buffers();
        self.source_path = None;
        self.dominant_seed = None;
    }

    pub fn has_buffers(&self) -> bool {
        self.loaded.is_some() || self.texture.is_some()
    }

    #[cfg(test)]
    pub fn loaded(&self) -> Option<&LoadedWallpaper> {
        self.loaded.as_ref()
    }

    #[cfg(test)]
    pub fn texture(&self) -> Option<&TextureHandle> {
        self.texture.as_ref()
    }

    pub fn source_path(&self) -> Option<&str> {
        self.source_path.as_deref()
    }

    pub fn dominant_seed(&self) -> Option<[u8; 3]> {
        self.dominant_seed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp_test_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "bong_m3e_wallpaper_{tag}_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp test dir");
        dir
    }

    #[test]
    fn rejects_unc_network_empty_and_unsupported_extensions() {
        assert!(matches!(
            load_wallpaper(Path::new(""), DEFAULT_MAX_WALLPAPER_DIM),
            Err(WallpaperError::EmptyPath)
        ));
        assert!(matches!(
            load_wallpaper(Path::new(r"\\server\share\a.png"), DEFAULT_MAX_WALLPAPER_DIM),
            Err(WallpaperError::UnsafePath)
        ));
        assert!(matches!(
            load_wallpaper(Path::new("//server/share/a.png"), DEFAULT_MAX_WALLPAPER_DIM),
            Err(WallpaperError::UnsafePath)
        ));
        assert!(matches!(
            load_wallpaper(
                Path::new(r"\\?\UNC\server\share\a.png"),
                DEFAULT_MAX_WALLPAPER_DIM
            ),
            Err(WallpaperError::UnsafePath)
        ));
        assert!(matches!(
            load_wallpaper(Path::new(r"C:\Wallpapers\notes.txt"), DEFAULT_MAX_WALLPAPER_DIM),
            Err(WallpaperError::UnsupportedExtension(_))
        ));
        assert!(matches!(
            load_wallpaper(Path::new(r"C:\Wallpapers\script.exe"), DEFAULT_MAX_WALLPAPER_DIM),
            Err(WallpaperError::UnsupportedExtension(_))
        ));
    }

    #[test]
    fn rejects_directories_and_oversized_files() {
        let dir = temp_test_dir("guards");

        // Directory with a `.png` name must be rejected as non-regular.
        let fake_png_dir = dir.join("folder.png");
        fs::create_dir_all(&fake_png_dir).expect("create fake png dir");
        assert!(matches!(
            load_wallpaper(&fake_png_dir, DEFAULT_MAX_WALLPAPER_DIM),
            Err(WallpaperError::NotRegularFile)
        ));

        // Oversized sparse file (> 25 MiB) must be rejected via metadata before reading.
        let huge = dir.join("huge.png");
        let f = File::create(&huge).expect("create huge file");
        f.set_len(MAX_WALLPAPER_BYTES + 1).expect("set file len");
        drop(f);
        assert!(matches!(
            load_wallpaper(&huge, DEFAULT_MAX_WALLPAPER_DIM),
            Err(WallpaperError::TooLarge { .. })
        ));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn decodes_downscales_respecting_max_dim_and_extracts_seed() {
        let dir = temp_test_dir("decode");
        let path = dir.join("vivid_banner.PNG");

        // 400x200 vivid purple-magenta PNG -> requested max_dim 128 must scale to 128x64.
        let img = image::RgbaImage::from_pixel(400, 200, image::Rgba([170, 50, 220, 255]));
        img.save_with_format(&path, image::ImageFormat::Png)
            .expect("save test png");

        let wp = load_wallpaper(&path, 128).expect("load wallpaper");
        assert_eq!(wp.width, 128);
        assert_eq!(wp.height, 64);
        assert_eq!(wp.rgba.len(), (128 * 64 * 4) as usize);
        assert!(wp.dominant_seed[2] > wp.dominant_seed[1] + 80);

        // Caller max_dim above 1024 clamps to MAX_WALLPAPER_DIM (1024), and below 64 clamps to 64.
        let wp_clamped_low = load_wallpaper(&path, 8).expect("load clamped low");
        assert_eq!(wp_clamped_low.width, MIN_WALLPAPER_DIM);
        assert_eq!(wp_clamped_low.height, MIN_WALLPAPER_DIM / 2);

        // WallpaperState upload drops CPU buffer, and release_buffers frees GPU handle cleanly.
        let ctx = egui::Context::default();
        let mut state = WallpaperState::default();
        state.set_loaded(path.to_string_lossy().into_owned(), wp.clone());
        assert!(state.has_buffers());
        assert_eq!(state.dominant_seed(), Some(wp.dominant_seed));

        assert!(state.ensure_texture(&ctx).is_some());
        assert!(state.loaded().is_none(), "CPU buffer should drop after GPU upload");
        assert!(state.texture().is_some());

        state.release_buffers();
        assert!(!state.has_buffers());
        assert_eq!(state.dominant_seed(), Some(wp.dominant_seed));

        state.clear();
        assert_eq!(state.dominant_seed(), None);
        assert_eq!(state.source_path(), None);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_webp_at_extension_check() {
        assert!(matches!(
            load_wallpaper(
                Path::new(r"C:\Wallpapers\photo.webp"),
                DEFAULT_MAX_WALLPAPER_DIM
            ),
            Err(WallpaperError::UnsupportedExtension(_))
        ));
        assert!(matches!(
            load_wallpaper(
                Path::new(r"C:\Wallpapers\photo.WEBP"),
                DEFAULT_MAX_WALLPAPER_DIM
            ),
            Err(WallpaperError::UnsupportedExtension(_))
        ));
    }
}
