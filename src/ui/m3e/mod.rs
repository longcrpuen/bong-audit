//! Material 3 Expressive (M3E) shell foundation (Wave UI-1a).
//!
//! Pure data/color/wallpaper primitives isolated from the Classic shell until Wave UI-1b/1c.

#![allow(unused_imports)]
#![cfg_attr(not(test), allow(dead_code))]

pub mod color;
pub mod wallpaper;

pub use bong::config::{
    DEFAULT_M3E_SEED, DEFAULT_M3E_SEED_HEX, M3eColorScheme, M3eConfig, M3eContrast,
    M3eMotionPreset, M3eSeedSource, M3eWidgetPlacement, format_hex_rgb, parse_hex_rgb,
};
pub use color::{M3ePalette, contrast_floor, contrast_ratio, extract_dominant_seed, generate_palette};
pub use wallpaper::{
    DEFAULT_MAX_WALLPAPER_DIM, LoadedWallpaper, MAX_WALLPAPER_BYTES, MAX_WALLPAPER_DIM,
    MIN_WALLPAPER_DIM, WallpaperError, WallpaperState, load_wallpaper,
};
