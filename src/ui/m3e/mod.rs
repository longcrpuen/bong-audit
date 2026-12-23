//! Material 3 Expressive (M3E) shell foundation & runtime (Waves UI-1a..UI-1e).

#![allow(unused_imports)]
#![cfg_attr(not(test), allow(dead_code))]

pub mod bento;
pub mod color;
pub mod controls;
pub mod focus;
pub mod layers;
pub mod motion;
pub mod settings;
pub mod shapes;
pub mod shell;
pub mod wallpaper;

pub use bento::{
    ALL_WIDGET_IDS, BENTO_COLS, BENTO_GUTTER, BENTO_ROWS, BentoRenderInput, BentoRenderOutput,
    BentoState, HERO_ART_ROTATION_DEG, WIDGET_CLOCK, WIDGET_HEATMAP, WIDGET_HERO_ART, WIDGET_NOTE,
    WIDGET_PLAYER_CONTROLS, WIDGET_QUICK_PICKS, WIDGET_STATS, WIDGET_UP_NEXT, WidgetBounds,
    add_widget_from_catalog, clamp_placement, compute_disc_diameter, ensure_valid_widgets,
    grid_cell_rect, is_compact_player, move_widget_clamped, overlaps_other, preset_widgets,
    remove_widget, render_bento_canvas, reset_layout_to_preset, resize_widget_clamped,
    resolve_layout_with_reflow, try_move_widget, try_resize_widget, widget_bounds,
};
pub use bong::config::{
    DEFAULT_M3E_SEED, DEFAULT_M3E_SEED_HEX, M3E_CARD_RADIUS_DEFAULT, M3E_CARD_RADIUS_MAX,
    M3E_CARD_RADIUS_MIN, M3eBackdropDashMode, M3eBackdropPreset, M3eColorPreset, M3eColorScheme,
    M3eConfig, M3eContrast, M3eFontPairing, M3eMotionPreset, M3eSeedSource, M3eWidgetPlacement,
    UiFamily, format_hex_rgb, parse_hex_rgb,
};
pub use color::{
    ColorSpec2025, M3ePalette, SurfaceRole2025, contrast_floor, contrast_ratio,
    extract_dominant_seed, fix_if_disliked_oklch, generate_palette, palette_for_preset,
    tone_to_oklch_l,
};
pub use controls::{
    ButtonGroupState, CONNECTED_BUTTON_GROUP_GAP, DynamicButtonGroupState, ExpressiveSwitchState,
    LOADER_SHAPES, MorphPlayState, NavIndicatorSpring, NavPillTabState, STANDARD_BUTTON_GROUP_GAP,
    SeekbarOutput, SeekbarSpringState, SegmentedControlState, SquircleToggleState,
    TransportGroupOutput, TransportGroupState, UtilityGroupOutput, UtilityGroupState,
    concentric_corner_radius, concentric_radius, format_seekbar_time, m3e_buffer_loader,
    m3e_codec_chip, m3e_connected_button_group, m3e_corner_radius_chips, m3e_expressive_seekbar,
    m3e_expressive_switch, m3e_morph_play_button, m3e_nav_pill_tab, m3e_nav_pill_tab_label,
    m3e_pill_action_button, m3e_pill_volume_slider, m3e_seekbar_with_timestamps,
    m3e_segmented_control, m3e_skeleton_rect, m3e_squircle_icon_button,
    m3e_standard_button_group, m3e_transport_button_group, m3e_utility_button_group,
    m3e_vertical_scroll, map_seekbar_x_to_progress, paint_nav_active_shape, render_artist_link,
    standard_button_group_widths,
};
pub use focus::{
    FOCUS_BOTTOM_BAR_H, FocusViewOutput, FocusViewState, QUEUE_SCROLLBAR_GUTTER_PX,
    paint_vertical_edge_fade, render_focus_view,
};
pub use layers::{M3eLayer, enforce_m3e_layer_stack};
pub use motion::{
    DEFAULT_EFFECTS, FAST_EFFECTS, FAST_SPATIAL, LOADING_MORPH, Spring1D, SpringSpec,
    eval_cubic_bezier,
};
pub use settings::{
    M3eSettingsDrawerState, M3eSettingsInput, M3eSettingsOutput, compute_drawer_bounds,
    format_win32_filter_utf16, pick_wallpaper_file_native, render_m3e_settings_drawer,
};
pub use shapes::{
    BACKDROP_MIN_GAP_PX, BackdropShapeInstance, CornerRounding, CubicBezier,
    DASH_EXACT_CONTOUR_SCALE, DASH_OUTER_HALO_SCALE, HoverMorphTileState, M3eShapeKind,
    PLAYING_DISC_MORPH_SHAPES, RoundedPolygon, SHAPE_POINTS, ShapePolygon,
    dashed_contour_vertices, generate_backdrop_composition, morph_shapes,
    paint_dashed_polygon_stroke, paint_dashed_rect_stroke, paint_hover_morph_tile,
    paint_m3e_backdrop, paint_m3e_collage_backdrop, paint_morphed_artwork, paint_shape_shadow,
    paint_static_organic_blobs, polygon_centroid, rotate_polygon,
};
pub use shell::{
    M3eDestination, M3eShellState, M3eSkeletonKind, MINI_DOCK_H, PaletteCacheKey, PaletteMemoCache,
    SHARED_PLAYER_BAR_H, TOP_BAR_H, compute_responsive_grid,
    render_m3e_loading_skeleton, skeleton_kind_for, split_two_column_row,
};
pub use wallpaper::{
    DEFAULT_MAX_WALLPAPER_DIM, LoadedWallpaper, MAX_WALLPAPER_BYTES, MAX_WALLPAPER_DIM,
    MIN_WALLPAPER_DIM, WallpaperError, WallpaperState, load_wallpaper,
};
