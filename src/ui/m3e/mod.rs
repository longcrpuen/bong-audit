//! Material 3 Expressive (M3E) shell foundation (Waves UI-1a / UI-1b).
//!
//! Pure data/color/wallpaper/motion/shape/control primitives isolated from the Classic shell
//! until Wave UI-1c.

#![allow(unused_imports)]
#![cfg_attr(not(test), allow(dead_code))]

pub mod color;
pub mod controls;
pub mod motion;
pub mod shapes;
pub mod wallpaper;

pub use bong::config::{
    DEFAULT_M3E_SEED, DEFAULT_M3E_SEED_HEX, M3eColorScheme, M3eConfig, M3eContrast,
    M3eMotionPreset, M3eSeedSource, M3eWidgetPlacement, format_hex_rgb, parse_hex_rgb,
};
pub use color::{M3ePalette, contrast_floor, contrast_ratio, extract_dominant_seed, generate_palette};
pub use controls::{
    LOADER_SHAPES, MorphPlayState, SeekbarOutput, SeekbarSpringState, SquircleToggleState,
    format_seekbar_time, m3e_buffer_loader, m3e_expressive_seekbar, m3e_morph_play_button,
    m3e_squircle_icon_button, map_seekbar_x_to_progress, paint_nav_active_shape,
};
pub use motion::{
    DEFAULT_EFFECTS, FAST_EFFECTS, FAST_SPATIAL, LOADING_MORPH, Spring1D, SpringSpec,
    eval_cubic_bezier,
};
pub use shapes::{
    M3eShapeKind, SHAPE_POINTS, ShapePolygon, morph_shapes, paint_morphed_artwork,
    paint_static_organic_blobs, rotate_polygon,
};
pub use wallpaper::{
    DEFAULT_MAX_WALLPAPER_DIM, LoadedWallpaper, MAX_WALLPAPER_BYTES, MAX_WALLPAPER_DIM,
    MIN_WALLPAPER_DIM, WallpaperError, WallpaperState, load_wallpaper,
};
