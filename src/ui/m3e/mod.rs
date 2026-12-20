//! Material 3 Expressive (M3E) shell foundation & runtime (Waves UI-1a / UI-1b / UI-1c / UI-1d).

#![allow(unused_imports)]
#![cfg_attr(not(test), allow(dead_code))]

pub mod bento;
pub mod color;
pub mod controls;
pub mod motion;
pub mod settings;
pub mod shapes;
pub mod shell;
pub mod wallpaper;

pub use bento::{
    ALL_WIDGET_IDS, BENTO_COLS, BENTO_GUTTER, BentoRenderInput, BentoRenderOutput, BentoState,
    WIDGET_AUDIO_STATS, WIDGET_HERO_ART, WIDGET_PLAYER_CONTROLS, WIDGET_QUICK_PICKS,
    WIDGET_UP_NEXT, WidgetBounds, add_widget_from_catalog, clamp_placement, ensure_valid_widgets,
    move_widget_clamped, preset_widgets, remove_widget, render_bento_canvas,
    reset_layout_to_preset, resize_widget_clamped, widget_bounds,
};
pub use bong::config::{
    DEFAULT_M3E_SEED, DEFAULT_M3E_SEED_HEX, M3eColorPreset, M3eColorScheme, M3eConfig, M3eContrast,
    M3eMotionPreset, M3eSeedSource, M3eWidgetPlacement, UiFamily, format_hex_rgb, parse_hex_rgb,
};
pub use color::{
    M3ePalette, contrast_floor, contrast_ratio, extract_dominant_seed, generate_palette,
    palette_for_preset,
};
pub use controls::{
    ButtonGroupState, ExpressiveSwitchState, LOADER_SHAPES, MorphPlayState, SeekbarOutput,
    SeekbarSpringState, SegmentedControlState, SquircleToggleState, TransportGroupOutput,
    TransportGroupState, UtilityGroupOutput, UtilityGroupState, format_seekbar_time,
    m3e_buffer_loader, m3e_expressive_seekbar, m3e_expressive_switch, m3e_morph_play_button,
    m3e_segmented_control, m3e_skeleton_rect, m3e_squircle_icon_button, m3e_transport_button_group,
    m3e_utility_button_group, map_seekbar_x_to_progress, paint_nav_active_shape,
};
pub use motion::{
    DEFAULT_EFFECTS, FAST_EFFECTS, FAST_SPATIAL, LOADING_MORPH, Spring1D, SpringSpec,
    eval_cubic_bezier,
};
pub use settings::{
    M3eSettingsDrawerState, M3eSettingsInput, M3eSettingsOutput, format_win32_filter_utf16,
    pick_wallpaper_file_native, render_m3e_settings_drawer,
};
pub use shapes::{
    M3eShapeKind, SHAPE_POINTS, ShapePolygon, morph_shapes, paint_morphed_artwork,
    paint_static_organic_blobs, rotate_polygon,
};
pub use shell::{M3eDestination, M3eShellState, PaletteCacheKey, PaletteMemoCache};
pub use wallpaper::{
    DEFAULT_MAX_WALLPAPER_DIM, LoadedWallpaper, MAX_WALLPAPER_BYTES, MAX_WALLPAPER_DIM,
    MIN_WALLPAPER_DIM, WallpaperError, WallpaperState, load_wallpaper,
};
