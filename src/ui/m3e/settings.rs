//! Material 3 Expressive (M3E) V8 right slide-in `M3E Studio` Inspector (Wave UI-1e).
//!
//! - `310 px` spring-animated right slide-in panel (`surface_container_low`, `wheel.rs` smooth scroll)
//! - Clean `surface_container` (`22 px` radius) groups:
//!   1. `Bảng màu Expressive`: swatches (`Indigo`, `OceanBlue`, `Emerald`, `Coral`, ...),
//!      `Chế độ sáng (Light)` M3E Switch, Seed Source, Wallpaper PNG/JPG picker, Scheme, Contrast, Motion
//!   2. `Widget trên Canvas (Ghim / Ẩn)`: live switches for Recent/Morph, Queue, and Edit Mode
//!   3. `Bo góc thẻ (Corner Radius)`: `18px` / `28px` / `36px` chips bound live to `card_radius_px`
//! - Strictly D3D11 UNORM-safe (`unorm_*`), zero blur, zero-idle settle (`needs_repaint == false`).

use std::path::{Path, PathBuf};

use bong::audio::{ProcessMemoryMb, eq};
use bong::config::{
    AppLanguage, ClockFontPreference, CloseAction, M3E_SCRIM_DEFAULT,
    M3E_SCRIM_MAX, M3E_SCRIM_MIN, M3eBentoColorStrategy,
    M3eBlockDecorLevel, M3eColorPreset, M3eColorScheme, M3eContrast, M3eFontPairing,
    M3eMotionPreset, M3ePlayerBarStyle, M3eSeedSource, UiFamily, format_hex_rgb, parse_hex_rgb,
};
use bong::models::{CrossfadeStyle, MAX_CROSSFADE_MS, format_bytes_human};
use egui::epaint::{Vertex, WHITE_UV};
use egui::{
    Align, Color32, CornerRadius, CursorIcon, Frame, Id, Layout, Margin, Mesh, Pos2, Rect,
    RichText, Sense, Shape, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};

use crate::cache;
use crate::ui::classic::preset::{AppearanceConfig, ThemeMode};
use crate::ui::classic::vector::{self, IconKey};
use crate::ui::color::{mix_rgb, unorm_black, unorm_tint};
use crate::ui::fonts;
use crate::ui::i18n::{
    M3eTextKey, close_action_label, m3e_color_preset_label,
    m3e_contrast_label, m3e_font_pairing_label, m3e_motion_preset_label,
    m3e_player_bar_style_label, m3e_scheme_label, m3e_seed_source_label, m3e_text,
    m3e_ui_family_label, tr,
};
use crate::ui::m3e::bento;
use crate::ui::m3e::color::{M3ePalette, generate_palette, palette_for_preset};
use crate::ui::m3e::controls::{
    self, DynamicButtonGroupState, ExpressiveSwitchState, concentric_corner_radius,
    concentric_radius, font_mono_bold, m3e_connected_button_group, m3e_expressive_switch,
    m3e_state_layer_alpha, m3e_vertical_scroll,
};
use crate::ui::m3e::layers::{M3eLayer, enforce_m3e_layer_stack};
use crate::ui::m3e::motion::{PANEL_SLIDE, Spring1D};
use super::{clock, studio_swatches};
use super::studio_decor_controls::{render_studio_decor_controls, studio_decor_title};
use crate::ui::state::{AccountUiState, DownloadsUiState, ViewsActions};
use crate::ui::volume_wheel;
use super::shell::{font_body, font_medium, font_semibold};

const CURATED_HEX_SWATCHES: [&str; 6] = [
    "#7B68EE", "#4A8CFF", "#26B88A", "#E85B83", "#DFA63B", "#B9D89C",
];

const INSPECTOR_WIDTH_PX: f32 = 310.0;
const DRAWER_OUTER_RADIUS_PX: f32 = 30.0;
const DRAWER_SCROLL_SIDE_PAD_PX: f32 = 8.0;
const SETTINGS_EDGE_FADE_H: f32 = 24.0;
pub(super) const STUDIO_EDGE_FADE_H: f32 = 30.0;
const DRAWER_CORNER_CLEARANCE: i8 = 8;
const RAIL_BOTTOM_SPACE: i8 = 28;
const DRAWER_SCROLLBAR_GUTTER_PX: f32 = 14.0;
const GROUP_PAD_PX: f32 = 10.0;

#[inline]
fn group_outer_radius_px() -> f32 {
    concentric_radius(DRAWER_OUTER_RADIUS_PX, DRAWER_SCROLL_SIDE_PAD_PX)
}

#[inline]
fn group_inner_corner_radius() -> CornerRadius {
    concentric_corner_radius(group_outer_radius_px(), GROUP_PAD_PX)
}

/// Active tab inside the 6-tab M3E Full Settings view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum M3eSettingsTab {
    #[default]
    Studio,
    BongPet,
    Audio,
    Equalizer,
    System,
    Shortcuts,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
enum StudioModule {
    #[default]
    ColorTheme,
    BackdropDecor,
    TypeClockMotion,
    CanvasPersonal,
}

impl StudioModule {
    fn options(lang: AppLanguage) -> [(Self, &'static str); 4] {
        [
            (Self::ColorTheme, tr(lang, "Màu sắc", "Color")),
            (Self::BackdropDecor, tr(lang, "Nền", "Backdrop")),
            (Self::TypeClockMotion, tr(lang, "Đồng hồ", "Clock")),
            (Self::CanvasPersonal, tr(lang, "Bố cục", "Canvas")),
        ]
    }

    fn icon(self) -> IconKey {
        match self {
            Self::ColorTheme => IconKey::Palette,
            Self::BackdropDecor => IconKey::Layers,
            Self::TypeClockMotion => IconKey::Clock,
            Self::CanvasPersonal => IconKey::BentoGrid,
        }
    }

    fn groups(self) -> &'static [StudioGroup] {
        use StudioGroup::*;
        match self {
            Self::ColorTheme => &[ExpressivePalette, ColorScheme, SeedWallpaper, Contrast, BentoColor],
            Self::BackdropDecor => &[SurfacesRandomizer, BlockDecor],
            Self::TypeClockMotion => &[FontPairing, ClockStyles, CornerRadius, Motion],
            Self::CanvasPersonal => &[CanvasWidgets, Personalization, PlayerTypography],
        }
    }
}

#[derive(Clone, Copy)]
enum StudioGroup {
    ExpressivePalette,
    ColorScheme,
    SeedWallpaper,
    Contrast,
    BentoColor,
    SurfacesRandomizer,
    BlockDecor,
    FontPairing,
    ClockStyles,
    CornerRadius,
    Motion,
    CanvasWidgets,
    Personalization,
    PlayerTypography,
}

/// Persistent UI state for the spring-animated `M3E Studio` Inspector panel.
pub struct M3eSettingsDrawerState {
    pub active_tab: M3eSettingsTab,
    open_spring: Spring1D,
    swatch_cache_key: Option<([u8; 3], M3eContrast, bool)>,
    scheme_swatches: [[Color32; 6]; 9],
    preset_swatch_cache_key: Option<M3eContrast>,
    preset_swatches: [[Color32; 5]; 11],
    hex_input: String,
    synced_hex: String,
    picker_h: f32,
    picker_s: f32,
    picker_v: f32,
    light_mode_switch: ExpressiveSwitchState,
    recent_widget_switch: ExpressiveSwitchState,
    queue_widget_switch: ExpressiveSwitchState,
    heatmap_widget_switch: ExpressiveSwitchState,
    stats_widget_switch: ExpressiveSwitchState,
    clock_widget_switch: ExpressiveSwitchState,
    note_widget_switch: ExpressiveSwitchState,
    edit_mode_switch: ExpressiveSwitchState,
    wallpaper_switch: ExpressiveSwitchState,
    studio_module: StudioModule,
    studio_sub_spring: Spring1D,
    last_desktop_rail: Option<bool>,
    rail_scroll_id: Option<Id>,
    pub arrive_epoch: u64,
    pub reset_scroll_next_frame: bool,
    pub recording_hotkey: Option<bong::config::HotkeyAction>,
    hotkey_conflict_notice: Option<(
        bong::config::HotkeyAction,
        bong::config::HotkeyAction,
        bong::config::HotkeyBinding,
    )>,
    ui_family_group: DynamicButtonGroupState,
    contrast_group: DynamicButtonGroupState,
    motion_group: DynamicButtonGroupState,
    bento_color_strategy_group: DynamicButtonGroupState,
    block_decor_group: DynamicButtonGroupState,
    font_pairing_group: DynamicButtonGroupState,
    seed_source_group: DynamicButtonGroupState,
    player_bar_style_group: DynamicButtonGroupState,
    eq_preset_group: DynamicButtonGroupState,
    crossfade_style_group: DynamicButtonGroupState,
    instant_pause_switch: ExpressiveSwitchState,
    auto_radio_switch: ExpressiveSwitchState,
    dynamic_loudness_switch: ExpressiveSwitchState,
    late_night_switch: ExpressiveSwitchState,
    peak_limiter_switch: ExpressiveSwitchState,
    eq_enabled_switch: ExpressiveSwitchState,
    eq_no_clip_switch: ExpressiveSwitchState,
    taskbar_thumbbar_switch: ExpressiveSwitchState,
    volume_step_group: DynamicButtonGroupState,
    language_group: DynamicButtonGroupState,
    close_action_group: DynamicButtonGroupState,
    scheme_meshes: [studio_swatches::SwatchMesh<6>; 9],
    palette_meshes: [studio_swatches::SwatchMesh<5>; PALETTE_PRESETS.len()],
}

impl Default for M3eSettingsDrawerState {
    fn default() -> Self {
        Self {
            active_tab: M3eSettingsTab::default(),
            open_spring: Spring1D::new(0.0, PANEL_SLIDE),
            swatch_cache_key: None,
            scheme_swatches: [[Color32::TRANSPARENT; 6]; 9],
            preset_swatch_cache_key: None,
            preset_swatches: [[Color32::TRANSPARENT; 5]; 11],
            hex_input: String::new(),
            synced_hex: String::new(),
            picker_h: 258.0,
            picker_s: 0.56,
            picker_v: 0.93,
            light_mode_switch: ExpressiveSwitchState::default(),
            recent_widget_switch: ExpressiveSwitchState::default(),
            queue_widget_switch: ExpressiveSwitchState::default(),
            heatmap_widget_switch: ExpressiveSwitchState::default(),
            stats_widget_switch: ExpressiveSwitchState::default(),
            clock_widget_switch: ExpressiveSwitchState::default(),
            note_widget_switch: ExpressiveSwitchState::default(),
            edit_mode_switch: ExpressiveSwitchState::default(),
            wallpaper_switch: ExpressiveSwitchState::default(),
            studio_module: StudioModule::default(),
            studio_sub_spring: Spring1D::new(1.0, PANEL_SLIDE),
            last_desktop_rail: None,
            rail_scroll_id: None,
            arrive_epoch: 0,
            reset_scroll_next_frame: false,
            recording_hotkey: None,
            hotkey_conflict_notice: None,
            ui_family_group: DynamicButtonGroupState::default(),
            contrast_group: DynamicButtonGroupState::default(),
            motion_group: DynamicButtonGroupState::default(),
            bento_color_strategy_group: DynamicButtonGroupState::default(),
            block_decor_group: DynamicButtonGroupState::default(),
            font_pairing_group: DynamicButtonGroupState::default(),
            seed_source_group: DynamicButtonGroupState::default(),
            player_bar_style_group: DynamicButtonGroupState::default(),
            eq_preset_group: DynamicButtonGroupState::default(),
            crossfade_style_group: DynamicButtonGroupState::default(),
            instant_pause_switch: ExpressiveSwitchState::default(),
            auto_radio_switch: ExpressiveSwitchState::default(),
            dynamic_loudness_switch: ExpressiveSwitchState::default(),
            late_night_switch: ExpressiveSwitchState::default(),
            peak_limiter_switch: ExpressiveSwitchState::default(),
            eq_enabled_switch: ExpressiveSwitchState::default(),
            eq_no_clip_switch: ExpressiveSwitchState::default(),
            taskbar_thumbbar_switch: ExpressiveSwitchState::default(),
            volume_step_group: DynamicButtonGroupState::default(),
            language_group: DynamicButtonGroupState::default(),
            close_action_group: DynamicButtonGroupState::default(),
            scheme_meshes: Default::default(),
            palette_meshes: Default::default(),
        }
    }
}

impl M3eSettingsDrawerState {
    fn swatches_for(
        &mut self,
        seed: [u8; 3],
        contrast: M3eContrast,
        is_dark: bool,
    ) -> &[[Color32; 6]; 9] {
        let key = (seed, contrast, is_dark);
        if self.swatch_cache_key != Some(key) {
            for (idx, &scheme) in M3eColorScheme::ALL.iter().enumerate() {
                let pal = generate_palette(seed, scheme, contrast, is_dark);
                self.scheme_swatches[idx] = studio_swatches::scheme_swatch_tones(scheme, &pal);
            }
            self.swatch_cache_key = Some(key);
        }
        &self.scheme_swatches
    }

    fn preset_swatches_for(
        &mut self,
        contrast: M3eContrast,
    ) -> &[[Color32; 5]; 11] {
        if self.preset_swatch_cache_key != Some(contrast) {
            for (idx, &preset) in PALETTE_PRESETS.iter().enumerate() {
                let pal =
                    palette_for_preset(preset, M3eColorScheme::Expressive, contrast, true);
                self.preset_swatches[idx] = studio_swatches::palette_swatch_tones(preset, &pal);
            }
            self.preset_swatch_cache_key = Some(contrast);
        }
        &self.preset_swatches
    }

    fn sync_hex_from_config(&mut self, config_hex: &str) {
        if self.synced_hex != config_hex {
            self.hex_input = config_hex.to_string();
            self.synced_hex = config_hex.to_string();
            if let Some(rgb) = parse_hex_rgb(config_hex) {
                self.sync_hsv_from_rgb(rgb);
            }
        }
    }

    fn set_hex(&mut self, normalized_hex: &str) {
        self.hex_input = normalized_hex.to_string();
        self.synced_hex = normalized_hex.to_string();
        if let Some(rgb) = parse_hex_rgb(normalized_hex) {
            self.sync_hsv_from_rgb(rgb);
        }
    }

    fn sync_hsv_from_rgb(&mut self, rgb: [u8; 3]) {
        let (h, s, v) = rgb_to_hsv(rgb);
        if s > 0.001 {
            self.picker_h = h;
        }
        self.picker_s = s;
        self.picker_v = v;
    }
}

fn rgb_to_hsv(rgb: [u8; 3]) -> (f32, f32, f32) {
    let r = f32::from(rgb[0]) / 255.0;
    let g = f32::from(rgb[1]) / 255.0;
    let b = f32::from(rgb[2]) / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let v = max;
    let s = if max > 1e-6 { d / max } else { 0.0 };
    let h = if d <= 1e-6 {
        0.0
    } else if (max - r).abs() <= 1e-6 {
        60.0 * (((g - b) / d).rem_euclid(6.0))
    } else if (max - g).abs() <= 1e-6 {
        60.0 * (((b - r) / d) + 2.0)
    } else {
        60.0 * (((r - g) / d) + 4.0)
    };
    (h.rem_euclid(360.0), s.clamp(0.0, 1.0), v.clamp(0.0, 1.0))
}

fn hsv_to_rgb(h_deg: f32, s: f32, v: f32) -> [u8; 3] {
    let h = h_deg.rem_euclid(360.0) / 60.0;
    let s = s.clamp(0.0, 1.0);
    let v = v.clamp(0.0, 1.0);
    let c = v * s;
    let x = c * (1.0 - ((h % 2.0) - 1.0).abs());
    let m = v - c;
    let (r1, g1, b1) = if h < 1.0 {
        (c, x, 0.0)
    } else if h < 2.0 {
        (x, c, 0.0)
    } else if h < 3.0 {
        (0.0, c, x)
    } else if h < 4.0 {
        (0.0, x, c)
    } else if h < 5.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    [
        ((r1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((g1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((b1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
    ]
}

fn paint_sv_gradient_mesh(ui: &Ui, rect: Rect, hue_deg: f32) {
    const COLS: usize = 8;
    const ROWS: usize = 8;
    let mut mesh = Mesh::default();
    mesh.vertices.reserve((COLS + 1) * (ROWS + 1));
    mesh.indices.reserve(COLS * ROWS * 6);
    for iy in 0..=ROWS {
        let vy = iy as f32 / ROWS as f32;
        let v = 1.0 - vy;
        let y = rect.top() + vy * rect.height();
        for ix in 0..=COLS {
            let s = ix as f32 / COLS as f32;
            let x = rect.left() + s * rect.width();
            let [r, g, b] = hsv_to_rgb(hue_deg, s, v);
            mesh.vertices.push(Vertex {
                pos: pos2(x, y),
                uv: WHITE_UV,
                color: Color32::from_rgb(r, g, b),
            });
        }
    }
    let stride = (COLS + 1) as u32;
    for iy in 0..ROWS as u32 {
        for ix in 0..COLS as u32 {
            let i00 = iy * stride + ix;
            let i10 = i00 + 1;
            let i01 = i00 + stride;
            let i11 = i01 + 1;
            mesh.indices.extend_from_slice(&[i00, i10, i11, i00, i11, i01]);
        }
    }
    ui.painter().add(egui::Shape::mesh(mesh));
}

fn paint_hue_spectrum_bar(ui: &Ui, track_rect: Rect) {
    const SEGS: usize = 12;
    let r = track_rect.height() * 0.5;
    let left_cap = pos2(track_rect.left() + r, track_rect.center().y);
    let right_cap = pos2(track_rect.right() - r, track_rect.center().y);
    let red = Color32::from_rgb(255, 0, 0);
    ui.painter().circle_filled(left_cap, r, red);
    ui.painter().circle_filled(right_cap, r, red);

    let x0 = left_cap.x;
    let span = (right_cap.x - left_cap.x).max(1.0);
    let mut mesh = Mesh::default();
    mesh.vertices.reserve((SEGS + 1) * 2);
    mesh.indices.reserve(SEGS * 6);
    for i in 0..=SEGS {
        let t = i as f32 / SEGS as f32;
        let x = x0 + t * span;
        let [cr, cg, cb] = hsv_to_rgb(t * 360.0, 1.0, 1.0);
        let col = Color32::from_rgb(cr, cg, cb);
        mesh.vertices.push(Vertex {
            pos: pos2(x, track_rect.top()),
            uv: WHITE_UV,
            color: col,
        });
        mesh.vertices.push(Vertex {
            pos: pos2(x, track_rect.bottom()),
            uv: WHITE_UV,
            color: col,
        });
    }
    for i in 0..SEGS as u32 {
        let a = i * 2;
        mesh.indices
            .extend_from_slice(&[a, a + 2, a + 3, a, a + 3, a + 1]);
    }
    ui.painter().add(egui::Shape::mesh(mesh));
}

/// Read-only frame inputs supplied by `M3eShell` to the settings drawer.
pub struct M3eSettingsInput<'a> {
    pub palette: &'a M3ePalette,
    pub seed: [u8; 3],
    pub lang: AppLanguage,
    pub is_dark: bool,
    pub edit_mode: bool,
    pub wallpaper_loading: bool,
    pub wallpaper_error: Option<&'a str>,
    pub top_inset: f32,
    pub bottom_inset: f32,
    pub crossfade_ms: u32,
    pub crossfade_style: CrossfadeStyle,
    pub instant_pause: bool,
}

/// Extra runtime state wired into the 4-tab M3E Full Settings view (`Audio`, `Equalizer`, `System`).
pub struct M3eFullSettingsExtras<'a> {
    pub volume: f32,
    pub auto_radio_enabled: bool,
    pub generation_id: u64,
    pub active_voices: usize,
    pub ram: ProcessMemoryMb,
    pub gpu_adapter_name: &'a str,
    pub storage: Option<(&'a mut cache::Storage, &'a Path, &'a mut Option<String>)>,
    pub downloads: Option<&'a mut DownloadsUiState>,
    pub account: Option<&'a mut AccountUiState>,
    pub mascot: Option<&'a mut crate::ui::mascot::MascotEngine>,
    pub actions: &'a mut ViewsActions,
}

/// Actions emitted by the settings drawer during a frame.
#[derive(Default)]
pub struct M3eSettingsOutput {
    pub config_changed: bool,
    pub close_requested: bool,
    pub open_full_settings: bool,
    pub pick_wallpaper: bool,
    pub clear_wallpaper: bool,
    pub toggle_edit_mode: bool,
    pub switch_to_classic: bool,
    pub set_crossfade_ms: Option<u32>,
    pub set_crossfade_style: Option<CrossfadeStyle>,
    pub set_volume: Option<f32>,
    pub set_auto_radio_enabled: Option<bool>,
    pub set_instant_pause: Option<bool>,
    pub save_dsp_config: bool,
    pub needs_repaint: bool,
    pub drawer_rect: Option<Rect>,
    pub scrim_rect: Option<Rect>,
    pub scroll_offset_y: f32,
}

/// Computes docked scrim & sheet bounds strictly between `top_inset` and `bottom_inset`
/// so no drawer or scrim covers the top window chrome (`y < TOP_BAR_H`) or bottom dock.
pub fn compute_drawer_bounds(
    screen: Rect,
    top_inset: f32,
    bottom_inset: f32,
    drawer_width: f32,
    slide_t: f32,
) -> (Rect, Rect) {
    let top = (screen.top() + top_inset.max(0.0)).min(screen.bottom());
    let bottom = (screen.bottom() - bottom_inset.max(0.0)).max(top);
    let sheet_w = drawer_width
        .min((screen.width() - 32.0).max(260.0))
        .min(screen.width());
    let sheet_left = screen.right() - sheet_w * slide_t.clamp(0.0, 1.0);
    let scrim_rect = Rect::from_min_max(pos2(screen.left(), top), pos2(screen.right(), bottom));
    let sheet_rect = Rect::from_min_max(pos2(sheet_left, top), pos2(sheet_left + sheet_w, bottom));
    (scrim_rect, sheet_rect)
}

pub(super) const SETTINGS_DRAWER_OPEN_KEY: &str = "bong_m3e_settings_drawer_open_frame";

/// Renders the spring-animated right slide-in `M3E Studio` Inspector on `Order::Foreground`.
///
/// When `open == false` and the slide spring is settled at `0.0`, returns immediately with zero shapes.
pub fn render_m3e_settings_drawer(
    ctx: &egui::Context,
    open: bool,
    appearance: &mut AppearanceConfig,
    drawer_state: &mut M3eSettingsDrawerState,
    input: M3eSettingsInput<'_>,
) -> M3eSettingsOutput {
    ctx.data_mut(|d| d.insert_temp(Id::new(SETTINGS_DRAWER_OPEN_KEY), open));
    let mut out = M3eSettingsOutput::default();

    let dt = super::motion::frame_animation_dt(ctx);
    drawer_state.open_spring.set_spec(PANEL_SLIDE);
    drawer_state
        .open_spring
        .set_target(if open { 1.0 } else { 0.0 });
    out.needs_repaint |= drawer_state.open_spring.step(dt);

    let slide_t = drawer_state.open_spring.value.clamp(0.0, 1.0);
    if !open && slide_t <= 0.01 && drawer_state.open_spring.is_settled() {
        return out;
    }

    drawer_state.sync_hex_from_config(&appearance.m3e.custom_seed_hex);
    let hotkey_recording = drawer_state.recording_hotkey.is_some()
        || ctx.data(|d| {
            d.get_temp::<bool>(Id::new(crate::ui::hotkeys::HOTKEY_RECORDING_KEY))
                .unwrap_or(false)
        });
    if open && !hotkey_recording && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        out.close_requested = true;
    }

    let screen = ctx.screen_rect();
    if screen.width() <= 0.0 || screen.height() <= 0.0 {
        return out;
    }

    let (scrim_rect, sheet_rect) = compute_drawer_bounds(
        screen,
        input.top_inset,
        input.bottom_inset,
        INSPECTOR_WIDTH_PX,
        slide_t,
    );
    if scrim_rect.height() <= 0.0 {
        return out;
    }
    let sheet_w = sheet_rect.width();

    // Invisible click-outside dismiss region bounded below top chrome and above bottom dock.
    // No dark scrim fill is painted so users can inspect live theme/color changes at 100% brightness.
    M3eLayer::DrawerScrim
        .area()
        .movable(false)
        .constrain(false)
        .fade_in(false)
        .fixed_pos(scrim_rect.min)
        .default_size(scrim_rect.size())
        .show(ctx, |ui| {
            ui.set_clip_rect(scrim_rect);
            let left_rect = Rect::from_min_max(
                scrim_rect.min,
                pos2(sheet_rect.left().max(scrim_rect.left()), scrim_rect.bottom()),
            );
            if open
                && left_rect.width() > 0.0
                && left_rect.height() > 0.0
                && ui.allocate_rect(left_rect, Sense::click()).clicked()
            {
                out.close_requested = true;
            }
        });

    M3eLayer::SideDrawer
        .area()
        .movable(false)
        .fade_in(false)
        .fixed_pos(sheet_rect.min)
        .default_size(sheet_rect.size())
        .constrain_to(sheet_rect)
        .show(ctx, |ui| {
            ui.set_min_size(sheet_rect.size());
            ui.set_max_size(sheet_rect.size());
            ui.set_clip_rect(sheet_rect.intersect(scrim_rect));
            let outer_r = DRAWER_OUTER_RADIUS_PX.round() as u8;
            Frame::new()
                .fill(input.palette.surface_container_low)
                .corner_radius(CornerRadius {
                    nw: outer_r,
                    sw: 26,
                    ne: 0,
                    se: 0,
                })
                .stroke(Stroke::NONE)
                .inner_margin(Margin { bottom: DRAWER_CORNER_CLEARANCE, ..Margin::ZERO })
                .show(ui, |ui| {
                    let body_size = vec2(
                        sheet_w,
                        (sheet_rect.height() - f32::from(DRAWER_CORNER_CLEARANCE)).max(0.0),
                    );
                    ui.set_min_size(body_size);
                    ui.set_max_size(body_size);

                    render_drawer_header(ui, input.palette, input.lang, &mut out);

                    let clip_margin = ui.visuals().clip_rect_margin;
                    ui.visuals_mut().clip_rect_margin = 0.0;
                    let mut scroll_frame = Frame::new()
                        .inner_margin(Margin { left: DRAWER_CORNER_CLEARANCE, ..Margin::ZERO })
                        .begin(ui);
                    let scroll = m3e_vertical_scroll(&mut scroll_frame.content_ui, "bong_m3e_settings_scroll", false, |ui| {
                        let right_pad =
                            (DRAWER_SCROLL_SIDE_PAD_PX + DRAWER_SCROLLBAR_GUTTER_PX).round() as i8;
                        Frame::new()
                            .inner_margin(Margin {
                                left: 0,
                                right: right_pad,
                                top: 6,
                                bottom: 28,
                            })
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.spacing_mut().item_spacing.y = 12.0;

                                let full_btn_w = ui.available_width();
                                if tonal_pill_button(
                                    ui,
                                    tr(
                                        input.lang,
                                        "Mở Cài đặt đầy đủ →",
                                        "Open Full Settings →",
                                    ),
                                    true,
                                    input.palette.primary,
                                    input.palette.on_primary,
                                    vec2(full_btn_w, 36.0),
                                ) {
                                    out.open_full_settings = true;
                                }

                                render_group_expressive_palette(
                                    ui,
                                    appearance,
                                    drawer_state,
                                    &input,
                                    &mut out,
                                );
                                render_group_color_scheme(
                                    ui,
                                    appearance,
                                    drawer_state,
                                    &input,
                                    &mut out,
                                );
                                render_group_font_pairing(
                                    ui,
                                    appearance,
                                    drawer_state,
                                    &input,
                                    &mut out,
                                );
                                render_group_bento_color_strategy(
                                    ui,
                                    appearance,
                                    drawer_state,
                                    &input,
                                    &mut out,
                                );
                                render_group_surfaces_randomizer(ui, appearance, &input, &mut out);
                                render_group_motion_preset(
                                    ui,
                                    appearance,
                                    drawer_state,
                                    &input,
                                    &mut out,
                                );
                                if tonal_pill_button(
                                    ui,
                                    tr(
                                        input.lang,
                                        "Âm thanh & Equalizer →",
                                        "Audio & Equalizer →",
                                    ),
                                    true,
                                    input.palette.secondary_container,
                                    input.palette.on_secondary_container,
                                    vec2(full_btn_w, 36.0),
                                ) {
                                    drawer_state.active_tab = M3eSettingsTab::Audio;
                                    out.open_full_settings = true;
                                }
                                render_group_clock_styles(ui, appearance, &input, &mut out);
                            });
                    });
                    scroll_frame.end(ui);
                    ui.visuals_mut().clip_rect_margin = clip_margin;
                    let can_up = scroll.state.offset.y > 1.0;
                    let can_down =
                        scroll.state.offset.y + scroll.inner_rect.height() < scroll.content_size.y - 1.0;
                    crate::ui::classic::queue::paint_scroll_edge_fades(
                        ui.painter(),
                        scroll.inner_rect,
                        input.palette.surface_container_low,
                        STUDIO_EDGE_FADE_H,
                        can_up,
                        can_down,
                    );
                });
        });

    out.drawer_rect = Some(sheet_rect);
    out.scrim_rect = Some(scrim_rect);
    enforce_m3e_layer_stack(ctx);
    out
}

/// Renders full Settings with pinned navigation and a scrolling content pane.
pub fn render_m3e_full_settings_view(
    ui: &mut Ui,
    appearance: &mut AppearanceConfig,
    drawer_state: &mut M3eSettingsDrawerState,
    input: M3eSettingsInput<'_>,
    mut extras: Option<M3eFullSettingsExtras<'_>>,
) -> M3eSettingsOutput {
    let mut out = M3eSettingsOutput::default();
    drawer_state.sync_hex_from_config(&appearance.m3e.custom_seed_hex);
    let p = input.palette;
    let lang = input.lang;

    let floating_clearance =
        if super::shell::is_floating_player_bar(appearance.m3e.player_bar_style) {
            super::shell::playbar_reserved_bottom_height(appearance.m3e.player_bar_style) + 12.0
        } else {
            0.0
        };
    if drawer_state.active_tab != M3eSettingsTab::Shortcuts {
        drawer_state.recording_hotkey = None;
    }
    let is_recording = drawer_state.recording_hotkey.is_some();
    ui.ctx().data_mut(|d| {
        d.insert_temp(
            Id::new(crate::ui::hotkeys::HOTKEY_RECORDING_KEY),
            is_recording,
        );
    });
    if let Some(target) = drawer_state.recording_hotkey {
        match crate::ui::hotkeys::capture_binding_from_input(ui.ctx()) {
            crate::ui::hotkeys::CaptureResult::Cancelled => {
                drawer_state.recording_hotkey = None;
                out.needs_repaint = true;
            }
            crate::ui::hotkeys::CaptureResult::Captured(binding) => {
                let swapped = crate::ui::hotkeys::rebind_or_swap(
                    &mut appearance.m3e.hotkeys,
                    target,
                    binding.clone(),
                );
                drawer_state.hotkey_conflict_notice = swapped.map(|other| (target, other, binding));
                drawer_state.recording_hotkey = None;
                out.config_changed = true;
                out.needs_repaint = true;
            }
            crate::ui::hotkeys::CaptureResult::None => {}
        }
    }

    let desktop = ui.available_width() >= 640.0;
    if drawer_state
        .last_desktop_rail
        .is_some_and(|prev| prev != desktop)
    {
        drawer_state.reset_scroll_next_frame = true;
    }
    drawer_state.last_desktop_rail = Some(desktop);
    if !desktop {
        drawer_state
            .studio_sub_spring
            .snap(f32::from(drawer_state.active_tab == M3eSettingsTab::Studio));
    }
    let mut render_content =
        |ui: &mut Ui, state: &mut M3eSettingsDrawerState, out: &mut M3eSettingsOutput| {
            render_full_settings_content(
                ui,
                appearance,
                state,
                &input,
                extras.as_mut(),
                out,
                floating_clearance,
            );
        };
    Frame::new()
        .inner_margin(Margin {
            left: 22,
            right: 22,
            top: 8,
            bottom: 0,
        })
        .show(ui, |ui| {
            if desktop {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 16.0;
                    render_settings_rail(
                        ui,
                        drawer_state,
                        p,
                        input.is_dark,
                        lang,
                        &mut out.needs_repaint,
                    );
                    let pane = ui.available_size();
                    ui.allocate_ui_with_layout(pane, Layout::top_down(Align::LEFT), |ui| {
                        ui.set_width(pane.x);
                        render_content(ui, drawer_state, &mut out);
                    });
                });
            } else {
                ui.spacing_mut().item_spacing.y = 8.0;
                render_settings_navigation(
                    ui,
                    drawer_state,
                    p,
                    input.is_dark,
                    lang,
                    false,
                    &mut out.needs_repaint,
                );
                render_content(ui, drawer_state, &mut out);
            }
        });
    out
}

fn render_full_settings_content(
    ui: &mut Ui,
    appearance: &mut AppearanceConfig,
    drawer_state: &mut M3eSettingsDrawerState,
    input: &M3eSettingsInput<'_>,
    extras: Option<&mut M3eFullSettingsExtras<'_>>,
    out: &mut M3eSettingsOutput,
    floating_clearance: f32,
) {
    let reset_scroll = std::mem::take(&mut drawer_state.reset_scroll_next_frame);
    let clip_margin = ui.visuals().clip_rect_margin;
    ui.visuals_mut().clip_rect_margin = 0.0;
    let scroll_out = m3e_vertical_scroll(ui, "bong_m3e_full_settings_scroll", reset_scroll, |ui| {
        let studio_module = (drawer_state.active_tab == M3eSettingsTab::Studio)
            .then_some(drawer_state.studio_module);
        let content_since = crate::ui::arrive::group(
            ui,
            (
                "m3e_full_settings_content",
                drawer_state.active_tab,
                studio_module,
                drawer_state.arrive_epoch,
            ),
        );
        let avail_w = ui.available_width();
        let col_gap = 16.0;
        match drawer_state.active_tab {
            M3eSettingsTab::Studio => {
                render_studio_module(ui, appearance, drawer_state, input, out, content_since);
            }
            M3eSettingsTab::BongPet => {
                crate::ui::arrive::item(ui, content_since, 1, crate::ui::arrive::RISE, |ui| {
                    if let Some(mascot) = extras.and_then(|e| e.mascot.as_deref_mut()) {
                        let panel_theme = crate::ui::mascot::MascotPanelTheme::from_m3e(
                            input.palette,
                            input.is_dark,
                            input.lang,
                        );
                        out.needs_repaint |=
                            crate::ui::mascot::render_bong_pet_settings(ui, mascot, &panel_theme);
                    }
                });
            }
            M3eSettingsTab::Audio => {
                crate::ui::arrive::item(ui, content_since, 1, crate::ui::arrive::RISE, |ui| {
                    render_settings_audio_tab(
                        ui,
                        avail_w,
                        col_gap,
                        appearance,
                        drawer_state,
                        input,
                        extras,
                        out,
                    );
                });
            }
            M3eSettingsTab::Equalizer => {
                crate::ui::arrive::item(ui, content_since, 1, crate::ui::arrive::RISE, |ui| {
                    render_settings_equalizer_tab(ui, appearance, drawer_state, input, extras, out);
                });
            }
            M3eSettingsTab::System => {
                crate::ui::arrive::item(ui, content_since, 1, crate::ui::arrive::RISE, |ui| {
                    render_settings_system_tab(
                        ui,
                        avail_w,
                        col_gap,
                        appearance,
                        drawer_state,
                        input,
                        extras,
                        out,
                    );
                });
            }
            M3eSettingsTab::Shortcuts => {
                render_settings_shortcuts_tab(
                    ui,
                    content_since,
                    appearance,
                    drawer_state,
                    input,
                    out,
                );
            }
        }
        ui.add_space(24.0 + floating_clearance);
    });
    ui.visuals_mut().clip_rect_margin = clip_margin;
    out.scroll_offset_y = scroll_out.state.offset.y;
}

const STUDIO_SUB_GAP: f32 = 4.0;
const STUDIO_SUB_ROW_H: f32 = 30.0;
const STUDIO_SUB_ROW_GAP: f32 = 4.0;
const STUDIO_SUB_PAD: f32 = 6.0;
const STUDIO_SUB_CONTAINER_INSET: f32 = 8.0;
const STUDIO_SUB_ROWS_H: f32 = 4.0 * STUDIO_SUB_ROW_H + 3.0 * STUDIO_SUB_ROW_GAP;
const STUDIO_SUB_BOX_H: f32 = STUDIO_SUB_ROWS_H + 2.0 * STUDIO_SUB_PAD;
const STUDIO_SUB_TOTAL_H: f32 = STUDIO_SUB_GAP + STUDIO_SUB_BOX_H;

fn render_settings_rail(
    ui: &mut Ui,
    state: &mut M3eSettingsDrawerState,
    palette: &M3ePalette,
    is_dark: bool,
    lang: AppLanguage,
    needs_repaint: &mut bool,
) {
    const WIDTH: f32 = 196.0;
    const RAIL_BASE_H: f32 = 6.0 * 34.0 + 5.0 * 4.0 + RAIL_BOTTOM_SPACE as f32;
    const PAD: Margin = Margin {
        left: 14,
        right: 14,
        top: 20,
        bottom: 12,
    };
    let height = ui.available_height();
    ui.allocate_ui_with_layout(vec2(WIDTH, height), Layout::top_down(Align::LEFT), |ui| {
        ui.set_width(WIDTH);
        Frame::new()
            .fill(palette.surface_container_low)
            .corner_radius(18.0)
            .inner_margin(PAD)
            .show(ui, |ui| {
                ui.set_width(WIDTH - f32::from(PAD.left) - f32::from(PAD.right));
                ui.set_min_height((height - f32::from(PAD.top) - f32::from(PAD.bottom)).max(0.0));
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.add_space(10.0);
                    ui.label(
                        RichText::new(tr(lang, "Cài đặt", "Settings"))
                            .font(fonts::font_display_round(ui.ctx(), 16.0))
                            .color(palette.on_surface),
                    );
                });
                ui.add_space(6.0);
                let viewport_h = ui.available_height().max(0.0);
                let mut scroll_area = egui::ScrollArea::vertical()
                    .id_salt("m3e_settings_rail")
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden);
                if let Some(scroll_id) = state.rail_scroll_id {
                    if let Some(st) = egui::scroll_area::State::load(ui.ctx(), scroll_id) {
                        let expected_h = RAIL_BASE_H
                            + state.studio_sub_spring.value.clamp(0.0, 1.0) * STUDIO_SUB_TOTAL_H;
                        let max_y = (expected_h - viewport_h).max(0.0);
                        if st.offset.y > max_y {
                            scroll_area = scroll_area.vertical_scroll_offset(max_y);
                        }
                    }
                }
                let clip_margin = ui.visuals().clip_rect_margin;
                ui.visuals_mut().clip_rect_margin = 0.0;
                let mut scroll = scroll_area.show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    render_settings_navigation(
                        ui,
                        state,
                        palette,
                        is_dark,
                        lang,
                        true,
                        needs_repaint,
                    );
                    ui.add_space(f32::from(RAIL_BOTTOM_SPACE));
                });
                ui.visuals_mut().clip_rect_margin = clip_margin;
                state.rail_scroll_id = Some(scroll.id);
                let actual_max_y = (scroll.content_size.y - scroll.inner_rect.height()).max(0.0);
                if scroll.state.offset.y > actual_max_y + 0.5 {
                    scroll.state.offset.y = actual_max_y;
                    scroll.state.store(ui.ctx(), scroll.id);
                }
                crate::ui::classic::queue::paint_scroll_edge_fades(
                    ui.painter(),
                    scroll.inner_rect,
                    palette.surface_container_low,
                    SETTINGS_EDGE_FADE_H,
                    scroll.state.offset.y > 1.0,
                    scroll.state.offset.y + scroll.inner_rect.height()
                        < scroll.content_size.y - 1.0,
                );
            });
    });
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum SettingsNavId {
    Tab(M3eSettingsTab),
    Module(StudioModule),
}

fn render_settings_navigation(
    ui: &mut Ui,
    state: &mut M3eSettingsDrawerState,
    palette: &M3ePalette,
    is_dark: bool,
    lang: AppLanguage,
    rail: bool,
    needs_repaint: &mut bool,
) {
    let tabs = [
        (M3eSettingsTab::Studio, "M3E Studio", IconKey::Tune),
        (M3eSettingsTab::BongPet, "Bông Pet", IconKey::Randomize),
        (
            M3eSettingsTab::Audio,
            tr(lang, "Âm thanh", "Audio"),
            IconKey::MusicNote,
        ),
        (M3eSettingsTab::Equalizer, "Equalizer", IconKey::Equalizer),
        (
            M3eSettingsTab::System,
            tr(lang, "Hệ thống", "System"),
            IconKey::Gear,
        ),
        (
            M3eSettingsTab::Shortcuts,
            tr(lang, "Phím tắt", "Shortcuts"),
            IconKey::Keyboard,
        ),
    ];
    let modules = StudioModule::options(lang);
    let previous = (state.active_tab, state.studio_module);
    if rail {
        *needs_repaint |= render_settings_nav_rail(ui, state, palette, is_dark, &tabs, modules);
    } else {
        let tabs = tabs.map(|(tab, label, _)| (tab, SettingsNavId::Tab(tab), label));
        if let Some(tab) = settings_nav_row(ui, palette, tabs, state.active_tab, 32.0) {
            state.active_tab = tab;
        }
        if state.active_tab == M3eSettingsTab::Studio {
            let mods = modules.map(|(m, label)| (m, SettingsNavId::Module(m), label));
            if let Some(module) = settings_nav_row(ui, palette, mods, state.studio_module, 28.0) {
                state.studio_module = module;
            }
        }
    }
    if previous != (state.active_tab, state.studio_module) {
        let target = f32::from(state.active_tab == M3eSettingsTab::Studio);
        if !rail {
            state.studio_sub_spring.snap(target);
        }
        state.arrive_epoch = state.arrive_epoch.wrapping_add(1);
        state.reset_scroll_next_frame = true;
        *needs_repaint = true;
        ui.ctx().request_repaint();
    }
}

fn render_settings_nav_rail(
    ui: &mut Ui,
    state: &mut M3eSettingsDrawerState,
    palette: &M3ePalette,
    is_dark: bool,
    tabs: &[(M3eSettingsTab, &str, IconKey)],
    modules: [(StudioModule, &str); 4],
) -> bool {
    let previous_tab = state.active_tab;
    let dt = super::motion::frame_animation_dt(ui.ctx());
    let mut needs_repaint = false;
    let mut stepped_closing = false;
    let mut deferred_step = false;
    for (index, &(tab, label, icon)) in tabs.iter().enumerate() {
        if tab == M3eSettingsTab::Studio {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                if settings_nav_pill(
                    ui,
                    palette,
                    SettingsNavId::Tab(tab),
                    label,
                    state.active_tab == tab,
                    true,
                    vec2(ui.available_width(), 34.0),
                    SettingsNavItem::Primary(icon),
                ) {
                    state.active_tab = tab;
                }
                let open = state.active_tab == M3eSettingsTab::Studio;
                // egui resolves clicks from the previous layout before this rail is drawn.
                // If a later tab was clicked, let that tab handle the frame's closing step.
                deferred_step = previous_tab == M3eSettingsTab::Studio
                    && open
                    && tabs[index + 1..].iter().any(|&(later, _, _)| {
                        ui.ctx()
                            .read_response(settings_nav_widget_id(SettingsNavId::Tab(later)))
                            .is_some_and(|response| response.clicked())
                    });
                if !deferred_step {
                    state.studio_sub_spring.set_target(f32::from(open));
                    needs_repaint |= state.studio_sub_spring.step(dt);
                    stepped_closing = previous_tab == M3eSettingsTab::Studio && !open;
                }
                render_studio_submodules(ui, state, palette, is_dark, modules);
            });
        } else if settings_nav_pill(
            ui,
            palette,
            SettingsNavId::Tab(tab),
            label,
            state.active_tab == tab,
            true,
            vec2(ui.available_width(), 34.0),
            SettingsNavItem::Primary(icon),
        ) {
            state.active_tab = tab;
        }
    }
    let open = state.active_tab == M3eSettingsTab::Studio;
    state.studio_sub_spring.set_target(f32::from(open));
    if deferred_step || (previous_tab == M3eSettingsTab::Studio && !open && !stepped_closing) {
        needs_repaint |= state.studio_sub_spring.step(dt);
    }
    needs_repaint
}

fn render_studio_submodules(
    ui: &mut Ui,
    state: &mut M3eSettingsDrawerState,
    palette: &M3ePalette,
    is_dark: bool,
    modules: [(StudioModule, &str); 4],
) {
    let t = state.studio_sub_spring.value.clamp(0.0, 1.0);
    if t <= 0.0 {
        return;
    }
    let width = ui.available_width();
    let (visible, _) = ui.allocate_exact_size(vec2(width, t * STUDIO_SUB_TOTAL_H), Sense::empty());
    let clip = ui.clip_rect().intersect(visible);
    if !clip.is_positive() {
        return;
    }
    let group_bg = if is_dark {
        palette.surface_container
    } else {
        palette.surface_container_highest
    };
    let container_min = visible.min + vec2(STUDIO_SUB_CONTAINER_INSET, STUDIO_SUB_GAP);
    let container_w = (width - STUDIO_SUB_CONTAINER_INSET).max(1.0);
    let container_h = (visible.max.y - container_min.y).clamp(0.0, STUDIO_SUB_BOX_H);
    if container_h > 0.0 {
        ui.painter().with_clip_rect(clip).rect_filled(
            Rect::from_min_size(container_min, vec2(container_w, container_h)),
            CornerRadius::same(14),
            unorm_tint(group_bg, t),
        );
    }
    let rows = Rect::from_min_size(
        container_min + vec2(STUDIO_SUB_PAD, STUDIO_SUB_PAD),
        vec2((container_w - 2.0 * STUDIO_SUB_PAD).max(1.0), STUDIO_SUB_ROWS_H),
    );
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("m3e_settings_studio_submodules")
            .max_rect(rows)
            .layout(Layout::top_down(Align::LEFT)),
    );
    child.spacing_mut().item_spacing.y = STUDIO_SUB_ROW_GAP;
    child.set_clip_rect(clip);
    child.set_opacity(t);
    let interactive = state.active_tab == M3eSettingsTab::Studio;
    for (module, label) in modules {
        if settings_nav_pill(
            &mut child,
            palette,
            SettingsNavId::Module(module),
            label,
            state.studio_module == module,
            interactive,
            vec2(rows.width(), STUDIO_SUB_ROW_H),
            SettingsNavItem::Submodule(module.icon()),
        ) {
            state.studio_module = module;
        }
    }
}

#[derive(Clone, Copy)]
enum SettingsNavItem {
    Strip,
    Primary(IconKey),
    Submodule(IconKey),
}

fn settings_nav_row<T: Copy + Eq, const N: usize>(
    ui: &mut Ui,
    palette: &M3ePalette,
    options: [(T, SettingsNavId, &str); N],
    active: T,
    height: f32,
) -> Option<T> {
    const GAP: f32 = 6.0;
    let font = font_medium(ui.ctx(), 12.5);
    let widths = options.map(|(_, _, label)| {
        ui.painter()
            .layout_no_wrap(label.to_owned(), font.clone(), palette.on_surface)
            .size()
            .x
            + 24.0
    });
    let total: f32 = widths.iter().sum();
    let row_width = (ui.available_width() - GAP * (N - 1) as f32).max(1.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        let mut picked = None;
        for ((value, nav_id, label), width) in options.into_iter().zip(widths) {
            let width = (width * row_width / total).floor();
            if settings_nav_pill(
                ui,
                palette,
                nav_id,
                label,
                value == active,
                true,
                vec2(width, height),
                SettingsNavItem::Strip,
            ) {
                picked = Some(value);
            }
        }
        picked
    })
    .inner
}

fn settings_nav_widget_id(nav_id: SettingsNavId) -> Id {
    Id::new(("m3e_settings_nav", nav_id))
}

#[allow(clippy::too_many_arguments)]
fn settings_nav_pill(
    ui: &mut Ui,
    palette: &M3ePalette,
    nav_id: SettingsNavId,
    label: &str,
    active: bool,
    interactive: bool,
    size: Vec2,
    item: SettingsNavItem,
) -> bool {
    let (rect, _) = ui.allocate_exact_size(size, Sense::empty());
    let id = settings_nav_widget_id(nav_id);
    let response = if interactive {
        ui.interact(rect, id, Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand)
    } else {
        ui.interact(rect, id, Sense::empty())
    };
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, interactive, active, label)
    });
    let state_alpha = if interactive {
        m3e_state_layer_alpha(&response)
    } else {
        0.0
    };
    let (fill, ink) = if active {
        let (fill, ink) = if matches!(item, SettingsNavItem::Submodule(_)) {
            (palette.primary, palette.on_primary)
        } else {
            (palette.primary_container, palette.on_primary_container)
        };
        (mix_rgb(fill, ink, state_alpha), ink)
    } else if matches!(item, SettingsNavItem::Strip) {
        (
            mix_rgb(palette.surface_container, palette.on_surface, state_alpha),
            palette.on_surface,
        )
    } else {
        (
            unorm_tint(palette.on_surface, state_alpha),
            palette.on_surface,
        )
    };
    let painter = ui.painter();
    if ui.is_rect_visible(rect) {
        if fill != Color32::TRANSPARENT {
            painter.rect_filled(rect, rect.height() * 0.5, fill);
        }
        let text_inset = match item {
            SettingsNavItem::Primary(icon) => {
                vector::paint_icon(
                    painter,
                    icon,
                    pos2(rect.left() + 19.0, rect.center().y),
                    18.0,
                    ink,
                );
                38.0
            }
            SettingsNavItem::Submodule(icon) => {
                vector::paint_icon(
                    painter,
                    icon,
                    pos2(rect.left() + 16.0, rect.center().y),
                    15.5,
                    ink,
                );
                32.0
            }
            SettingsNavItem::Strip => 8.0,
        };
        let mut font = font_medium(ui.ctx(), 12.5);
        let mut text = painter.layout_no_wrap(label.to_owned(), font.clone(), ink);
        let text_width = (rect.width() - text_inset - 8.0).max(1.0);
        if text.size().x > text_width {
            font.size *= text_width / text.size().x;
            text = painter.layout_no_wrap(label.to_owned(), font, ink);
        }
        let x = if matches!(item, SettingsNavItem::Strip) {
            rect.center().x - text.size().x * 0.5
        } else {
            rect.left() + text_inset
        };
        painter.with_clip_rect(rect).galley(
            pos2(x, rect.center().y - text.size().y * 0.5),
            text,
            ink,
        );
    }
    interactive && response.clicked()
}

fn render_studio_module(
    ui: &mut Ui,
    appearance: &mut AppearanceConfig,
    state: &mut M3eSettingsDrawerState,
    input: &M3eSettingsInput<'_>,
    out: &mut M3eSettingsOutput,
    content_since: Option<f64>,
) {
    let groups = state.studio_module.groups();
    let mut render_column = |ui: &mut Ui, start, step| {
        ui.spacing_mut().item_spacing.y = 12.0;
        for (index, &group) in groups.iter().enumerate().skip(start).step_by(step) {
            crate::ui::arrive::item(ui, content_since, index, crate::ui::arrive::RISE, |ui| {
                match group {
                    StudioGroup::ExpressivePalette => render_group_expressive_palette(ui, appearance, state, input, out),
                    StudioGroup::ColorScheme => render_group_color_scheme(ui, appearance, state, input, out),
                    StudioGroup::SeedWallpaper => render_group_seed_and_wallpaper(ui, appearance, state, input, out),
                    StudioGroup::Contrast => render_group_contrast(ui, appearance, state, input, out),
                    StudioGroup::BentoColor => render_group_bento_color_strategy(ui, appearance, state, input, out),
                    StudioGroup::SurfacesRandomizer => render_group_surfaces_randomizer(ui, appearance, input, out),
                    StudioGroup::BlockDecor => render_group_block_decor(ui, appearance, state, input, out),
                    StudioGroup::FontPairing => render_group_font_pairing(ui, appearance, state, input, out),
                    StudioGroup::ClockStyles => render_group_clock_styles(ui, appearance, input, out),
                    StudioGroup::CornerRadius => render_group_corner_radius(ui, appearance, input, out),
                    StudioGroup::Motion => render_group_motion_preset(ui, appearance, state, input, out),
                    StudioGroup::CanvasWidgets => render_group_canvas_widgets(ui, appearance, state, input, out),
                    StudioGroup::Personalization => render_group_personalization(ui, appearance, input, out),
                    StudioGroup::PlayerTypography => render_group_player_and_typography(ui, appearance, state, input, out),
                }
            });
        }
    };

    if ui.available_width() >= 740.0 {
        ui.spacing_mut().item_spacing.x = 16.0;
        ui.columns(2, |columns| {
            for (index, column) in columns.iter_mut().enumerate() {
                render_column(column, index, 2);
            }
        });
    } else {
        render_column(ui, 0, 1);
    }
}

fn render_drawer_header(
    ui: &mut Ui,
    palette: &M3ePalette,
    lang: AppLanguage,
    out: &mut M3eSettingsOutput,
) {
    let outer_r = DRAWER_OUTER_RADIUS_PX.round() as u8;
    Frame::new()
        .fill(palette.surface_container_low)
        .corner_radius(CornerRadius {
            nw: outer_r,
            ne: 0,
            sw: 0,
            se: 0,
        })
        .stroke(Stroke::NONE)
        .inner_margin(Margin {
            left: 18,
            right: 14,
            top: 16,
            bottom: 12,
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(m3e_text(lang, M3eTextKey::M3eSettings))
                        .font(font_semibold(ui.ctx(), 18.0))
                        .color(palette.on_surface),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let (rect, resp) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::click());
                    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                    let rounding = CornerRadius::same(18);
                    ui.painter().rect_filled(
                        rect,
                        rounding,
                        mix_rgb(
                            palette.surface_container_high,
                            palette.on_surface,
                            m3e_state_layer_alpha(&resp),
                        ),
                    );
                    vector::paint_icon(
                        ui.painter(),
                        IconKey::Close,
                        rect.center(),
                        15.0,
                        palette.on_surface,
                    );
                    if resp.clicked() {
                        out.close_requested = true;
                    }
                });
            });
        });
}

fn inspector_group(ui: &mut Ui, palette: &M3ePalette, add_contents: impl FnOnce(&mut Ui)) {
    let side_pad = (group_outer_radius_px() * 0.68).ceil().max(14.0) as i8;
    inspector_group_with_side_pad(ui, palette, side_pad, add_contents);
}

fn inspector_group_with_side_pad(
    ui: &mut Ui,
    palette: &M3ePalette,
    side_pad: i8,
    add_contents: impl FnOnce(&mut Ui),
) {
    Frame::new()
        .fill(palette.surface_container)
        .corner_radius(concentric_corner_radius(
            DRAWER_OUTER_RADIUS_PX,
            DRAWER_SCROLL_SIDE_PAD_PX,
        ))
        .stroke(Stroke::NONE)
        .inner_margin(Margin::symmetric(side_pad, GROUP_PAD_PX as i8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 10.0;
            add_contents(ui);
        });
}

const OPTION_LABEL_SIZE: f32 = 13.5;

fn group_title(ui: &mut Ui, palette: &M3ePalette, text: &str) {
    ui.add_space(5.0);
    ui.label(
        RichText::new(text)
            .font(font_semibold(ui.ctx(), 16.0))
            .color(palette.on_surface),
    );
    ui.add_space(2.0);
}

fn option_row_label(ui: &Ui, palette: &M3ePalette, label: &str) -> RichText {
    RichText::new(label)
        .font(font_medium(ui.ctx(), OPTION_LABEL_SIZE))
        .color(palette.on_surface_variant)
}

fn switch_row(
    ui: &mut Ui,
    palette: &M3ePalette,
    label: &str,
    on: bool,
    motion: M3eMotionPreset,
    state: &mut ExpressiveSwitchState,
    needs_repaint: &mut bool,
) -> bool {
    let mut toggled = false;
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            vec2((ui.available_width() - 60.0).max(100.0), 32.0),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.add(egui::Label::new(option_row_label(ui, palette, label)).wrap());
            },
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let (sw_resp, sw_rep) = m3e_expressive_switch(ui, on, palette, motion, state);
            *needs_repaint |= sw_rep;
            if sw_resp.clicked() {
                toggled = true;
            }
        });
    });
    toggled
}

pub(super) const PALETTE_PRESETS: [M3eColorPreset; 11] = [
    M3eColorPreset::Indigo,
    M3eColorPreset::Emerald,
    M3eColorPreset::Coral,
    M3eColorPreset::OceanBlue,
    M3eColorPreset::Honey,
    M3eColorPreset::Monochrome,
    M3eColorPreset::Sage,
    M3eColorPreset::Teal,
    M3eColorPreset::Rose,
    M3eColorPreset::Terracotta,
    M3eColorPreset::Lavender,
];

#[cfg(test)]
pub(super) fn swatch_label(
    painter: &egui::Painter,
    rect: Rect,
    text: &str,
    palette_card: bool,
) -> (Pos2, std::sync::Arc<egui::Galley>) {
    let (left, bottom) = if palette_card { (14., 10.) } else { (15., 12.) };
    let font = font_medium(painter.ctx(), 12.0);
    let layout = |size| {
        painter.layout_no_wrap(
            text.to_owned(),
            egui::FontId::new(size, font.family.clone()),
            Color32::WHITE,
        )
    };
    let mut label = layout(font.size);
    let right = if palette_card {
        rect.width() * 0.5 - 6.0
    } else {
        rect.width() * studio_swatches::SCHEME_LABEL_FRACTION - 3.0
    };
    let width = (right - left).max(1.0);
    let mut size = font.size;
    if label.mesh_bounds.width() > width {
        size *= width / label.mesh_bounds.width();
        label = layout(size);
    }
    while !palette_card && label.mesh_bounds.width() > width && size > 1.0 {
        size = (size * (width / label.mesh_bounds.width()).min(0.95)).max(1.0);
        label = layout(size);
    }
    let ink = label.mesh_bounds;
    (
        pos2(rect.left() + left - ink.left(), rect.bottom() - bottom - ink.bottom()),
        label,
    )
}

const SWATCH_LABEL_SIZE: f32 = 11.0;
const SWATCH_LABEL_INSET: f32 = 10.0;

fn swatch_label_uniform(
    painter: &egui::Painter,
    rect: Rect,
    text: &str,
    palette_card: bool,
) -> (Pos2, std::sync::Arc<egui::Galley>, Rect) {
    let baseline_inset = 13.0;
    let fraction = if palette_card { 0.5 } else { studio_swatches::SCHEME_LABEL_FRACTION };
    let safe_right = rect.left() + rect.width() * fraction - 3.0;
    let safe_width = safe_right - rect.left() - SWATCH_LABEL_INSET;
    let font = font_medium(painter.ctx(), SWATCH_LABEL_SIZE);
    let layout = |text: &str| painter.layout_no_wrap(text.to_owned(), font.clone(), Color32::WHITE);
    let mut label = layout(text);
    if label.mesh_bounds.width() > safe_width {
        // Try every word boundary so even the longer localized names fit in two lines.
        let mut best_width = f32::INFINITY;
        let mut split_at = None;
        for (index, _) in text.match_indices(' ') {
            let width = layout(&text[..index]).mesh_bounds.width()
                .max(layout(&text[index + 1..]).mesh_bounds.width());
            if width < best_width {
                best_width = width;
                split_at = Some(index);
            }
        }
        if let Some(index) = split_at {
            label = layout(&format!("{}\n{}", &text[..index], &text[index + 1..]));
        }
    }
    let ink = label.mesh_bounds;
    let last_baseline = label.rows.last().and_then(|row| row.glyphs.first())
        .map_or(0.0, |glyph| glyph.pos.y);
    let position = pos2(
        rect.left() + SWATCH_LABEL_INSET - ink.left(),
        rect.bottom() - baseline_inset - last_baseline,
    );
    (position, label, rect)
}

fn render_group_expressive_palette(
    ui: &mut Ui,
    appearance: &mut AppearanceConfig,
    drawer_state: &mut M3eSettingsDrawerState,
    input: &M3eSettingsInput<'_>,
    out: &mut M3eSettingsOutput,
) {
    let p = input.palette;
    let lang = input.lang;
    let motion = appearance.m3e.motion_preset;
    let preset_swatches = *drawer_state.preset_swatches_for(appearance.m3e.contrast);

    inspector_group(ui, p, |ui| {
        group_title(ui, p, m3e_text(lang, M3eTextKey::ExpressivePalette));

        let gap = 8.0;
        let avail = ui.available_width();
        let cols = if avail < 360.0 { 2usize } else { 3usize };
        let tile_w = ((avail - gap * (cols - 1) as f32) / cols as f32)
            .floor()
            .max(64.0);
        let tile_h = (tile_w * 0.62).clamp(64.0, 76.0);
        let total = PALETTE_PRESETS.len();
        let rows = total.div_ceil(cols);
        let rounding = CornerRadius::same(20);

        for row in 0..rows {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for col in 0..cols {
                    let idx = row * cols + col;
                    if let Some(&preset) = PALETTE_PRESETS.get(idx) {
                        let active = appearance.m3e.seed_source == M3eSeedSource::Preset
                            && appearance.m3e.color_preset == preset;
                        let (rect, resp) =
                            ui.allocate_exact_size(vec2(tile_w, tile_h), Sense::click());
                        let label = m3e_color_preset_label(lang, preset);
                        let resp = resp
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .on_hover_text(label);

                        if ui.is_rect_visible(rect) {
                            let tones = preset_swatches[idx];
                            let (label_pos, galley, art_rect) =
                                swatch_label_uniform(ui.painter(), rect, label, true);
                            ui.painter().rect_filled(rect, rounding, tones[0]);
                            drawer_state.palette_meshes[idx].paint(ui.painter(), art_rect, tones, |size| {
                                studio_swatches::palette_mesh(size, idx, tones)
                            });
                            let state_alpha = m3e_state_layer_alpha(&resp);
                            if state_alpha > 0.0 {
                                ui.painter().rect_filled(rect, rounding, unorm_tint(Color32::WHITE, state_alpha));
                            }

                            ui.painter().galley_with_override_text_color(
                                label_pos + vec2(0.0, 1.0),
                                galley.clone(),
                                unorm_black(0.70),
                            );
                            ui.painter().galley(label_pos, galley, Color32::WHITE);

                            if active {
                                ui.painter().rect_stroke(rect, rounding, Stroke::new(2.5_f32, Color32::WHITE), StrokeKind::Inside);
                                let check = pos2(rect.right() - 14.0, rect.top() + 14.0);
                                ui.painter().circle_filled(check, 8.5, Color32::WHITE);
                                ui.painter().add(Shape::line(
                                    vec![check + vec2(-3.6, 0.2), check + vec2(-1.0, 2.8), check + vec2(3.8, -2.6)],
                                    Stroke::new(1.8_f32, tones[0]),
                                ));
                            }
                        }

                        if resp.clicked()
                            && (appearance.m3e.seed_source != M3eSeedSource::Preset
                                || appearance.m3e.color_preset != preset)
                        {
                            appearance.m3e.color_preset = preset;
                            appearance.m3e.seed_source = M3eSeedSource::Preset;
                            out.config_changed = true;
                        }
                    }
                }
            });
        }

        if switch_row(
            ui,
            p,
            m3e_text(lang, M3eTextKey::LightModeSwitch),
            !input.is_dark,
            motion,
            &mut drawer_state.light_mode_switch,
            &mut out.needs_repaint,
        ) {
            appearance.theme_mode = if input.is_dark {
                ThemeMode::Light
            } else {
                ThemeMode::Dark
            };
            out.config_changed = true;
        }
    });
}

fn render_group_surfaces_randomizer(
    ui: &mut Ui,
    appearance: &mut AppearanceConfig,
    input: &M3eSettingsInput<'_>,
    out: &mut M3eSettingsOutput,
) {
    inspector_group(ui, input.palette, |ui| {
        group_title(ui, input.palette, studio_decor_title(input.lang));
        let decor = render_studio_decor_controls(
            ui, &mut appearance.m3e, input.palette, input.lang, false,
        );
        out.config_changed |= decor.config_changed;
        out.needs_repaint |= decor.needs_repaint;
    });
}

fn render_group_font_pairing(
    ui: &mut Ui,
    appearance: &mut AppearanceConfig,
    drawer_state: &mut M3eSettingsDrawerState,
    input: &M3eSettingsInput<'_>,
    out: &mut M3eSettingsOutput,
) {
    let p = input.palette;
    let lang = input.lang;
    let motion = appearance.m3e.motion_preset;
    let selected: Vec<bool> = M3eFontPairing::ALL
        .iter()
        .map(|&fp| fp == appearance.m3e.font_pairing)
        .collect();
    let prev_pressed = drawer_state.font_pairing_group.last_pressed.clone();
    let dt = super::motion::frame_animation_dt(ui.ctx());
    out.needs_repaint |= drawer_state
        .font_pairing_group
        .step(&prev_pressed, &selected, motion, dt);
    let mut now_pressed = vec![false; M3eFontPairing::ALL.len()];

    inspector_group(ui, p, |ui| {
        group_title(ui, p, m3e_text(lang, M3eTextKey::FontPairing));
        let gap = 6.0;
        let chip_w = ((ui.available_width() - gap) * 0.5).max(80.0);
        for row in 0..2 {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for col in 0..2 {
                    let idx = row * 2 + col;
                    if let Some(&pairing) = M3eFontPairing::ALL.get(idx) {
                        let active = appearance.m3e.font_pairing == pairing;
                        let t_sel = drawer_state.font_pairing_group.select_springs[idx]
                            .value
                            .clamp(0.0, 1.0);
                        let t_press = drawer_state.font_pairing_group.press_springs[idx]
                            .value
                            .clamp(0.0, 1.0);
                        let (clicked, pressed) = animated_tonal_pill_button(
                            ui,
                            m3e_font_pairing_label(lang, pairing),
                            p,
                            t_sel,
                            t_press,
                            vec2(chip_w, 32.0),
                        );
                        now_pressed[idx] = pressed;
                        if clicked && !active {
                            appearance.m3e.font_pairing = pairing;
                            out.config_changed = true;
                            out.needs_repaint = true;
                        }
                    }
                }
            });
        }
    });
    if now_pressed != drawer_state.font_pairing_group.last_pressed {
        drawer_state.font_pairing_group.last_pressed = now_pressed;
        out.needs_repaint = true;
    }
}

fn render_group_canvas_widgets(
    ui: &mut Ui,
    appearance: &mut AppearanceConfig,
    drawer_state: &mut M3eSettingsDrawerState,
    input: &M3eSettingsInput<'_>,
    out: &mut M3eSettingsOutput,
) {
    let p = input.palette;
    let lang = input.lang;
    let motion = appearance.m3e.motion_preset;

    inspector_group(ui, p, |ui| {
        group_title(ui, p, m3e_text(lang, M3eTextKey::CanvasWidgets));

        if switch_row(
            ui,
            p,
            m3e_text(lang, M3eTextKey::WidgetRecentMorph),
            appearance.m3e.show_recent_widget,
            motion,
            &mut drawer_state.recent_widget_switch,
            &mut out.needs_repaint,
        ) {
            appearance.m3e.show_recent_widget = !appearance.m3e.show_recent_widget;
            bento::ensure_valid_widgets(&mut appearance.m3e);
            out.config_changed = true;
        }

        if switch_row(
            ui,
            p,
            m3e_text(lang, M3eTextKey::WidgetUpNextQueue),
            appearance.m3e.show_queue_widget,
            motion,
            &mut drawer_state.queue_widget_switch,
            &mut out.needs_repaint,
        ) {
            appearance.m3e.show_queue_widget = !appearance.m3e.show_queue_widget;
            bento::ensure_valid_widgets(&mut appearance.m3e);
            out.config_changed = true;
        }

        if switch_row(
            ui,
            p,
            m3e_text(lang, M3eTextKey::WidgetHeatmap),
            appearance.m3e.show_heatmap_widget,
            motion,
            &mut drawer_state.heatmap_widget_switch,
            &mut out.needs_repaint,
        ) {
            appearance.m3e.show_heatmap_widget = !appearance.m3e.show_heatmap_widget;
            bento::ensure_valid_widgets(&mut appearance.m3e);
            out.config_changed = true;
        }

        if switch_row(
            ui,
            p,
            m3e_text(lang, M3eTextKey::WidgetListeningStats),
            appearance.m3e.show_stats_widget,
            motion,
            &mut drawer_state.stats_widget_switch,
            &mut out.needs_repaint,
        ) {
            appearance.m3e.show_stats_widget = !appearance.m3e.show_stats_widget;
            bento::ensure_valid_widgets(&mut appearance.m3e);
            out.config_changed = true;
        }

        if switch_row(
            ui,
            p,
            m3e_text(lang, M3eTextKey::WidgetClock),
            appearance.m3e.show_clock_widget,
            motion,
            &mut drawer_state.clock_widget_switch,
            &mut out.needs_repaint,
        ) {
            appearance.m3e.show_clock_widget = !appearance.m3e.show_clock_widget;
            bento::ensure_valid_widgets(&mut appearance.m3e);
            out.config_changed = true;
        }

        if switch_row(
            ui,
            p,
            m3e_text(lang, M3eTextKey::WidgetNote),
            appearance.m3e.show_note_widget,
            motion,
            &mut drawer_state.note_widget_switch,
            &mut out.needs_repaint,
        ) {
            appearance.m3e.show_note_widget = !appearance.m3e.show_note_widget;
            bento::ensure_valid_widgets(&mut appearance.m3e);
            out.config_changed = true;
        }

        if switch_row(
            ui,
            p,
            m3e_text(lang, M3eTextKey::ToggleEditPinFrame),
            input.edit_mode,
            motion,
            &mut drawer_state.edit_mode_switch,
            &mut out.needs_repaint,
        ) {
            out.toggle_edit_mode = true;
        }

        if tonal_pill_button(
            ui,
            m3e_text(lang, M3eTextKey::ResetLayout),
            true,
            p.surface_container_high,
            p.on_surface,
            vec2(ui.available_width().max(120.0), 32.0),
        ) {
            bento::reset_layout_to_preset(&mut appearance.m3e, "center_stage");
            out.config_changed = true;
        }
    });
}

fn render_group_personalization(
    ui: &mut Ui,
    appearance: &mut AppearanceConfig,
    input: &M3eSettingsInput<'_>,
    out: &mut M3eSettingsOutput,
) {
    let p = input.palette;
    let lang = input.lang;
    inspector_group(ui, p, |ui| {
        group_title(ui, p, m3e_text(lang, M3eTextKey::Personalization));

        ui.label(option_row_label(ui, p, m3e_text(lang, M3eTextKey::GuestDisplayName)));
        Frame::new()
            .fill(p.surface_container_high)
            .corner_radius(group_inner_corner_radius())
            .inner_margin(Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut appearance.m3e.guest_display_name)
                        .id(Id::new("bong_m3e_guest_name_input"))
                        .hint_text(m3e_text(lang, M3eTextKey::GuestNamePlaceholder))
                        .font(font_body(ui.ctx(), 12.5))
                        .text_color(p.on_surface)
                        .frame(false)
                        .desired_width(ui.available_width().max(120.0)),
                );
                if resp.changed() {
                    appearance.m3e.guest_display_name = appearance
                        .m3e
                        .guest_display_name
                        .chars()
                        .filter(|c| !c.is_control())
                        .take(40)
                        .collect();
                    out.config_changed = true;
                }
                if resp.lost_focus() {
                    appearance.m3e.sanitize();
                    out.config_changed = true;
                }
            });

        ui.label(option_row_label(ui, p, m3e_text(lang, M3eTextKey::CustomNote)));
        Frame::new()
            .fill(p.surface_container_high)
            .corner_radius(group_inner_corner_radius())
            .inner_margin(Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let resp = ui.add(
                    egui::TextEdit::multiline(&mut appearance.m3e.custom_note_text)
                        .id(Id::new("bong_m3e_custom_note_input"))
                        .hint_text(m3e_text(lang, M3eTextKey::CustomNotePlaceholder))
                        .font(font_body(ui.ctx(), 12.0))
                        .text_color(p.on_surface)
                        .desired_rows(2)
                        .frame(false)
                        .desired_width(ui.available_width().max(120.0)),
                );
                if resp.changed() {
                    appearance.m3e.custom_note_text = appearance
                        .m3e
                        .custom_note_text
                        .chars()
                        .filter(|c| !c.is_control() || *c == '\n')
                        .take(280)
                        .collect();
                    out.config_changed = true;
                }
                if resp.lost_focus() {
                    appearance.m3e.sanitize();
                    out.config_changed = true;
                }
            });
    });
}

fn render_group_corner_radius(
    ui: &mut Ui,
    appearance: &mut AppearanceConfig,
    input: &M3eSettingsInput<'_>,
    out: &mut M3eSettingsOutput,
) {
    let p = input.palette;
    let lang = input.lang;
    inspector_group(ui, p, |ui| {
        group_title(ui, p, m3e_text(lang, M3eTextKey::CardCornerRadius));
        if let Some(next_r) =
            controls::m3e_corner_radius_chips(ui, appearance.m3e.card_radius_px, p)
        {
            if (appearance.m3e.card_radius_px - next_r).abs() > 0.5 {
                appearance.m3e.card_radius_px = next_r;
                out.config_changed = true;
            }
        }
    });
}

fn render_group_seed_and_wallpaper(
    ui: &mut Ui,
    appearance: &mut AppearanceConfig,
    drawer_state: &mut M3eSettingsDrawerState,
    input: &M3eSettingsInput<'_>,
    out: &mut M3eSettingsOutput,
) {
    let p = input.palette;
    let lang = input.lang;
    let motion = appearance.m3e.motion_preset;

    inspector_group(ui, p, |ui| {
        group_title(ui, p, m3e_text(lang, M3eTextKey::SeedSource));
        let opts = [
            M3eSeedSource::Preset,
            M3eSeedSource::AlbumArt,
            M3eSeedSource::Wallpaper,
            M3eSeedSource::Custom,
        ];
        let selected: Vec<bool> = opts
            .iter()
            .map(|&s| s == appearance.m3e.seed_source)
            .collect();
        let prev_pressed = drawer_state.seed_source_group.last_pressed.clone();
        let dt = super::motion::frame_animation_dt(ui.ctx());
        out.needs_repaint |= drawer_state
            .seed_source_group
            .step(&prev_pressed, &selected, motion, dt);
        let mut now_pressed = vec![false; opts.len()];
        let gap = 6.0;
        let chip_w = ((ui.available_width() - gap) * 0.5).floor().max(80.0);
        for row in 0..2 {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for col in 0..2 {
                    let idx = row * 2 + col;
                    let src = opts[idx];
                    let active = appearance.m3e.seed_source == src;
                    let t_sel = drawer_state.seed_source_group.select_springs[idx]
                        .value
                        .clamp(0.0, 1.0);
                    let t_press = drawer_state.seed_source_group.press_springs[idx]
                        .value
                        .clamp(0.0, 1.0);
                    let (clicked, pressed) = animated_tonal_pill_button(
                        ui,
                        m3e_seed_source_label(lang, src),
                        p,
                        t_sel,
                        t_press,
                        vec2(chip_w, 34.0),
                    );
                    now_pressed[idx] = pressed;
                    if clicked && !active {
                        appearance.m3e.seed_source = src;
                        out.config_changed = true;
                        out.needs_repaint = true;
                    }
                }
            });
        }
        if now_pressed != drawer_state.seed_source_group.last_pressed {
            drawer_state.seed_source_group.last_pressed = now_pressed;
            out.needs_repaint = true;
        }

        if appearance.m3e.seed_source == M3eSeedSource::Custom {
            let parsed_input = parse_hex_rgb(&drawer_state.hex_input);
            let preview_rgb = parsed_input
                .or_else(|| parse_hex_rgb(&appearance.m3e.custom_seed_hex))
                .unwrap_or(input.seed);
            let preview_col = Color32::from_rgb(preview_rgb[0], preview_rgb[1], preview_rgb[2]);
            let (ok_l, ok_c, ok_h) =
                crate::ui::artwork::rgb_to_oklch(preview_rgb[0], preview_rgb[1], preview_rgb[2]);

            // 1) 2D Saturation × Value gradient canvas (opaque egui::Mesh, UNORM-safe).
            let avail_w = ui.available_width().max(120.0);
            let (sv_rect, sv_resp) =
                ui.allocate_exact_size(vec2(avail_w, 112.0), Sense::click_and_drag());
            let sv_resp = sv_resp.on_hover_cursor(CursorIcon::Crosshair);
            paint_sv_gradient_mesh(ui, sv_rect, drawer_state.picker_h);
            ui.painter().rect_stroke(
                sv_rect,
                CornerRadius::ZERO,
                Stroke::new(1.0_f32, p.outline),
                egui::StrokeKind::Inside,
            );
            let sel_pos = pos2(
                sv_rect.left() + drawer_state.picker_s.clamp(0.0, 1.0) * sv_rect.width(),
                sv_rect.top() + (1.0 - drawer_state.picker_v.clamp(0.0, 1.0)) * sv_rect.height(),
            );
            ui.painter()
                .circle_stroke(sel_pos, 7.5, Stroke::new(1.5_f32, Color32::BLACK));
            ui.painter()
                .circle_stroke(sel_pos, 6.0, Stroke::new(2.0_f32, Color32::WHITE));
            if (sv_resp.clicked() || sv_resp.dragged())
                && sv_rect.width() > 0.0
                && sv_rect.height() > 0.0
            {
                if let Some(pos) = sv_resp.interact_pointer_pos() {
                    let s = ((pos.x - sv_rect.left()) / sv_rect.width()).clamp(0.0, 1.0);
                    let v = (1.0 - (pos.y - sv_rect.top()) / sv_rect.height()).clamp(0.0, 1.0);
                    drawer_state.picker_s = s;
                    drawer_state.picker_v = v;
                    let rgb = hsv_to_rgb(drawer_state.picker_h, s, v);
                    let norm = format_hex_rgb(rgb);
                    if appearance.m3e.custom_seed_hex != norm {
                        appearance.m3e.custom_seed_hex = norm.clone();
                        out.config_changed = true;
                    }
                    drawer_state.hex_input = norm.clone();
                    drawer_state.synced_hex = norm;
                }
            }

            // 2) Horizontal Hue spectrum bar (12-segment opaque rainbow Mesh + pill end-caps).
            let (hue_rect, hue_resp) =
                ui.allocate_exact_size(vec2(avail_w, 16.0), Sense::click_and_drag());
            let hue_resp = hue_resp.on_hover_cursor(CursorIcon::PointingHand);
            paint_hue_spectrum_bar(ui, hue_rect);
            let track_r = hue_rect.height() * 0.5;
            let track_x0 = hue_rect.left() + track_r;
            let track_w = (hue_rect.width() - track_r * 2.0).max(1.0);
            let thumb_pos = pos2(
                track_x0 + (drawer_state.picker_h.clamp(0.0, 360.0) / 360.0) * track_w,
                hue_rect.center().y,
            );
            let [hr, hg, hb] = hsv_to_rgb(drawer_state.picker_h, 1.0, 1.0);
            ui.painter()
                .circle_filled(thumb_pos, 7.5, Color32::from_rgb(hr, hg, hb));
            ui.painter()
                .circle_stroke(thumb_pos, 8.5, Stroke::new(1.5_f32, Color32::BLACK));
            ui.painter()
                .circle_stroke(thumb_pos, 7.0, Stroke::new(2.0_f32, Color32::WHITE));
            if (hue_resp.clicked() || hue_resp.dragged()) && track_w > 0.0 {
                if let Some(pos) = hue_resp.interact_pointer_pos() {
                    let h = (((pos.x - track_x0) / track_w).clamp(0.0, 1.0)) * 360.0;
                    drawer_state.picker_h = h;
                    let rgb = hsv_to_rgb(h, drawer_state.picker_s, drawer_state.picker_v);
                    let norm = format_hex_rgb(rgb);
                    if appearance.m3e.custom_seed_hex != norm {
                        appearance.m3e.custom_seed_hex = norm.clone();
                        out.config_changed = true;
                    }
                    drawer_state.hex_input = norm.clone();
                    drawer_state.synced_hex = norm;
                }
            }

            // 3) Live preview swatch + hex input + compact OKLCH/HCT readout.
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let (sw_rect, _) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::hover());
                ui.painter()
                    .circle_filled(sw_rect.center(), 12.0, preview_col);
                Frame::new()
                    .fill(p.surface_container_high)
                    .corner_radius(group_inner_corner_radius())
                    .inner_margin(Margin::same(6))
                    .show(ui, |ui| {
                        let edit = egui::TextEdit::singleline(&mut drawer_state.hex_input)
                            .id(Id::new("bong_m3e_custom_hex_input"))
                            .font(font_mono_bold(ui.ctx(), 12.0))
                            .frame(false)
                            .text_color(if parsed_input.is_some() {
                                p.on_surface
                            } else {
                                p.error
                            })
                            .desired_width(64.0);
                        let resp = ui.add(edit);
                        if resp.changed() {
                            if let Some(rgb) = parse_hex_rgb(&drawer_state.hex_input) {
                                let norm = format_hex_rgb(rgb);
                                if appearance.m3e.custom_seed_hex != norm {
                                    appearance.m3e.custom_seed_hex = norm.clone();
                                    out.config_changed = true;
                                }
                                drawer_state.synced_hex = norm;
                                drawer_state.sync_hsv_from_rgb(rgb);
                            }
                        } else if resp.lost_focus()
                            && parse_hex_rgb(&drawer_state.hex_input).is_none()
                        {
                            drawer_state.hex_input = appearance.m3e.custom_seed_hex.clone();
                            drawer_state.synced_hex = appearance.m3e.custom_seed_hex.clone();
                        }
                    });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("H {ok_h:.0}° · C {ok_c:.2} · L {ok_l:.2}"))
                            .font(font_mono_bold(ui.ctx(), 10.5))
                            .color(p.on_surface_variant),
                    );
                });
            });

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                for hex in CURATED_HEX_SWATCHES {
                    if let Some(rgb) = parse_hex_rgb(hex) {
                        let col = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                        let active = appearance.m3e.custom_seed_hex.eq_ignore_ascii_case(hex);
                        let (rect, resp) =
                            ui.allocate_exact_size(vec2(22.0, 22.0), Sense::click());
                        let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                        ui.painter().circle_filled(rect.center(), 9.0, col);
                        if active {
                            ui.painter().circle_stroke(
                                rect.center(),
                                10.5,
                                Stroke::new(1.8_f32, p.on_surface),
                            );
                        }
                        if resp.clicked() {
                            appearance.m3e.custom_seed_hex = hex.to_string();
                            drawer_state.set_hex(hex);
                            out.config_changed = true;
                        }
                    }
                }
            });
        }

        ui.add_space(4.0);
        if switch_row(
            ui,
            p,
            m3e_text(lang, M3eTextKey::Wallpaper),
            appearance.m3e.wallpaper_enabled,
            motion,
            &mut drawer_state.wallpaper_switch,
            &mut out.needs_repaint,
        ) {
            appearance.m3e.wallpaper_enabled = !appearance.m3e.wallpaper_enabled;
            out.config_changed = true;
        }

        let file_label = appearance
            .m3e
            .wallpaper_path
            .as_deref()
            .map(|raw| {
                Path::new(raw)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(raw)
            })
            .unwrap_or_else(|| m3e_text(lang, M3eTextKey::WallpaperNone));
        ui.label(
            RichText::new(file_label)
                .font(font_body(ui.ctx(), 11.5))
                .color(p.on_surface_variant),
        );

        let gap = 8.0;
        let btn_w = ((ui.available_width() - gap) * 0.5).max(80.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            if tonal_pill_button(
                ui,
                m3e_text(lang, M3eTextKey::ChooseWallpaper),
                !input.wallpaper_loading,
                p.primary_container,
                p.on_primary_container,
                vec2(btn_w, 32.0),
            ) {
                out.pick_wallpaper = true;
            }
            if tonal_pill_button(
                ui,
                m3e_text(lang, M3eTextKey::ClearWallpaper),
                appearance.m3e.wallpaper_path.is_some(),
                p.surface_container_high,
                p.on_surface,
                vec2(btn_w, 32.0),
            ) {
                out.clear_wallpaper = true;
            }
        });

        if let Some(err) = input.wallpaper_error {
            Frame::new()
                .fill(p.error_container)
                .corner_radius(group_inner_corner_radius())
                .inner_margin(Margin::same(8))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(err)
                            .font(font_body(ui.ctx(), 11.5))
                            .color(p.on_error_container),
                    );
                });
        }

        if appearance.m3e.wallpaper_enabled {
            if !appearance.m3e.wallpaper_scrim.is_finite() {
                appearance.m3e.wallpaper_scrim = M3E_SCRIM_DEFAULT;
            }
            let scrim = appearance
                .m3e
                .wallpaper_scrim
                .clamp(M3E_SCRIM_MIN, M3E_SCRIM_MAX);
            ui.horizontal(|ui| {
                ui.label(option_row_label(ui, p, m3e_text(lang, M3eTextKey::BackgroundScrim)));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{:.0}%", scrim * 100.0))
                            .font(font_mono_bold(ui.ctx(), 11.5))
                            .color(p.on_surface),
                    );
                });
            });
            if let Some(next_scrim) =
                render_tonal_slider(ui, p, scrim, M3E_SCRIM_MIN, M3E_SCRIM_MAX)
            {
                appearance.m3e.wallpaper_scrim = next_scrim;
                out.config_changed = true;
            }
        }
    });
}

fn render_group_color_scheme(
    ui: &mut Ui,
    appearance: &mut AppearanceConfig,
    drawer_state: &mut M3eSettingsDrawerState,
    input: &M3eSettingsInput<'_>,
    out: &mut M3eSettingsOutput,
) {
    let swatches = *drawer_state.swatches_for(input.seed, appearance.m3e.contrast, input.is_dark);
    inspector_group(ui, input.palette, |ui| {
        group_title(ui, input.palette, m3e_text(input.lang, M3eTextKey::ColorScheme));
        let gap = 6.0;
        let avail_w = ui.available_width();
        let narrow = avail_w < 440.0;
        let cols = if narrow { 2 } else { 3 };
        let card_w = ((avail_w - gap * (cols - 1) as f32) / cols as f32).max(1.0);
        let card_h = if narrow {
            (card_w / 1.9).clamp(76.0, 84.0)
        } else {
            88.0
        };
        let rounding = CornerRadius::same(20);
        for (row, schemes) in M3eColorScheme::ALL.chunks(cols).enumerate() {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (col, &scheme) in schemes.iter().enumerate() {
                    let idx = row * cols + col;
                    let active = appearance.m3e.color_scheme == scheme;
                    let name = m3e_scheme_label(input.lang, scheme);
                    let (rect, response) = ui.allocate_exact_size(vec2(card_w, card_h), Sense::click());
                    let response = response.on_hover_cursor(CursorIcon::PointingHand);
                    if ui.is_rect_visible(rect) {
                        let tones = swatches[idx];
                        let (label_pos, galley, art_rect) =
                            swatch_label_uniform(ui.painter(), rect, name, false);
                        ui.painter().rect_filled(rect, rounding, tones[0]);
                        drawer_state.scheme_meshes[idx].paint(ui.painter(), art_rect, tones, |size| {
                            studio_swatches::scheme_mesh(size, idx, tones)
                        });
                        let state_alpha = m3e_state_layer_alpha(&response);
                        if state_alpha > 0.0 {
                            ui.painter().rect_filled(rect, rounding, unorm_tint(Color32::WHITE, state_alpha));
                        }
                        let ink = studio_swatches::scheme_label_ink(tones[0]);
                        ui.painter().galley_with_override_text_color(label_pos, galley, ink);
                        if active {
                            ui.painter().rect_stroke(rect, rounding, Stroke::new(2.5_f32, ink), StrokeKind::Inside);
                        }
                    }
                    if response.clicked() && !active {
                        appearance.m3e.color_scheme = scheme;
                        out.config_changed = true;
                    }
                }
            });
        }
    });
}

fn render_group_clock_styles(
    ui: &mut Ui,
    appearance: &mut AppearanceConfig,
    input: &M3eSettingsInput<'_>,
    out: &mut M3eSettingsOutput,
) {
    inspector_group(ui, input.palette, |ui| {
        group_title(ui, input.palette, tr(input.lang, "Kiểu đồng hồ", "Clock Style"));
        let time = clock::ClockTime::now();
        let palette = input.palette;
        let gap = 8.0;
        let cols = if ui.available_width() >= 480.0 { 4 } else { 2 };
        let width = ((ui.available_width() - gap * (cols - 1) as f32) / cols as f32).max(1.0);
        let mut next_repaint = None::<std::time::Duration>;
        for row in clock::STYLES.chunks(cols) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for &style in row {
                    let selected = appearance.m3e.clock_style == style;
                    let name = clock::label(style);
                    let (rect, response) = ui.allocate_exact_size(vec2(width, 112.0), Sense::click());
                    let response = response.on_hover_cursor(CursorIcon::PointingHand);
                    if ui.is_rect_visible(rect) {
                        let rounding = CornerRadius::same(20);
                        ui.painter().rect_filled(rect, rounding, palette.surface_container_low);
                        let preview = Rect::from_min_max(
                            rect.min + vec2(6.0, 6.0),
                            rect.max - vec2(6.0, 25.0),
                        );
                        clock::paint_preview(
                            ui.painter(),
                            preview,
                            CornerRadius::same(14),
                            style,
                            time,
                            palette,
                            input.lang,
                        );
                        ui.painter()
                            .with_clip_rect(rect.shrink2(vec2(3.0, 0.0)))
                            .text(
                                pos2(rect.center().x, rect.bottom() - 5.0),
                                egui::Align2::CENTER_BOTTOM,
                                name,
                                font_medium(ui.ctx(), OPTION_LABEL_SIZE),
                                palette.on_surface_variant,
                            );
                        if selected {
                            ui.painter().rect_stroke(rect, rounding, Stroke::new(2.0_f32, palette.primary), StrokeKind::Inside);
                        }
                        let delay = time.next_repaint(style);
                        next_repaint = Some(next_repaint.map_or(delay, |previous| previous.min(delay)));
                    }
                    if response.clicked() && !selected {
                        appearance.m3e.clock_style = style;
                        out.config_changed = true;
                    }
                }
            });
        }
        if let Some(delay) = next_repaint.filter(|_| ui.input(|i| i.viewport().minimized != Some(true))) {
            ui.ctx().request_repaint_after(delay);
        }

        group_title(ui, palette, tr(input.lang, "Phông chữ đồng hồ", "Clock Font Preference"));
        let options = [
            (ClockFontPreference::Rounded, tr(input.lang, "Bo tròn", "Rounded")),
            (ClockFontPreference::Condensed, tr(input.lang, "Thu gọn", "Condensed")),
            (ClockFontPreference::Editorial, tr(input.lang, "Tạp chí", "Editorial")),
            (ClockFontPreference::Geometric, tr(input.lang, "Hình học", "Geometric")),
        ];
        let width = (ui.available_width() - gap) * 0.5;
        for row in options.chunks(2) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for &(preference, label) in row {
                    let selected = appearance.m3e.clock_font_preference == preference;
                    let (fill, ink) = if selected {
                        (palette.primary, palette.on_primary)
                    } else {
                        (palette.surface_container_high, palette.on_surface)
                    };
                    if tonal_pill_button(ui, label, true, fill, ink, vec2(width, 32.0)) && !selected {
                        appearance.m3e.clock_font_preference = preference;
                        out.config_changed = true;
                        out.needs_repaint = true;
                    }
                }
            });
        }
    });
}

fn render_group_contrast(
    ui: &mut Ui,
    appearance: &mut AppearanceConfig,
    drawer_state: &mut M3eSettingsDrawerState,
    input: &M3eSettingsInput<'_>,
    out: &mut M3eSettingsOutput,
) {
    let p = input.palette;
    let lang = input.lang;
    let motion = appearance.m3e.motion_preset;

    inspector_group(ui, p, |ui| {
        group_title(ui, p, m3e_text(lang, M3eTextKey::Contrast));
        let c_opts = [
            (
                M3eContrast::Standard,
                m3e_contrast_label(lang, M3eContrast::Standard),
            ),
            (
                M3eContrast::Medium,
                m3e_contrast_label(lang, M3eContrast::Medium),
            ),
            (M3eContrast::High, m3e_contrast_label(lang, M3eContrast::High)),
        ];
        let (c_pick, c_rep) = m3e_connected_button_group(
            ui,
            "m3e_settings_contrast",
            &c_opts,
            appearance.m3e.contrast,
            34.0,
            p,
            motion,
            &mut drawer_state.contrast_group,
        );
        out.needs_repaint |= c_rep;
        if let Some(chosen) = c_pick {
            if appearance.m3e.contrast != chosen {
                appearance.m3e.contrast = chosen;
                out.config_changed = true;
            }
        }

    });
}

fn render_group_motion_preset(
    ui: &mut Ui,
    appearance: &mut AppearanceConfig,
    drawer_state: &mut M3eSettingsDrawerState,
    input: &M3eSettingsInput<'_>,
    out: &mut M3eSettingsOutput,
) {
    let p = input.palette;
    let lang = input.lang;
    let motion = appearance.m3e.motion_preset;
    inspector_group(ui, p, |ui| {
        group_title(ui, p, m3e_text(lang, M3eTextKey::MotionPreset));
        let m_opts = [
            (
                M3eMotionPreset::Expressive,
                m3e_motion_preset_label(lang, M3eMotionPreset::Expressive),
            ),
            (
                M3eMotionPreset::Standard,
                m3e_motion_preset_label(lang, M3eMotionPreset::Standard),
            ),
            (
                M3eMotionPreset::Fluid,
                m3e_motion_preset_label(lang, M3eMotionPreset::Fluid),
            ),
        ];
        let (m_pick, m_rep) = m3e_connected_button_group(
            ui,
            "m3e_quick_settings_motion",
            &m_opts,
            appearance.m3e.motion_preset,
            34.0,
            p,
            motion,
            &mut drawer_state.motion_group,
        );
        out.needs_repaint |= m_rep;
        if let Some(chosen) = m_pick {
            if appearance.m3e.motion_preset != chosen {
                appearance.m3e.motion_preset = chosen;
                out.config_changed = true;
            }
        }
    });
}

fn render_group_bento_color_strategy(
    ui: &mut Ui,
    appearance: &mut AppearanceConfig,
    drawer_state: &mut M3eSettingsDrawerState,
    input: &M3eSettingsInput<'_>,
    out: &mut M3eSettingsOutput,
) {
    let p = input.palette;
    let lang = input.lang;
    let motion = appearance.m3e.motion_preset;
    inspector_group_with_side_pad(ui, p, 8, |ui| {
        group_title(
            ui,
            p,
            tr(lang, "Chiến lược màu Bento", "Bento Color Strategy"),
        );
        let opts = [
            (M3eBentoColorStrategy::Balanced, tr(lang, "Cân bằng", "Balanced")),
            (
                M3eBentoColorStrategy::Expressive,
                tr(lang, "Biểu cảm", "Expressive"),
            ),
            (M3eBentoColorStrategy::CalmTonal, tr(lang, "Dịu nhẹ", "Calm Tonal")),
        ];
        let segment_w = (ui.available_width() - controls::CONNECTED_BUTTON_GROUP_GAP * 2.0) / 3.0;
        let text_w = segment_w - 2.0 * 8.0_f32.min(segment_w * 0.14);
        let font = font_medium(ui.ctx(), 12.5);
        let labels_fit = opts.iter().all(|(_, label)| {
            let mut job = egui::text::LayoutJob::simple((*label).to_owned(), font.clone(), p.on_surface, text_w);
            job.wrap.max_rows = 1;
            job.wrap.break_anywhere = true;
            !ui.painter().layout_job(job).elided
        });
        let render_group = if labels_fit {
            m3e_connected_button_group
        } else {
            controls::m3e_standard_button_group
        };
        let (pick, rep) = render_group(
            ui,
            "m3e_settings_bento_strategy",
            &opts,
            appearance.m3e.bento_color_strategy,
            34.0,
            p,
            motion,
            &mut drawer_state.bento_color_strategy_group,
        );
        out.needs_repaint |= rep;
        if let Some(chosen) = pick {
            if appearance.m3e.bento_color_strategy != chosen {
                appearance.m3e.bento_color_strategy = chosen;
                out.config_changed = true;
            }
        }
    });
}

fn render_group_block_decor(
    ui: &mut Ui,
    appearance: &mut AppearanceConfig,
    drawer_state: &mut M3eSettingsDrawerState,
    input: &M3eSettingsInput<'_>,
    out: &mut M3eSettingsOutput,
) {
    let p = input.palette;
    let lang = input.lang;
    let motion = appearance.m3e.motion_preset;
    inspector_group(ui, p, |ui| {
        group_title(
            ui,
            p,
            tr(lang, "Hình khối trang trí thẻ", "Block Decor Shapes"),
        );
        let opts = [
            (M3eBlockDecorLevel::Off, tr(lang, "Tắt", "Off")),
            (M3eBlockDecorLevel::Subtle, tr(lang, "Nhẹ", "Subtle")),
            (M3eBlockDecorLevel::Expressive, tr(lang, "Nổi bật", "Expressive")),
        ];
        let (pick, rep) = m3e_connected_button_group(
            ui,
            "m3e_settings_block_decor",
            &opts,
            appearance.m3e.block_decor_level,
            34.0,
            p,
            motion,
            &mut drawer_state.block_decor_group,
        );
        out.needs_repaint |= rep;
        if let Some(chosen) = pick {
            if appearance.m3e.block_decor_level != chosen {
                appearance.m3e.block_decor_level = chosen;
                out.config_changed = true;
            }
        }
    });
}

fn render_group_player_and_typography(
    ui: &mut Ui,
    appearance: &mut AppearanceConfig,
    drawer_state: &mut M3eSettingsDrawerState,
    input: &M3eSettingsInput<'_>,
    out: &mut M3eSettingsOutput,
) {
    let p = input.palette;
    let lang = input.lang;
    let motion = appearance.m3e.motion_preset;
    let selected: Vec<bool> = M3ePlayerBarStyle::ALL
        .iter()
        .map(|&s| s == appearance.m3e.player_bar_style)
        .collect();
    let prev_pressed = drawer_state.player_bar_style_group.last_pressed.clone();
    let dt = super::motion::frame_animation_dt(ui.ctx());
    out.needs_repaint |= drawer_state
        .player_bar_style_group
        .step(&prev_pressed, &selected, motion, dt);
    let mut now_pressed = vec![false; M3ePlayerBarStyle::ALL.len()];

    inspector_group(ui, p, |ui| {
        group_title(ui, p, tr(lang, "Thanh phát nhạc & Kiểu chữ", "Player Bar & Typography"));
        let gap = 6.0_f32;
        let btn_w = ((ui.available_width() - gap) * 0.5).floor().max(80.0);
        let btn_h = 34.0_f32;
        for row in 0..2 {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for col in 0..2 {
                    let idx = row * 2 + col;
                    let style = M3ePlayerBarStyle::ALL[idx];
                    let active = appearance.m3e.player_bar_style == style;
                    let t_sel = drawer_state.player_bar_style_group.select_springs[idx]
                        .value
                        .clamp(0.0, 1.0);
                    let t_press = drawer_state.player_bar_style_group.press_springs[idx]
                        .value
                        .clamp(0.0, 1.0);
                    let (clicked, pressed) = animated_tonal_pill_button(
                        ui,
                        m3e_player_bar_style_label(lang, style),
                        p,
                        t_sel,
                        t_press,
                        vec2(btn_w, btn_h),
                    );
                    now_pressed[idx] = pressed;
                    if clicked && !active {
                        appearance.m3e.player_bar_style = style;
                        out.config_changed = true;
                        out.needs_repaint = true;
                    }
                }
            });
        }
    });
    if now_pressed != drawer_state.player_bar_style_group.last_pressed {
        drawer_state.player_bar_style_group.last_pressed = now_pressed;
        out.needs_repaint = true;
    }
    render_group_font_pairing(ui, appearance, drawer_state, input, out);
}

fn render_settings_shortcuts_tab(
    ui: &mut Ui,
    arrive_since: Option<f64>,
    appearance: &mut AppearanceConfig,
    drawer_state: &mut M3eSettingsDrawerState,
    input: &M3eSettingsInput<'_>,
    out: &mut M3eSettingsOutput,
) {
    use crate::ui::hotkeys::{self, HotkeyCategory};

    let p = input.palette;
    let lang = input.lang;

    crate::ui::arrive::item(ui, arrive_since, 1, crate::ui::arrive::RISE, |ui| {
        inspector_group(ui, p, |ui| {
            let title = tr(lang, "Phím tắt bàn phím", "Keyboard Shortcuts");
            let reset_label = tr(lang, "Đặt lại mặc định", "Reset to Defaults");
            let title_w = ui
                .painter()
                .layout_no_wrap(title.to_owned(), font_semibold(ui.ctx(), 16.0), p.on_surface)
                .size()
                .x;
            let reset_w = (ui
                .painter()
                .layout_no_wrap(
                    reset_label.to_owned(),
                    font_medium(ui.ctx(), OPTION_LABEL_SIZE),
                    p.on_secondary_container,
                )
                .size()
                .x
                + 24.0)
                .max(96.0);
            let mut reset_clicked = false;
            if title_w + 12.0 + reset_w <= ui.available_width() {
                ui.horizontal(|ui| {
                    group_title(ui, p, title);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        reset_clicked = tonal_pill_button(
                            ui,
                            reset_label,
                            true,
                            p.secondary_container,
                            p.on_secondary_container,
                            vec2(reset_w, 32.0),
                        );
                    });
                });
            } else {
                group_title(ui, p, title);
                reset_clicked = tonal_pill_button(
                    ui,
                    reset_label,
                    true,
                    p.secondary_container,
                    p.on_secondary_container,
                    vec2(reset_w.min(ui.available_width().max(96.0)), 32.0),
                );
            }
            if reset_clicked {
                appearance.m3e.hotkeys = bong::config::HotkeyConfig::default();
                drawer_state.recording_hotkey = None;
                drawer_state.hotkey_conflict_notice = None;
                out.config_changed = true;
                out.needs_repaint = true;
            }
            ui.label(
                RichText::new(tr(
                    lang,
                    "Nhấn vào ô phím để ghi phím mới. Nhấn Esc để hủy. Phím trùng sẽ tự động hoán đổi.",
                    "Click a keycap to record a new shortcut. Press Esc to cancel. Conflicts swap automatically.",
                ))
                .font(font_body(ui.ctx(), 12.5))
                .color(p.on_surface_variant),
            );
            if let Some((target, swapped, ref binding)) = drawer_state.hotkey_conflict_notice {
                let key_str = hotkeys::format_binding(binding);
                let msg = format!(
                    "{}: {} -> {} ({} ↔ {})",
                    tr(lang, "Đã hoán đổi phím trùng", "Swapped conflicting key"),
                    key_str,
                    hotkeys::action_label(lang, target),
                    hotkeys::action_label(lang, target),
                    hotkeys::action_label(lang, swapped),
                );
                Frame::new()
                    .fill(p.tertiary_container)
                    .corner_radius(group_inner_corner_radius())
                    .inner_margin(Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(msg)
                                .font(font_medium(ui.ctx(), 12.0))
                                .color(p.on_tertiary_container),
                        );
                    });
            }
        });
    });

    for (cat_idx, &cat) in HotkeyCategory::ALL.iter().enumerate() {
        crate::ui::arrive::item(ui, arrive_since, cat_idx + 2, crate::ui::arrive::RISE, |ui| {
            inspector_group(ui, p, |ui| {
                group_title(ui, p, cat.label(lang));
                for &action in hotkeys::actions_in_category(cat) {
                    let is_rec = drawer_state.recording_hotkey == Some(action);
                    let key_label = if is_rec {
                        tr(lang, "Nhấn phím...", "Press keys...").to_string()
                    } else {
                        hotkeys::format_action_hotkey(&appearance.m3e.hotkeys, action)
                    };
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(hotkeys::action_label(lang, action))
                                .font(font_medium(ui.ctx(), 13.0))
                                .color(p.on_surface),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let (bg, fg) = if is_rec {
                                (p.primary, p.on_primary)
                            } else {
                                (p.surface_container_high, p.on_surface)
                            };
                            if tonal_pill_button(ui, &key_label, true, bg, fg, vec2(132.0, 30.0)) {
                                drawer_state.recording_hotkey =
                                    if is_rec { None } else { Some(action) };
                                out.needs_repaint = true;
                            }
                        });
                    });
                }
            });
        });
    }
}

const EQ_BAND_LABELS: [&str; 10] = [
    "31", "62", "125", "250", "500", "1k", "2k", "4k", "8k", "16k",
];

fn format_crossfade_ms(ms: u32) -> String {
    if ms < 1_000 {
        format!("{ms} ms")
    } else {
        format!("{:.1}s", (ms as f32) / 1_000.0)
    }
}

#[allow(clippy::too_many_arguments)]
fn render_settings_audio_tab(
    ui: &mut Ui,
    avail_w: f32,
    col_gap: f32,
    appearance: &mut AppearanceConfig,
    drawer_state: &mut M3eSettingsDrawerState,
    input: &M3eSettingsInput<'_>,
    mut extras: Option<&mut M3eFullSettingsExtras<'_>>,
    out: &mut M3eSettingsOutput,
) {
    if avail_w >= 740.0 {
        let col_w = ((avail_w - col_gap) * 0.5).floor();
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = col_gap;
            ui.allocate_ui_with_layout(
                vec2(col_w, 0.0),
                Layout::top_down(Align::LEFT),
                |ui| {
                    ui.set_width(col_w);
                    render_audio_playback_group(
                        ui,
                        appearance,
                        drawer_state,
                        input,
                        extras.as_deref_mut(),
                        out,
                    );
                },
            );
            ui.allocate_ui_with_layout(
                vec2(col_w, 0.0),
                Layout::top_down(Align::LEFT),
                |ui| {
                    ui.set_width(col_w);
                    render_audio_dsp_group(
                        ui,
                        appearance,
                        drawer_state,
                        input,
                        extras.as_deref_mut(),
                        out,
                    );
                },
            );
        });
    } else {
        ui.spacing_mut().item_spacing.y = 12.0;
        render_audio_playback_group(
            ui,
            appearance,
            drawer_state,
            input,
            extras.as_deref_mut(),
            out,
        );
        render_audio_dsp_group(
            ui,
            appearance,
            drawer_state,
            input,
            extras,
            out,
        );
    }
}

fn render_audio_playback_group(
    ui: &mut Ui,
    appearance: &mut AppearanceConfig,
    drawer_state: &mut M3eSettingsDrawerState,
    input: &M3eSettingsInput<'_>,
    mut extras: Option<&mut M3eFullSettingsExtras<'_>>,
    out: &mut M3eSettingsOutput,
) {
    let p = input.palette;
    let lang = input.lang;
    let motion = appearance.m3e.motion_preset;
    let volume = extras.as_deref().map_or(1.0, |e| e.volume);
    let auto_radio = extras.as_deref().is_some_and(|e| e.auto_radio_enabled);

    inspector_group(ui, p, |ui| {
        group_title(ui, p, tr(lang, "Phát lại & Chuyển bài", "Playback & Crossfade"));

        let style_opts = [
            (CrossfadeStyle::AutoDj, "AutoDJ"),
            (CrossfadeStyle::Smooth, "Smooth"),
            (CrossfadeStyle::Linear, "Linear"),
        ];
        let (picked_style, seg_rep) = m3e_connected_button_group(
            ui,
            "m3e_settings_crossfade_style",
            &style_opts,
            input.crossfade_style,
            34.0,
            p,
            motion,
            &mut drawer_state.crossfade_style_group,
        );
        out.needs_repaint |= seg_rep;
        if let Some(chosen) = picked_style {
            if chosen != input.crossfade_style {
                out.set_crossfade_style = Some(chosen);
                if let Some(e) = extras.as_deref_mut() {
                    e.actions.set_crossfade_style = Some(chosen);
                }
            }
        }
        let curve_hint = match input.crossfade_style {
            CrossfadeStyle::AutoDj => "Auto DJ · LR4 230 Hz",
            CrossfadeStyle::Smooth => tr(lang, "S-Curve êm dịu", "Soft S-Curve fade"),
            CrossfadeStyle::Linear => tr(lang, "Tuyến tính đều", "Linear crossfade"),
        };
        ui.label(
            RichText::new(curve_hint)
                .font(font_body(ui.ctx(), 11.5))
                .color(p.on_surface_variant),
        );

        let display_ms = input.crossfade_ms.min(MAX_CROSSFADE_MS);
        ui.horizontal(|ui| {
            ui.label(option_row_label(
                ui,
                p,
                tr(lang, "Thời lượng chuyển bài", "Crossfade Duration"),
            ));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new(format_crossfade_ms(display_ms))
                        .font(font_mono_bold(ui.ctx(), 11.5))
                        .color(p.primary),
                );
            });
        });
        if let Some(raw_ms) =
            render_tonal_slider(ui, p, display_ms as f32, 0.0, MAX_CROSSFADE_MS as f32)
        {
            let snapped = ((raw_ms / 500.0).round() as u32)
                .saturating_mul(500)
                .min(MAX_CROSSFADE_MS);
            if snapped != display_ms {
                out.set_crossfade_ms = Some(snapped);
                if let Some(e) = extras.as_deref_mut() {
                    e.actions.set_crossfade_ms = Some(snapped);
                }
            }
        }

        let vol_pct = (volume * 100.0).round().clamp(0.0, 100.0);
        ui.horizontal(|ui| {
            ui.label(option_row_label(ui, p, tr(lang, "Âm lượng tổng", "Master Volume")));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new(format!("{vol_pct:.0}%"))
                        .font(font_mono_bold(ui.ctx(), 11.5))
                        .color(p.on_surface),
                );
            });
        });
        if let Some(next_pct) = render_tonal_slider(ui, p, vol_pct, 0.0, 100.0) {
            let next_vol = (next_pct / 100.0).clamp(0.0, 1.0);
            out.set_volume = Some(next_vol);
            if let Some(e) = extras.as_deref_mut() {
                e.actions.set_volume = Some(next_vol);
            }
        }

        if switch_row(
            ui,
            p,
            tr(lang, "Tự phát bài tương tự", "Autoplay similar songs"),
            auto_radio,
            motion,
            &mut drawer_state.auto_radio_switch,
            &mut out.needs_repaint,
        ) {
            let next = !auto_radio;
            out.set_auto_radio_enabled = Some(next);
            if let Some(e) = extras.as_deref_mut() {
                e.actions.set_auto_radio_enabled = Some(next);
            }
        }

        if switch_row(
            ui,
            p,
            tr(lang, "Tạm dừng tức thì", "Instant Pause"),
            input.instant_pause,
            motion,
            &mut drawer_state.instant_pause_switch,
            &mut out.needs_repaint,
        ) {
            let next = !input.instant_pause;
            out.set_instant_pause = Some(next);
            if let Some(e) = extras {
                e.actions.set_instant_pause = Some(next);
            }
        }

        ui.label(option_row_label(
            ui,
            p,
            tr(lang, "Bước âm lượng (cuộn chuột)", "Volume step (wheel)"),
        ));
        let step_opts: Vec<(u32, String)> = volume_wheel::STEPS
            .iter()
            .map(|&s| (s, format!("{s}%")))
            .collect();
        let step_refs: Vec<(u32, &str)> = step_opts
            .iter()
            .map(|(s, lbl)| (*s, lbl.as_str()))
            .collect();
        let (picked_step, step_rep) = m3e_connected_button_group(
            ui,
            "m3e_settings_volume_step",
            &step_refs,
            appearance.volume_step,
            34.0,
            p,
            motion,
            &mut drawer_state.volume_step_group,
        );
        out.needs_repaint |= step_rep;
        if let Some(chosen) = picked_step {
            if appearance.volume_step != chosen {
                appearance.volume_step = chosen;
                out.config_changed = true;
            }
        }
    });
}

fn render_audio_dsp_group(
    ui: &mut Ui,
    appearance: &mut AppearanceConfig,
    drawer_state: &mut M3eSettingsDrawerState,
    input: &M3eSettingsInput<'_>,
    mut extras: Option<&mut M3eFullSettingsExtras<'_>>,
    out: &mut M3eSettingsOutput,
) {
    let p = input.palette;
    let lang = input.lang;
    let motion = appearance.m3e.motion_preset;
    inspector_group(ui, p, |ui| {
        group_title(
            ui,
            p,
            tr(lang, "Xử lý âm thanh (DSP)", "Audio Processing (DSP)"),
        );

        if switch_row(
            ui,
            p,
            "Dynamic Loudness (ISO 226)",
            appearance.audio_dsp.dynamic_loudness,
            motion,
            &mut drawer_state.dynamic_loudness_switch,
            &mut out.needs_repaint,
        ) {
            appearance.audio_dsp.dynamic_loudness = !appearance.audio_dsp.dynamic_loudness;
            out.save_dsp_config = true;
            if let Some(e) = extras.as_deref_mut() {
                e.actions.save_dsp_config = true;
            }
        }
        ui.label(
            RichText::new(tr(
                lang,
                "Tự động bù âm trầm và âm cao theo chuẩn ISO 226 ở âm lượng nhỏ.",
                "Automatically compensate bass and treble per ISO 226 at low volume.",
            ))
            .font(font_body(ui.ctx(), 11.5))
            .color(p.on_surface_variant),
        );

        if switch_row(
            ui,
            p,
            tr(lang, "Chế độ ban đêm (Late Night)", "Late Night Mode"),
            appearance.audio_dsp.late_night,
            motion,
            &mut drawer_state.late_night_switch,
            &mut out.needs_repaint,
        ) {
            appearance.audio_dsp.late_night = !appearance.audio_dsp.late_night;
            out.save_dsp_config = true;
            if let Some(e) = extras.as_deref_mut() {
                e.actions.save_dsp_config = true;
            }
        }
        ui.label(
            RichText::new(tr(
                lang,
                "Nén dải động nhẹ, làm dịu đỉnh lớn để nghe thoải mái về đêm.",
                "Gentle dynamic compression to tame loud peaks for late-night listening.",
            ))
            .font(font_body(ui.ctx(), 11.5))
            .color(p.on_surface_variant),
        );

        if switch_row(
            ui,
            p,
            tr(lang, "Giới hạn đỉnh (Peak Limiter)", "Peak Limiter"),
            appearance.audio_dsp.peak_limiter,
            motion,
            &mut drawer_state.peak_limiter_switch,
            &mut out.needs_repaint,
        ) {
            appearance.audio_dsp.peak_limiter = !appearance.audio_dsp.peak_limiter;
            out.save_dsp_config = true;
            if let Some(e) = extras {
                e.actions.save_dsp_config = true;
            }
        }
        ui.label(
            RichText::new(tr(
                lang,
                "Giới hạn đỉnh -1 dBFS nhìn trước 2 ms chống méo tiếng.",
                "2 ms lookahead -1 dBFS peak limiter to prevent clipping.",
            ))
            .font(font_body(ui.ctx(), 11.5))
            .color(p.on_surface_variant),
        );
    });
}

fn render_settings_equalizer_tab(
    ui: &mut Ui,
    appearance: &mut AppearanceConfig,
    drawer_state: &mut M3eSettingsDrawerState,
    input: &M3eSettingsInput<'_>,
    mut extras: Option<&mut M3eFullSettingsExtras<'_>>,
    out: &mut M3eSettingsOutput,
) {
    let p = input.palette;
    let lang = input.lang;
    let motion = appearance.m3e.motion_preset;
    let mut mark_dsp_dirty = || {
        out.save_dsp_config = true;
        if let Some(e) = extras.as_deref_mut() {
            e.actions.save_dsp_config = true;
        }
    };

    inspector_group(ui, p, |ui| {
        group_title(
            ui,
            p,
            tr(lang, "Equalizer 10 băng tần", "10-Band Equalizer"),
        );

        if switch_row(
            ui,
            p,
            tr(lang, "Bật Equalizer 10 băng tần", "Enable 10-Band Equalizer"),
            appearance.audio_dsp.eq_enabled,
            motion,
            &mut drawer_state.eq_enabled_switch,
            &mut out.needs_repaint,
        ) {
            appearance.audio_dsp.eq_enabled = !appearance.audio_dsp.eq_enabled;
            mark_dsp_dirty();
        }
        if switch_row(
            ui,
            p,
            tr(lang, "Chống rè (Headroom)", "Anti-Clip Headroom"),
            appearance.audio_dsp.eq_no_clip,
            motion,
            &mut drawer_state.eq_no_clip_switch,
            &mut out.needs_repaint,
        ) {
            appearance.audio_dsp.eq_no_clip = !appearance.audio_dsp.eq_no_clip;
            mark_dsp_dirty();
        }

        let active_preset = eq::preset_name(&appearance.audio_dsp.eq_gains);
        let preset_options: Vec<_> = eq::PRESETS
            .iter()
            .enumerate()
            .map(|(index, &(name, _))| (Some(index), name))
            .collect();
        let active_index = eq::PRESETS.iter().position(|&(name, _)| active_preset == Some(name));
        let (picked, repaint) = controls::m3e_filter_chips(
            ui, "m3e_eq_presets", &preset_options, active_index, p, motion, &mut drawer_state.eq_preset_group,
        );
        out.needs_repaint |= repaint;
        if let Some(index) = picked.flatten() {
            let (_, preset_gains) = eq::PRESETS[index];
            appearance.audio_dsp.eq_gains = preset_gains;
            if preset_gains.iter().any(|&g| g != 0.0) {
                appearance.audio_dsp.eq_enabled = true;
            }
            out.needs_repaint = true;
            mark_dsp_dirty();
        }
        let is_flat = appearance.audio_dsp.eq_gains == [0.0; 10];
        if tonal_pill_button(
            ui,
            "Reset",
            !is_flat,
            p.secondary_container,
            p.on_secondary_container,
            vec2(64.0, 32.0),
        ) {
            appearance.audio_dsp.eq_gains = [0.0; 10];
            mark_dsp_dirty();
        }

        render_m3e_eq_response_curve(
            ui,
            p,
            &appearance.audio_dsp.eq_gains,
            appearance.audio_dsp.eq_enabled,
        );
        if render_m3e_eq_band_sliders(ui, p, &mut appearance.audio_dsp.eq_gains, appearance.audio_dsp.eq_enabled) {
            mark_dsp_dirty();
        }
    });
}

fn render_m3e_eq_response_curve(
    ui: &mut Ui,
    palette: &M3ePalette,
    gains: &eq::Gains,
    enabled: bool,
) {
    let w = ui.available_width().max(120.0);
    let (rect, _) = ui.allocate_exact_size(vec2(w, 88.0), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(12), palette.surface_container_high);

    let inner = rect.shrink2(vec2(10.0, 8.0));
    let mid_y = inner.center().y;
    painter.line_segment(
        [pos2(inner.left(), mid_y), pos2(inner.right(), mid_y)],
        Stroke::new(1.0_f32, unorm_tint(palette.on_surface_variant, 0.25)),
    );

    let curve = eq::response(gains);
    const SAMPLES: usize = 60;
    let f_min = 20.0_f32;
    let f_ratio = 20_000.0_f32 / f_min;
    let half_h = inner.height() * 0.5;
    let mut pts: Vec<Pos2> = Vec::with_capacity(SAMPLES);
    for i in 0..SAMPLES {
        let t = i as f32 / (SAMPLES - 1) as f32;
        let freq = f_min * f_ratio.powf(t);
        let db = curve(freq).clamp(-14.0, 14.0);
        pts.push(pos2(
            inner.left() + t * inner.width(),
            mid_y - (db / 14.0) * half_h,
        ));
    }
    let line_col = if enabled {
        palette.primary
    } else {
        unorm_tint(palette.on_surface_variant, 0.40)
    };
    painter.add(Shape::line(pts, Stroke::new(2.0_f32, line_col)));

    let lbl_col = unorm_tint(palette.on_surface_variant, 0.65);
    painter.text(
        pos2(inner.left() + 2.0, inner.top() + 5.0),
        egui::Align2::LEFT_CENTER,
        "+12",
        font_mono_bold(ui.ctx(), 9.0),
        lbl_col,
    );
    painter.text(
        pos2(inner.left() + 2.0, inner.bottom() - 5.0),
        egui::Align2::LEFT_CENTER,
        "-12",
        font_mono_bold(ui.ctx(), 9.0),
        lbl_col,
    );
}

fn render_m3e_eq_band_sliders(
    ui: &mut Ui,
    palette: &M3ePalette,
    gains: &mut eq::Gains,
    enabled: bool,
) -> bool {
    let mut dirty = false;
    let total_w = ui.available_width().max(200.0);
    let col_w = total_w / 10.0;
    let total_h = 184.0_f32;
    let (full_rect, _) = ui.allocate_exact_size(vec2(total_w, total_h), Sense::hover());
    let track_top = full_rect.top() + 20.0;
    let track_bottom = full_rect.bottom() - 22.0;
    let track_h = (track_bottom - track_top).max(20.0);
    let mid_y = (track_top + track_bottom) * 0.5;

    for (i, label) in EQ_BAND_LABELS.iter().enumerate() {
        let col_left = full_rect.left() + (i as f32) * col_w;
        let col_rect = Rect::from_min_max(
            pos2(col_left, full_rect.top()),
            pos2(col_left + col_w, full_rect.bottom()),
        );
        let hit_rect = Rect::from_min_max(
            pos2(col_left + 1.0, track_top - 6.0),
            pos2(col_left + col_w - 1.0, track_bottom + 6.0),
        );
        let resp = ui
            .interact(
                hit_rect,
                Id::new(("bong_m3e_eq_band", i)),
                Sense::click_and_drag(),
            )
            .on_hover_cursor(CursorIcon::PointingHand);

        if resp.double_clicked() {
            gains[i] = 0.0;
            dirty = true;
        } else if resp.dragged() || resp.clicked() {
            if let Some(pos) = resp.interact_pointer_pos() {
                let norm = ((track_bottom - pos.y) / track_h).clamp(0.0, 1.0);
                let raw_db = (norm * 2.0 - 1.0) * eq::MAX_DB;
                let snapped = ((raw_db * 2.0).round() * 0.5).clamp(-eq::MAX_DB, eq::MAX_DB);
                if (gains[i] - snapped).abs() > f32::EPSILON {
                    gains[i] = snapped;
                    dirty = true;
                }
            }
            if resp.clicked() {
                dirty = true;
            }
        }
        if resp.drag_stopped() {
            dirty = true;
        }

        let gain = gains[i].clamp(-eq::MAX_DB, eq::MAX_DB);
        let norm = (gain + eq::MAX_DB) / (2.0 * eq::MAX_DB);
        let cx = col_rect.center().x;
        let knob_y = track_bottom - norm * track_h;
        let painter = ui.painter();

        let val_text = if gain.abs() < 0.05 {
            "0".to_string()
        } else if gain.fract().abs() < 0.05 {
            format!("{gain:+.0}")
        } else {
            format!("{gain:+.1}")
        };
        let val_col = if enabled && gain.abs() >= 0.05 {
            palette.primary
        } else {
            palette.on_surface_variant
        };
        painter.text(
            pos2(cx, full_rect.top() + 8.0),
            egui::Align2::CENTER_CENTER,
            val_text,
            font_mono_bold(ui.ctx(), 9.5),
            val_col,
        );

        let track_rect =
            Rect::from_min_max(pos2(cx - 2.0, track_top), pos2(cx + 2.0, track_bottom));
        painter.rect_filled(track_rect, CornerRadius::same(2), palette.surface_container_highest);
        painter.line_segment(
            [pos2(cx - 5.0, mid_y), pos2(cx + 5.0, mid_y)],
            Stroke::new(1.0_f32, unorm_tint(palette.on_surface_variant, 0.30)),
        );

        let active_col = if enabled {
            palette.primary
        } else {
            unorm_tint(palette.on_surface_variant, 0.45)
        };
        if (knob_y - mid_y).abs() > 0.5 {
            let active_rect = Rect::from_min_max(
                pos2(cx - 2.0, knob_y.min(mid_y)),
                pos2(cx + 2.0, knob_y.max(mid_y)),
            );
            painter.rect_filled(active_rect, CornerRadius::same(2), active_col);
        }

        let knob_r = if resp.hovered() || resp.dragged() {
            7.5
        } else {
            6.0
        };
        painter.circle_filled(pos2(cx, knob_y), knob_r, active_col);
        painter.circle_filled(pos2(cx, knob_y), 2.2, palette.on_primary);

        painter.text(
            pos2(cx, full_rect.bottom() - 8.0),
            egui::Align2::CENTER_CENTER,
            *label,
            font_mono_bold(ui.ctx(), 9.5),
            palette.on_surface_variant,
        );
    }
    dirty
}

#[allow(clippy::too_many_arguments)]
fn render_settings_system_tab(
    ui: &mut Ui,
    avail_w: f32,
    col_gap: f32,
    appearance: &mut AppearanceConfig,
    drawer_state: &mut M3eSettingsDrawerState,
    input: &M3eSettingsInput<'_>,
    mut extras: Option<&mut M3eFullSettingsExtras<'_>>,
    out: &mut M3eSettingsOutput,
) {
    if avail_w >= 740.0 {
        let col_w = ((avail_w - col_gap) * 0.5).floor();
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = col_gap;
            ui.allocate_ui_with_layout(
                vec2(col_w, 0.0),
                Layout::top_down(Align::LEFT),
                |ui| {
                    ui.set_width(col_w);
                    ui.spacing_mut().item_spacing.y = 12.0;
                    render_system_language_and_shell_group(
                        ui,
                        appearance,
                        drawer_state,
                        input,
                        extras.as_deref_mut(),
                        out,
                    );
                    render_system_storage_group(ui, input, extras.as_deref_mut());
                    render_system_downloads_group(ui, input, extras.as_deref_mut());
                },
            );
            ui.allocate_ui_with_layout(
                vec2(col_w, 0.0),
                Layout::top_down(Align::LEFT),
                |ui| {
                    ui.set_width(col_w);
                    ui.spacing_mut().item_spacing.y = 12.0;
                    render_system_window_group(ui, appearance, drawer_state, input, out);
                    render_system_account_group(ui, input, extras.as_deref_mut());
                    render_system_info_group(ui, appearance, input, extras.as_deref());
                },
            );
        });
    } else {
        ui.spacing_mut().item_spacing.y = 12.0;
        render_system_language_and_shell_group(
            ui,
            appearance,
            drawer_state,
            input,
            extras.as_deref_mut(),
            out,
        );
        render_system_storage_group(ui, input, extras.as_deref_mut());
        render_system_downloads_group(ui, input, extras.as_deref_mut());
        render_system_window_group(ui, appearance, drawer_state, input, out);
        render_system_account_group(ui, input, extras.as_deref_mut());
        render_system_info_group(ui, appearance, input, extras.as_deref());
    }
}

fn render_system_language_and_shell_group(
    ui: &mut Ui,
    appearance: &mut AppearanceConfig,
    drawer_state: &mut M3eSettingsDrawerState,
    input: &M3eSettingsInput<'_>,
    extras: Option<&mut M3eFullSettingsExtras<'_>>,
    out: &mut M3eSettingsOutput,
) {
    let p = input.palette;
    let lang = input.lang;
    let motion = appearance.m3e.motion_preset;
    inspector_group(ui, p, |ui| {
        group_title(ui, p, tr(lang, "Ngôn ngữ & Giao diện", "Language & Interface"));
        let lang_opts = [
            (AppLanguage::Vi, "Tiếng Việt"),
            (AppLanguage::En, "English"),
        ];
        let (picked_lang, lang_rep) = m3e_connected_button_group(
            ui,
            "m3e_settings_language",
            &lang_opts,
            appearance.language,
            34.0,
            p,
            motion,
            &mut drawer_state.language_group,
        );
        out.needs_repaint |= lang_rep;
        if let Some(chosen) = picked_lang {
            if appearance.language != chosen {
                appearance.language = chosen;
                out.config_changed = true;
            }
        }

        ui.label(option_row_label(ui, p, m3e_text(lang, M3eTextKey::UiFamily)));
        let fam_opts = [
            (
                UiFamily::Classic,
                m3e_ui_family_label(lang, UiFamily::Classic),
            ),
            (
                UiFamily::M3eExpressive,
                m3e_ui_family_label(lang, UiFamily::M3eExpressive),
            ),
        ];
        let (picked_fam, fam_rep) = m3e_connected_button_group(
            ui,
            "m3e_settings_ui_family",
            &fam_opts,
            appearance.ui_family,
            34.0,
            p,
            motion,
            &mut drawer_state.ui_family_group,
        );
        out.needs_repaint |= fam_rep;
        if let Some(chosen) = picked_fam {
            match chosen {
                UiFamily::Classic => {
                    appearance.ui_family = UiFamily::Classic;
                    out.switch_to_classic = true;
                    out.config_changed = true;
                }
                UiFamily::M3eExpressive => {
                    if appearance.ui_family != UiFamily::M3eExpressive {
                        appearance.ui_family = UiFamily::M3eExpressive;
                        out.config_changed = true;
                    }
                }
            }
        }

        if switch_row(
            ui,
            p,
            tr(lang, "Nút điều khiển trên Taskbar", "Taskbar playback buttons"),
            appearance.audio_dsp.taskbar_thumbbar,
            motion,
            &mut drawer_state.taskbar_thumbbar_switch,
            &mut out.needs_repaint,
        ) {
            appearance.audio_dsp.taskbar_thumbbar = !appearance.audio_dsp.taskbar_thumbbar;
            out.save_dsp_config = true;
            if let Some(e) = extras {
                e.actions.save_dsp_config = true;
            }
        }
    });
}

fn render_system_storage_group(
    ui: &mut Ui,
    input: &M3eSettingsInput<'_>,
    mut extras: Option<&mut M3eFullSettingsExtras<'_>>,
) {
    let p = input.palette;
    let lang = input.lang;
    inspector_group(ui, p, |ui| {
        group_title(ui, p, tr(lang, "Lưu trữ & Bộ nhớ đệm", "Storage & Cache"));
        ui.label(
            RichText::new(tr(
                lang,
                "Ảnh bìa và dữ liệu tạm (thumbs, http_cache, stream_cache) có thể tải lại; thư viện và cài đặt được giữ nguyên.",
                "Thumbnails and temporary caches can be redownloaded; library and settings are kept.",
            ))
            .font(font_body(ui.ctx(), 11.5))
            .color(p.on_surface_variant),
        );

        let mut clear_clicked = false;
        let (size_label, clearing, status_text) = if let Some(ref mut e) = extras {
            if let Some((st, dir, status)) = e.storage.as_mut() {
                let now_secs = ui.input(|i| i.time);
                let sz = st.size(ui.ctx(), dir, now_secs);
                if let Some(freed) = st.take_freed() {
                    **status = Some(format!(
                        "{} {}",
                        tr(lang, "Đã giải phóng", "Freed"),
                        cache::size_text(freed)
                    ));
                }
                let text = sz.map_or_else(
                    || tr(lang, "Đang tính...", "Calculating...").to_owned(),
                    cache::size_text,
                );
                let clr = st.clearing();
                let st_msg = status.as_deref().map(str::to_owned);
                (text, clr, st_msg)
            } else {
                ("0 MB".to_owned(), false, None)
            }
        } else {
            ("0 MB".to_owned(), false, None)
        };

        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(
                    RichText::new(size_label)
                        .font(font_mono_bold(ui.ctx(), 13.5))
                        .color(p.primary),
                );
                if let Some(ref msg) = status_text {
                    ui.label(
                        RichText::new(msg)
                            .font(font_body(ui.ctx(), 11.5))
                            .color(p.on_surface_variant),
                    );
                }
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let btn_label = if clearing {
                    tr(lang, "Đang xóa...", "Clearing...")
                } else {
                    tr(lang, "Xóa bộ nhớ đệm", "Clear cache")
                };
                let btn_w = (ui
                    .painter()
                    .layout_no_wrap(btn_label.to_string(), font_medium(ui.ctx(), 11.5), p.on_secondary_container)
                    .size()
                    .x
                    + 26.0)
                    .max(108.0);
                if tonal_pill_button(
                    ui,
                    btn_label,
                    !clearing,
                    p.secondary_container,
                    p.on_secondary_container,
                    vec2(btn_w, 34.0),
                ) {
                    clear_clicked = true;
                }
            });
        });

        if clear_clicked {
            if let Some(e) = extras {
                e.actions.clear_cache = true;
            }
        }
    });
}

fn render_system_downloads_group(
    ui: &mut Ui,
    input: &M3eSettingsInput<'_>,
    extras: Option<&mut M3eFullSettingsExtras<'_>>,
) {
    let Some(e) = extras else {
        return;
    };
    let Some(dl) = e.downloads.as_deref_mut() else {
        return;
    };
    let p = input.palette;
    let lang = input.lang;
    inspector_group(ui, p, |ui| {
        group_title(ui, p, tr(lang, "Tải xuống ngoại tuyến", "Offline Downloads"));
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(tr(lang, "Nhạc đã tải xuống", "Downloaded music"))
                    .font(font_medium(ui.ctx(), 12.5))
                    .color(p.on_surface),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new(format!(
                        "{} {} • {}",
                        dl.items.len(),
                        tr(lang, "bài", "tracks"),
                        format_bytes_human(dl.total_bytes)
                    ))
                    .font(font_mono_bold(ui.ctx(), 12.0))
                    .color(p.primary),
                );
            });
        });
        let dir_str = dl.downloads_dir.display().to_string();
        ui.add(
            egui::Label::new(
                RichText::new(&dir_str)
                    .font(font_body(ui.ctx(), 11.5))
                    .color(p.on_surface_variant),
            )
            .truncate(),
        )
        .on_hover_text(&dir_str);

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
            if tonal_pill_button(
                ui,
                tr(lang, "Mở thư mục", "Open folder"),
                true,
                p.secondary_container,
                p.on_secondary_container,
                vec2(116.0, 32.0),
            ) {
                e.actions.open_downloads_dir = true;
            }
            let has_any = !dl.items.is_empty() || !dl.active.is_empty();
            if dl.confirm_clear_all {
                if tonal_pill_button(
                    ui,
                    tr(lang, "Xác nhận xóa?", "Confirm delete?"),
                    true,
                    p.error,
                    p.on_error,
                    vec2(126.0, 32.0),
                ) {
                    dl.confirm_clear_all = false;
                    e.actions.clear_all_downloads = true;
                }
                if tonal_pill_button(
                    ui,
                    tr(lang, "Hủy", "Cancel"),
                    true,
                    p.surface_container_high,
                    p.on_surface,
                    vec2(68.0, 32.0),
                ) {
                    dl.confirm_clear_all = false;
                }
            } else if tonal_pill_button(
                ui,
                tr(lang, "Xóa tất cả", "Clear all"),
                has_any,
                p.error_container,
                p.on_error_container,
                vec2(106.0, 32.0),
            ) {
                dl.confirm_clear_all = true;
            }
        });
    });
}

fn render_system_window_group(
    ui: &mut Ui,
    appearance: &mut AppearanceConfig,
    drawer_state: &mut M3eSettingsDrawerState,
    input: &M3eSettingsInput<'_>,
    out: &mut M3eSettingsOutput,
) {
    let p = input.palette;
    let lang = input.lang;
    let motion = appearance.m3e.motion_preset;
    inspector_group(ui, p, |ui| {
        group_title(
            ui,
            p,
            tr(lang, "Cửa sổ & Khay hệ thống", "Window & System Tray"),
        );
        ui.label(option_row_label(
            ui,
            p,
            tr(lang, "Khi bấm nút đóng (×)", "When closing window (×)"),
        ));
        let opts: Vec<(CloseAction, &str)> = CloseAction::ALL
            .iter()
            .map(|&a| (a, close_action_label(lang, a)))
            .collect();
        let (picked, rep) = m3e_connected_button_group(
            ui,
            "m3e_settings_close_action",
            &opts,
            appearance.system.close_action,
            34.0,
            p,
            motion,
            &mut drawer_state.close_action_group,
        );
        out.needs_repaint |= rep;
        if let Some(chosen) = picked {
            if appearance.system.close_action != chosen {
                appearance.system.close_action = chosen;
                out.config_changed = true;
            }
        }
        let desc = match appearance.system.close_action {
            CloseAction::MinimizeToTray => tr(
                lang,
                "Ẩn Bông xuống khay hệ thống và tiếp tục phát nhạc.",
                "Hide Bông to the system tray while playback continues.",
            ),
            CloseAction::SwitchToMiniPlayer => tr(
                lang,
                "Thu gọn thành cửa sổ Mini Player nổi và tiếp tục phát nhạc.",
                "Switch to the floating Mini Player while playback continues.",
            ),
            CloseAction::Exit => tr(
                lang,
                "Thoát hẳn Bông và dừng phát nhạc.",
                "Quit Bông completely and stop playback.",
            ),
        };
        ui.label(
            RichText::new(desc)
                .font(font_body(ui.ctx(), 11.5))
                .color(p.on_surface_variant),
        );
    });
}

fn render_system_account_group(
    ui: &mut Ui,
    input: &M3eSettingsInput<'_>,
    extras: Option<&mut M3eFullSettingsExtras<'_>>,
) {
    let Some(e) = extras else {
        return;
    };
    let Some(account) = e.account.as_deref_mut() else {
        return;
    };
    let p = input.palette;
    let lang = input.lang;
    inspector_group(ui, p, |ui| {
        group_title(ui, p, tr(lang, "Tài khoản SoundCloud", "SoundCloud Account"));
        if let Some(prof) = account.profile.clone() {
            ui.label(
                RichText::new(prof.display_name())
                    .font(font_semibold(ui.ctx(), 14.0))
                    .color(p.on_surface),
            );
            let sub = if !prof.permalink.trim().is_empty() {
                format!(
                    "@{} · {} {} · {} {}",
                    prof.permalink,
                    prof.followers_count,
                    tr(lang, "người theo dõi", "followers"),
                    prof.playlist_count,
                    tr(lang, "playlist", "playlists"),
                )
            } else {
                format!(
                    "{} {} · {} {}",
                    prof.followers_count,
                    tr(lang, "người theo dõi", "followers"),
                    prof.playlist_count,
                    tr(lang, "playlist", "playlists"),
                )
            };
            ui.label(
                RichText::new(sub)
                    .font(font_body(ui.ctx(), 11.5))
                    .color(p.on_surface_variant),
            );
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                if tonal_pill_button(
                    ui,
                    tr(lang, "Hồ sơ của tôi", "My profile"),
                    true,
                    p.secondary_container,
                    p.on_secondary_container,
                    vec2(108.0, 32.0),
                ) {
                    e.actions.open_my_profile = true;
                }
                let sync_lbl = if account.is_syncing {
                    tr(lang, "Đang đồng bộ...", "Syncing...")
                } else {
                    tr(lang, "Đồng bộ lại", "Sync now")
                };
                if tonal_pill_button(
                    ui,
                    sync_lbl,
                    !account.is_syncing,
                    p.surface_container_high,
                    p.on_surface,
                    vec2(108.0, 32.0),
                ) {
                    e.actions.sync_account = true;
                }
                if tonal_pill_button(
                    ui,
                    tr(lang, "Đăng xuất", "Sign out"),
                    true,
                    p.error_container,
                    p.on_error_container,
                    vec2(92.0, 32.0),
                ) {
                    e.actions.sign_out = true;
                }
            });
        } else {
            ui.label(
                RichText::new(tr(
                    lang,
                    "Đăng nhập để đồng bộ Bài hát đã thích, Bảng tin và Playlist cá nhân.",
                    "Sign in to sync your Liked tracks, Feed, and personal Playlists.",
                ))
                .font(font_body(ui.ctx(), 11.5))
                .color(p.on_surface_variant),
            );
            let busy = account.is_signing_in || account.is_loading_profile;
            let cta = if account.is_signing_in {
                tr(lang, "Đang mở đăng nhập...", "Opening sign-in...")
            } else if account.is_loading_profile {
                tr(lang, "Đang tải hồ sơ...", "Loading profile...")
            } else {
                tr(lang, "Đăng nhập SoundCloud", "Sign in to SoundCloud")
            };
            let btn_w = ui.available_width().max(160.0);
            if tonal_pill_button(ui, cta, !busy, p.primary, p.on_primary, vec2(btn_w, 34.0)) {
                e.actions.start_signin_webview = true;
            }
            let toggle_lbl = if account.manual_token_open {
                tr(lang, "Ẩn nhập oauth_token thủ công", "Hide manual oauth_token")
            } else {
                tr(lang, "Nhập oauth_token thủ công", "Enter oauth_token manually")
            };
            if ui
                .add(
                    egui::Label::new(
                        RichText::new(toggle_lbl)
                            .font(font_medium(ui.ctx(), 11.5))
                            .color(p.primary),
                    )
                    .sense(Sense::click()),
                )
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                account.manual_token_open = !account.manual_token_open;
            }
            if account.manual_token_open {
                Frame::new()
                    .fill(p.surface_container_high)
                    .corner_radius(group_inner_corner_radius())
                    .inner_margin(Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.add(
                            egui::TextEdit::singleline(&mut account.manual_token_input)
                                .password(true)
                                .hint_text(tr(
                                    lang,
                                    "Dán cookie oauth_token...",
                                    "Paste oauth_token cookie...",
                                ))
                                .font(font_body(ui.ctx(), 12.0))
                                .frame(false)
                                .desired_width(ui.available_width().max(120.0)),
                        );
                    });
                if tonal_pill_button(
                    ui,
                    tr(lang, "Xác nhận", "Confirm"),
                    !account.manual_token_input.trim().is_empty(),
                    p.secondary_container,
                    p.on_secondary_container,
                    vec2(104.0, 32.0),
                ) {
                    e.actions.submit_manual_token =
                        Some(account.manual_token_input.trim().to_string());
                    account.manual_token_input.clear();
                }
            }
        }
        if let Some(ref err) = account.status_error {
            ui.label(
                RichText::new(err)
                    .font(font_body(ui.ctx(), 11.5))
                    .color(p.error),
            );
        }
    });
}

fn render_system_info_group(
    ui: &mut Ui,
    appearance: &AppearanceConfig,
    input: &M3eSettingsInput<'_>,
    extras: Option<&M3eFullSettingsExtras<'_>>,
) {
    let p = input.palette;
    let lang = input.lang;
    let (ram, gpu, gen_id, voices) = extras.map_or(
        (ProcessMemoryMb::default(), "Unknown GPU", 0_u64, 0_usize),
        |e| (e.ram, e.gpu_adapter_name, e.generation_id, e.active_voices),
    );
    inspector_group(ui, p, |ui| {
        group_title(
            ui,
            p,
            tr(lang, "Thông tin ứng dụng & Hệ thống", "App & System Info"),
        );
        ui.label(
            RichText::new(format!("Bông v{}", env!("CARGO_PKG_VERSION")))
                .font(font_semibold(ui.ctx(), 14.0))
                .color(p.on_surface),
        );
        ui.label(
            RichText::new(format!(
                "{}: {}  |  Scheme: {}  |  Font: {}",
                tr(lang, "Giao diện", "Shell"),
                m3e_ui_family_label(lang, appearance.ui_family),
                m3e_scheme_label(lang, appearance.m3e.color_scheme),
                m3e_font_pairing_label(lang, appearance.m3e.font_pairing),
            ))
            .font(font_body(ui.ctx(), 11.5))
            .color(p.on_surface_variant),
        );
        ui.label(
            RichText::new(format!("GPU Adapter (D3D11): {gpu}"))
                .font(font_mono_bold(ui.ctx(), 11.5))
                .color(p.on_surface),
        );
        ui.label(
            RichText::new(format!(
                "RAM PrivateWS: {:.1} MB  |  WS: {:.1} MB  |  Commit: {:.1} MB",
                ram.private_working_set_mb, ram.working_set_mb, ram.private_commit_mb
            ))
            .font(font_mono_bold(ui.ctx(), 11.5))
            .color(p.primary),
        );
        ui.label(
            RichText::new(format!(
                "Engine generation_id: {gen_id}  |  active_voices: {voices}"
            ))
            .font(font_mono_bold(ui.ctx(), 11.5))
            .color(p.on_surface_variant),
        );
    });
}

fn animated_tonal_pill_button(
    ui: &mut Ui,
    label: &str,
    palette: &M3ePalette,
    t_sel: f32,
    t_press: f32,
    size: Vec2,
) -> (bool, bool) {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let pill_r = size.y * 0.5;
    let squircle_r = (size.y * 0.28).clamp(7.0, 12.0).min(pill_r);
    let r = pill_r + (squircle_r - pill_r) * t_press.clamp(0.0, 1.0) * 0.85;
    let rounding = CornerRadius::same(r.round().clamp(4.0, 24.0) as u8);
    let bg = mix_rgb(palette.surface_container_high, palette.primary, t_sel);
    let fg = mix_rgb(palette.on_surface_variant, palette.on_primary, t_sel);
    let state_bg = mix_rgb(bg, fg, m3e_state_layer_alpha(&resp));
    if ui.is_rect_visible(rect) {
        ui.painter().rect_filled(rect, rounding, state_bg);
        let max_w = (size.x - 14.0).max(16.0);
        let mut job = egui::text::LayoutJob::simple(
            label.to_string(),
            font_medium(ui.ctx(), OPTION_LABEL_SIZE),
            fg,
            max_w,
        );
        job.wrap = egui::text::TextWrapping {
            max_width: max_w,
            max_rows: 1,
            break_anywhere: false,
            overflow_character: Some('…'),
        };
        let galley = ui.painter().layout_job(job);
        ui.painter().galley(
            pos2(
                rect.center().x - galley.size().x * 0.5,
                rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            fg,
        );
    }
    (resp.clicked(), resp.is_pointer_button_down_on())
}

fn tonal_pill_button(
    ui: &mut Ui,
    label: &str,
    enabled: bool,
    fill: Color32,
    fg: Color32,
    size: Vec2,
) -> bool {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, mut resp) = ui.allocate_exact_size(size, sense);
    if enabled {
        resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    }
    let rounding = CornerRadius::same((size.y * 0.5).round().clamp(4.0, 24.0) as u8);
    let bg = if enabled {
        mix_rgb(fill, fg, m3e_state_layer_alpha(&resp))
    } else {
        unorm_tint(fill, 0.45)
    };
    let text_col = if enabled { fg } else { unorm_tint(fg, 0.50) };
    ui.painter().rect_filled(rect, rounding, bg);
    ui.painter().with_clip_rect(rect.shrink2(vec2(6.0, 0.0))).text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        font_medium(ui.ctx(), OPTION_LABEL_SIZE),
        text_col,
    );
    enabled && resp.clicked()
}

fn render_tonal_slider(
    ui: &mut Ui,
    palette: &M3ePalette,
    value: f32,
    min: f32,
    max: f32,
) -> Option<f32> {
    let span = (max - min).max(1e-5);
    let norm = ((value - min) / span).clamp(0.0, 1.0);
    let w = ui.available_width().max(60.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 24.0), Sense::click_and_drag());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);

    let pad = 8.0;
    let x0 = rect.left() + pad;
    let x1 = (rect.right() - pad).max(x0 + 1.0);
    let track_w = (x1 - x0).max(1.0);
    let knob_x = x0 + norm * track_w;
    let cy = rect.center().y;

    let track_rect = Rect::from_min_max(pos2(x0, cy - 3.0), pos2(x1, cy + 3.0));
    ui.painter()
        .rect_filled(track_rect, CornerRadius::same(3), palette.surface_container_high);
    let active_rect = Rect::from_min_max(pos2(x0, cy - 3.0), pos2(knob_x, cy + 3.0));
    ui.painter()
        .rect_filled(active_rect, CornerRadius::same(3), palette.primary);
    let thumb_r = if resp.dragged() || resp.hovered() {
        8.0
    } else {
        6.5
    };
    ui.painter()
        .circle_filled(pos2(knob_x, cy), thumb_r, palette.primary);

    if (resp.clicked() || resp.dragged()) && rect.width() > 0.0 {
        if let Some(pos) = resp.interact_pointer_pos() {
            let t = ((pos.x - x0) / track_w).clamp(0.0, 1.0);
            let next = (min + t * span).clamp(min, max);
            if (next - value).abs() > 1e-4 {
                return Some(next);
            }
        }
    }
    None
}

/// Encodes a Win32 `GetOpenFileNameW` filter string (`label\0pattern\0\0`) in UTF-16.
pub fn format_win32_filter_utf16(label: &str, pattern: &str) -> Vec<u16> {
    let mut out: Vec<u16> = label.encode_utf16().filter(|&u| u != 0).collect();
    out.push(0);
    out.extend(pattern.encode_utf16().filter(|&u| u != 0));
    out.push(0);
    out.push(0);
    out
}

#[cfg(windows)]
#[repr(C)]
struct OpenFileNameW {
    l_struct_size: u32,
    hwnd_owner: *mut std::ffi::c_void,
    h_instance: *mut std::ffi::c_void,
    lpstr_filter: *const u16,
    lpstr_custom_filter: *mut u16,
    n_max_cust_filter: u32,
    n_filter_index: u32,
    lpstr_file: *mut u16,
    n_max_file: u32,
    lpstr_file_title: *mut u16,
    n_max_file_title: u32,
    lpstr_initial_dir: *const u16,
    lpstr_title: *const u16,
    flags: u32,
    n_file_offset: u16,
    n_file_extension: u16,
    lpstr_def_ext: *const u16,
    l_cust_data: isize,
    lpfn_hook: *const std::ffi::c_void,
    lp_template_name: *const u16,
    pv_reserved: *mut std::ffi::c_void,
    dw_reserved: u32,
    flags_ex: u32,
}

#[cfg(windows)]
#[link(name = "comdlg32")]
extern "system" {
    fn GetOpenFileNameW(lpofn: *mut OpenFileNameW) -> i32;
}

#[cfg(windows)]
struct PickerComGuard {
    should_uninit: bool,
}

#[cfg(windows)]
impl Drop for PickerComGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            // SAFETY: Paired with a successful `CoInitializeEx` on this worker thread.
            unsafe { windows::Win32::System::Com::CoUninitialize() };
        }
    }
}

/// Opens the native Windows file picker filtered strictly to PNG and JPG images.
#[cfg(windows)]
pub fn pick_wallpaper_file_native(lang: AppLanguage) -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};

    const OFN_EXPLORER: u32 = 0x0008_0000;
    const OFN_FILEMUSTEXIST: u32 = 0x0000_1000;
    const OFN_PATHMUSTEXIST: u32 = 0x0000_0800;
    const OFN_NOCHANGEDIR: u32 = 0x0000_0008;
    const OFN_HIDEREADONLY: u32 = 0x0000_0004;

    // SAFETY: Initialize STA COM for the Vista/Win11 Explorer file dialog on this picker thread.
    let co_hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let _com_guard = PickerComGuard {
        should_uninit: co_hr.is_ok(),
    };

    let filter = format_win32_filter_utf16(
        "PNG / JPG (*.png;*.jpg;*.jpeg)",
        "*.png;*.jpg;*.jpeg",
    );
    let title: Vec<u16> = m3e_text(lang, M3eTextKey::ChooseWallpaper)
        .encode_utf16()
        .filter(|&u| u != 0)
        .chain(std::iter::once(0))
        .collect();
    let mut file_buf = [0u16; 4096];

    let mut ofn = OpenFileNameW {
        l_struct_size: std::mem::size_of::<OpenFileNameW>() as u32,
        hwnd_owner: std::ptr::null_mut(),
        h_instance: std::ptr::null_mut(),
        lpstr_filter: filter.as_ptr(),
        lpstr_custom_filter: std::ptr::null_mut(),
        n_max_cust_filter: 0,
        n_filter_index: 1,
        lpstr_file: file_buf.as_mut_ptr(),
        n_max_file: file_buf.len() as u32,
        lpstr_file_title: std::ptr::null_mut(),
        n_max_file_title: 0,
        lpstr_initial_dir: std::ptr::null(),
        lpstr_title: title.as_ptr(),
        flags: OFN_EXPLORER
            | OFN_FILEMUSTEXIST
            | OFN_PATHMUSTEXIST
            | OFN_NOCHANGEDIR
            | OFN_HIDEREADONLY,
        n_file_offset: 0,
        n_file_extension: 0,
        lpstr_def_ext: std::ptr::null(),
        l_cust_data: 0,
        lpfn_hook: std::ptr::null(),
        lp_template_name: std::ptr::null(),
        pv_reserved: std::ptr::null_mut(),
        dw_reserved: 0,
        flags_ex: 0,
    };

    // SAFETY: `ofn` points to valid stack-owned UTF-16 buffers for the modal call.
    let ok = unsafe { GetOpenFileNameW(&mut ofn) };
    if ok == 0 {
        return None;
    }

    let len = file_buf.iter().position(|&u| u == 0).unwrap_or(file_buf.len());
    if len == 0 {
        return None;
    }
    Some(PathBuf::from(OsString::from_wide(&file_buf[..len])))
}

#[cfg(not(windows))]
pub fn pick_wallpaper_file_native(_lang: AppLanguage) -> Option<PathBuf> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use bong::config::DEFAULT_M3E_SEED;
    use egui::{PointerButton, Shape};

    fn collect_rendered_text(shapes: &[egui::epaint::ClippedShape]) -> String {
        fn walk(shape: &Shape, out: &mut String) {
            match shape {
                Shape::Text(ts) => {
                    out.push_str(&ts.galley.job.text);
                    out.push('\n');
                }
                Shape::Vec(children) => {
                    for child in children {
                        walk(child, out);
                    }
                }
                _ => {}
            }
        }
        let mut text = String::new();
        for cs in shapes {
            walk(&cs.shape, &mut text);
        }
        text
    }

    #[test]
    fn win32_filter_utf16_only_includes_png_and_jpg_and_double_terminates() {
        let encoded = format_win32_filter_utf16(
            "PNG / JPG (*.png;*.jpg;*.jpeg)",
            "*.png;*.jpg;*.jpeg",
        );
        assert!(encoded.ends_with(&[0, 0]));

        let mut segments = encoded.split(|&u| u == 0);
        let label = String::from_utf16(segments.next().expect("label")).expect("utf16 label");
        let pattern =
            String::from_utf16(segments.next().expect("pattern")).expect("utf16 pattern");
        let term = segments.next().expect("terminator");
        assert_eq!(label, "PNG / JPG (*.png;*.jpg;*.jpeg)");
        assert_eq!(pattern, "*.png;*.jpg;*.jpeg");
        assert!(term.is_empty());

        #[cfg(all(windows, target_pointer_width = "64"))]
        assert_eq!(std::mem::size_of::<OpenFileNameW>(), 152);
    }

    #[test]
    fn settings_drawer_renders_all_controls_headless_without_panicking() {
        let ctx = egui::Context::default();
        fonts::configure_vietnamese_fonts(&ctx);

        let palette = generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let mut appearance = AppearanceConfig {
            ui_family: UiFamily::M3eExpressive,
            ..Default::default()
        };
        appearance.m3e.seed_source = M3eSeedSource::Custom;
        appearance.m3e.wallpaper_path = Some(r"C:\Wallpapers\forest.png".to_string());
        let mut drawer_state = M3eSettingsDrawerState::default();

        // Closed drawer must emit zero shapes and empty output.
        let mut closed_out = M3eSettingsOutput {
            config_changed: true,
            ..Default::default()
        };
        let closed_frame = ctx.run(egui::RawInput::default(), |ctx| {
            closed_out = render_m3e_settings_drawer(
                ctx,
                false,
                &mut appearance,
                &mut drawer_state,
                M3eSettingsInput {
                    palette: &palette,
                    seed: DEFAULT_M3E_SEED,
                    lang: AppLanguage::Vi,
                    is_dark: true,
                    edit_mode: false,
                    wallpaper_loading: false,
                    wallpaper_error: None,
                    top_inset: crate::ui::m3e::shell::TOP_BAR_H,
                    bottom_inset: 0.0,
                    crossfade_ms: 2500,
                    crossfade_style: CrossfadeStyle::Smooth,
                    instant_pause: false,
                },
            );
        });
        assert!(closed_frame.shapes.is_empty());
        assert!(!closed_out.config_changed);
        assert!(!closed_out.close_requested);
        assert!(!closed_out.needs_repaint);

        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 2600.0));
        for lang in [AppLanguage::Vi, AppLanguage::En] {
            let mut open_out = M3eSettingsOutput::default();
            let mut frame = egui::FullOutput::default();
            for step in 0..80 {
                frame = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        time: Some(step as f64 * 0.016),
                        ..Default::default()
                    },
                    |ctx| {
                        open_out = render_m3e_settings_drawer(
                            ctx,
                            true,
                            &mut appearance,
                            &mut drawer_state,
                            M3eSettingsInput {
                                palette: &palette,
                                seed: DEFAULT_M3E_SEED,
                                lang,
                                is_dark: true,
                                edit_mode: true,
                                wallpaper_loading: false,
                                wallpaper_error: Some("Sample wallpaper error"),
                                top_inset: crate::ui::m3e::shell::TOP_BAR_H,
                                bottom_inset: 100.0,
                                crossfade_ms: 2500,
                                crossfade_style: CrossfadeStyle::Smooth,
                                instant_pause: false,
                            },
                        );
                    },
                );
            }
            assert!(!open_out.close_requested);
            assert!(
                !open_out.needs_repaint,
                "settled drawer must report needs_repaint == false for {lang:?}"
            );
            let sr = open_out.scrim_rect.expect("scrim_rect must be reported");
            let dr = open_out.drawer_rect.expect("drawer_rect must be reported");
            assert!(sr.top() >= crate::ui::m3e::shell::TOP_BAR_H);
            assert!(dr.top() >= crate::ui::m3e::shell::TOP_BAR_H);
            assert!(dr.bottom() <= screen.bottom() - 100.0);
            let rendered = collect_rendered_text(&frame.shapes);

            assert!(rendered.contains(m3e_text(lang, M3eTextKey::ExpressivePalette)));
            assert!(rendered.contains(m3e_text(lang, M3eTextKey::FontPairing)));
            assert!(rendered.contains(m3e_text(lang, M3eTextKey::MotionPreset)));
            assert!(rendered.contains(tr(lang, "Chiến lược màu Bento", "Bento Color Strategy")));
            assert!(rendered.contains(tr(lang, "Mở Cài đặt đầy đủ →", "Open Full Settings →")));
            for fp in M3eFontPairing::ALL {
                assert!(rendered.contains(m3e_font_pairing_label(lang, fp)));
            }
            assert!(rendered.contains(m3e_color_preset_label(lang, M3eColorPreset::Coral)));
            assert!(rendered.contains(m3e_scheme_label(lang, M3eColorScheme::Vibrant)));
        }

        // Clicking scrim to the left of the drawer closes it.
        let scrim_click = pos2(120.0, 240.0);
        let mut click_close_out = M3eSettingsOutput::default();
        for pressed in [true, false] {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                events: vec![
                    egui::Event::PointerMoved(scrim_click),
                    egui::Event::PointerButton {
                        pos: scrim_click,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                click_close_out = render_m3e_settings_drawer(
                    ctx,
                    true,
                    &mut appearance,
                    &mut drawer_state,
                    M3eSettingsInput {
                        palette: &palette,
                        seed: DEFAULT_M3E_SEED,
                        lang: AppLanguage::Vi,
                        is_dark: true,
                        edit_mode: false,
                        wallpaper_loading: false,
                        wallpaper_error: None,
                        top_inset: crate::ui::m3e::shell::TOP_BAR_H,
                        bottom_inset: 100.0,
                        crossfade_ms: 2500,
                        crossfade_style: CrossfadeStyle::Smooth,
                        instant_pause: false,
                    },
                );
            });
        }
        assert!(click_close_out.close_requested);
    }

    #[test]
    fn quick_studio_open_full_settings_button_emits_navigation_flag() {
        let ctx = egui::Context::default();
        fonts::configure_vietnamese_fonts(&ctx);
        let palette = generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let mut appearance = AppearanceConfig {
            ui_family: UiFamily::M3eExpressive,
            ..Default::default()
        };
        let mut drawer_state = M3eSettingsDrawerState::default();
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 1200.0));

        let mut last_shapes = Vec::new();
        for step in 0..80 {
            let frame = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(step as f64 * 0.016),
                    ..Default::default()
                },
                |ctx| {
                    let _ = render_m3e_settings_drawer(
                        ctx,
                        true,
                        &mut appearance,
                        &mut drawer_state,
                        M3eSettingsInput {
                            palette: &palette,
                            seed: DEFAULT_M3E_SEED,
                            lang: AppLanguage::En,
                            is_dark: true,
                            edit_mode: false,
                            wallpaper_loading: false,
                            wallpaper_error: None,
                            top_inset: crate::ui::m3e::shell::TOP_BAR_H,
                            bottom_inset: 84.0,
                            crossfade_ms: 2500,
                            crossfade_style: CrossfadeStyle::Smooth,
                            instant_pause: false,
                        },
                    );
                },
            );
            last_shapes = frame.shapes;
        }

        fn find_label_pos(shape: &Shape, needle: &str, out: &mut Option<egui::Pos2>) {
            match shape {
                Shape::Text(ts) if ts.galley.text().contains(needle) => {
                    *out = Some(ts.pos + ts.galley.rect.size() * 0.5);
                }
                Shape::Vec(children) => {
                    for c in children {
                        find_label_pos(c, needle, out);
                    }
                }
                _ => {}
            }
        }

        let mut btn_pos = None;
        for cs in &last_shapes {
            find_label_pos(&cs.shape, "Open Full Settings", &mut btn_pos);
        }
        let click_pos = btn_pos.expect("Open Full Settings button must render in Quick Studio");

        let mut clicked_out = M3eSettingsOutput::default();
        for pressed in [true, false] {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events: vec![
                        egui::Event::PointerMoved(click_pos),
                        egui::Event::PointerButton {
                            pos: click_pos,
                            button: PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ctx| {
                    let out = render_m3e_settings_drawer(
                        ctx,
                        true,
                        &mut appearance,
                        &mut drawer_state,
                        M3eSettingsInput {
                            palette: &palette,
                            seed: DEFAULT_M3E_SEED,
                            lang: AppLanguage::En,
                            is_dark: true,
                            edit_mode: false,
                            wallpaper_loading: false,
                            wallpaper_error: None,
                            top_inset: crate::ui::m3e::shell::TOP_BAR_H,
                            bottom_inset: 84.0,
                            crossfade_ms: 2500,
                            crossfade_style: CrossfadeStyle::Smooth,
                            instant_pause: false,
                        },
                    );
                    clicked_out.open_full_settings |= out.open_full_settings;
                },
            );
        }
        assert!(
            clicked_out.open_full_settings,
            "clicking Open Full Settings in Quick Studio must set open_full_settings"
        );
    }

    #[test]
    fn settings_drawer_color_source_2x2_and_palette_swatches_do_not_overlap() {
        let ctx = egui::Context::default();
        fonts::configure_vietnamese_fonts(&ctx);
        let palette = generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let mut appearance = AppearanceConfig {
            ui_family: UiFamily::M3eExpressive,
            ..Default::default()
        };
        let mut drawer_state = M3eSettingsDrawerState::default();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 1520.0));
        let mut last_shapes = Vec::new();
        for i in 0..25 {
            let frame = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(i as f64 * 0.05),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let _ = render_m3e_full_settings_view(
                            ui,
                            &mut appearance,
                            &mut drawer_state,
                            M3eSettingsInput {
                                palette: &palette,
                                seed: DEFAULT_M3E_SEED,
                                lang: AppLanguage::En,
                                is_dark: true,
                                edit_mode: false,
                                wallpaper_loading: false,
                                wallpaper_error: Some("Sample wallpaper error"),
                                top_inset: crate::ui::m3e::shell::TOP_BAR_H,
                                bottom_inset: 100.0,
                                crossfade_ms: 2500,
                                crossfade_style: CrossfadeStyle::Smooth,
                                instant_pause: false,
                            },
                            None,
                        );
                    });
                },
            );
            last_shapes = frame.shapes;
        }

        fn find_text(shape: &Shape, needle: &str, out: &mut Vec<(Rect, usize)>) {
            match shape {
                Shape::Text(ts) if ts.galley.job.text == needle => {
                    out.push((
                        Rect::from_min_size(ts.pos, ts.galley.size()),
                        ts.galley.rows.len(),
                    ));
                }
                Shape::Vec(children) => {
                    for c in children {
                        find_text(c, needle, out);
                    }
                }
                _ => {}
            }
        }
        let locate = |needle: &str| -> (Rect, usize) {
            let mut hits = Vec::new();
            for cs in &last_shapes {
                find_text(&cs.shape, needle, &mut hits);
            }
            hits.into_iter()
                .next()
                .unwrap_or_else(|| panic!("expected label {needle:?} in full settings view"))
        };

        let mut source_rects = Vec::new();
        for label in ["Preset", "Album Art", "Wallpaper", "Custom Color"] {
            let (r, rows) = locate(label);
            assert_eq!(rows, 1, "{label} should fit on 1 line");
            assert!(
                r.left() >= screen.left() && r.right() <= screen.right(),
                "{label} clipped outside screen: {r:?}"
            );
            source_rects.push((label, r));
        }
        for i in 0..source_rects.len() {
            for j in (i + 1)..source_rects.len() {
                assert!(
                    !source_rects[i].1.intersects(source_rects[j].1),
                    "{} and {} overlapped",
                    source_rects[i].0,
                    source_rects[j].0
                );
            }
        }

        let rendered = collect_rendered_text(&last_shapes);
        assert!(
            rendered.replace('\n', " ").contains("Ocean Blue"),
            "palette tiles must show palette names"
        );
        for scheme_lbl in ["Expressive", "Monochrome"] {
            let (_r, rows) = locate(scheme_lbl);
            assert_eq!(rows, 1, "scheme label {scheme_lbl} must stay single-line");
        }
        for obsolete in ["Tension", "Gallery", "Outer Ring", "Tight Outline"] {
            assert!(
                !rendered.contains(obsolete),
                "obsolete backdrop control {obsolete:?} must be removed"
            );
        }
        assert!(rendered.contains("Color"));
        assert!(rendered.contains("Contrast"));
        assert!(rendered.contains("Sample wallpaper error"));
    }

    #[test]
    fn expressive_palette_labels_fit_two_drawer_columns_and_three_full_settings_columns() {
        let ctx = egui::Context::default();
        fonts::configure_vietnamese_fonts(&ctx);
        let palette = generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let input = M3eSettingsInput {
            palette: &palette,
            seed: DEFAULT_M3E_SEED,
            lang: AppLanguage::En,
            is_dark: true,
            edit_mode: false,
            wallpaper_loading: false,
            wallpaper_error: None,
            top_inset: 0.0,
            bottom_inset: 0.0,
            crossfade_ms: 2500,
            crossfade_style: CrossfadeStyle::Smooth,
            instant_pause: false,
        };
        let mut appearance = AppearanceConfig::default();
        let mut state = M3eSettingsDrawerState::default();

        for (width, cols) in [(340.0, 2), (560.0, 3)] {
            let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(width, 800.0));
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        render_group_expressive_palette(
                            ui,
                            &mut appearance,
                            &mut state,
                            &input,
                            &mut M3eSettingsOutput::default(),
                        );
                    });
                },
            );
            let entries: Vec<_> = PALETTE_PRESETS
                .iter()
                .map(|&preset| {
                    let label = m3e_color_preset_label(AppLanguage::En, preset);
                    out.shapes
                        .iter()
                        .find_map(|cs| match &cs.shape {
                            Shape::Text(text) if text.galley.job.text.replace('\n', " ") == label => {
                                assert!(text.galley.rows.len() <= 2, "{label}");
                                assert!(!text.galley.elided, "{label}");
                                Some((
                                    text.pos.y + text.galley.rows.last().unwrap().glyphs[0].pos.y,
                                    text.galley.mesh_bounds.translate(text.pos.to_vec2()),
                                ))
                            }
                            _ => None,
                        })
                        .unwrap_or_else(|| panic!("missing preset label {label}"))
                })
                .collect();
            let rects: Vec<_> = entries.iter().map(|(_, r)| *r).collect();
            for (i, (baseline_y, rect)) in entries.iter().enumerate() {
                assert!(screen.contains_rect(*rect));
                assert!((baseline_y - entries[i / cols * cols].0).abs() < 0.5);
                assert!(rects[..i].iter().all(|prior| !rect.intersects(*prior)));
                if i >= cols {
                    assert!(rect.top() > rects[i - cols].bottom());
                    assert!((rect.left() - rects[i - cols].left()).abs() < 0.5);
                }
            }
        }
    }

    #[test]
    fn custom_color_visual_picker_mutates_seed_hex_and_emits_config_changed() {
        let ctx = egui::Context::default();
        fonts::configure_vietnamese_fonts(&ctx);
        let palette = generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let mut appearance = AppearanceConfig {
            ui_family: UiFamily::M3eExpressive,
            ..Default::default()
        };
        appearance.m3e.seed_source = M3eSeedSource::Custom;
        appearance.m3e.custom_seed_hex = "#7B68EE".to_string();
        let initial_hex = appearance.m3e.custom_seed_hex.clone();
        let mut drawer_state = M3eSettingsDrawerState::default();
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 2600.0));

        let mut last_shapes = Vec::new();
        for step in 0..80 {
            let frame = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(step as f64 * 0.016),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let _ = render_m3e_full_settings_view(
                            ui,
                            &mut appearance,
                            &mut drawer_state,
                            M3eSettingsInput {
                                palette: &palette,
                                seed: DEFAULT_M3E_SEED,
                                lang: AppLanguage::En,
                                is_dark: true,
                                edit_mode: false,
                                wallpaper_loading: false,
                                wallpaper_error: None,
                                top_inset: crate::ui::m3e::shell::TOP_BAR_H,
                                bottom_inset: 0.0,
                                crossfade_ms: 2500,
                                crossfade_style: CrossfadeStyle::Smooth,
                                instant_pause: false,
                            },
                            None,
                        );
                    });
                },
            );
            last_shapes = frame.shapes;
        }

        fn find_mesh_bounds(shape: &Shape, target_h: f32, min_w: f32, out: &mut Option<Rect>) {
            match shape {
                Shape::Mesh(m)
                    if (m.calc_bounds().height() - target_h).abs() < 2.0
                        && m.calc_bounds().width() >= min_w =>
                {
                    *out = Some(m.calc_bounds());
                }
                Shape::Vec(children) => {
                    for c in children {
                        find_mesh_bounds(c, target_h, min_w, out);
                    }
                }
                _ => {}
            }
        }

        let mut sv_bounds = None;
        let mut hue_bounds = None;
        for cs in &last_shapes {
            find_mesh_bounds(&cs.shape, 112.0, 80.0, &mut sv_bounds);
            find_mesh_bounds(&cs.shape, 16.0, 80.0, &mut hue_bounds);
        }
        let sv_rect = sv_bounds.expect("expected 112px SV gradient mesh in Custom Color picker");
        let hue_rect = hue_bounds.expect("expected 16px Hue spectrum mesh in Custom Color picker");

        // Click near top-right of SV canvas (high saturation & brightness).
        let sv_click = pos2(sv_rect.right() - 10.0, sv_rect.top() + 10.0);
        let mut sv_changed = false;
        for pressed in [true, false] {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events: vec![
                        egui::Event::PointerMoved(sv_click),
                        egui::Event::PointerButton {
                            pos: sv_click,
                            button: PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let out = render_m3e_full_settings_view(
                            ui,
                            &mut appearance,
                            &mut drawer_state,
                            M3eSettingsInput {
                                palette: &palette,
                                seed: DEFAULT_M3E_SEED,
                                lang: AppLanguage::En,
                                is_dark: true,
                                edit_mode: false,
                                wallpaper_loading: false,
                                wallpaper_error: None,
                                top_inset: crate::ui::m3e::shell::TOP_BAR_H,
                                bottom_inset: 0.0,
                                crossfade_ms: 2500,
                                crossfade_style: CrossfadeStyle::Smooth,
                                instant_pause: false,
                            },
                            None,
                        );
                        sv_changed |= out.config_changed;
                    });
                },
            );
        }
        assert!(sv_changed, "clicking SV canvas must emit config_changed == true");
        assert_ne!(appearance.m3e.custom_seed_hex, initial_hex);
        let after_sv_hex = appearance.m3e.custom_seed_hex.clone();

        // Click near center of Hue spectrum bar.
        let hue_click = pos2(hue_rect.center().x, hue_rect.center().y);
        let mut hue_changed = false;
        for pressed in [true, false] {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events: vec![
                        egui::Event::PointerMoved(hue_click),
                        egui::Event::PointerButton {
                            pos: hue_click,
                            button: PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let out = render_m3e_full_settings_view(
                            ui,
                            &mut appearance,
                            &mut drawer_state,
                            M3eSettingsInput {
                                palette: &palette,
                                seed: DEFAULT_M3E_SEED,
                                lang: AppLanguage::En,
                                is_dark: true,
                                edit_mode: false,
                                wallpaper_loading: false,
                                wallpaper_error: None,
                                top_inset: crate::ui::m3e::shell::TOP_BAR_H,
                                bottom_inset: 0.0,
                                crossfade_ms: 2500,
                                crossfade_style: CrossfadeStyle::Smooth,
                                instant_pause: false,
                            },
                            None,
                        );
                        hue_changed |= out.config_changed;
                    });
                },
            );
        }
        assert!(hue_changed, "clicking Hue bar must emit config_changed == true");
        assert_ne!(appearance.m3e.custom_seed_hex, after_sv_hex);
    }

    #[test]
    fn scheme_swatches_refresh_with_seed_contrast_and_appearance() {
        let mut state = M3eSettingsDrawerState::default();
        let ocean = M3eColorPreset::OceanBlue.seed_rgb();
        let coral = M3eColorPreset::Coral.seed_rgb();
        let mut previous = None;
        for (seed, contrast, is_dark) in [
            (ocean, M3eContrast::Standard, true),
            (coral, M3eContrast::Standard, true),
            (coral, M3eContrast::High, true),
            (coral, M3eContrast::High, false),
        ] {
            let current = *state.swatches_for(seed, contrast, is_dark);
            let expected = M3eColorScheme::ALL.map(|scheme| {
                let pal = generate_palette(seed, scheme, contrast, is_dark);
                studio_swatches::scheme_swatch_tones(scheme, &pal)
            });
            assert_eq!(current, expected);
            assert_ne!(Some(current), previous);
            previous = Some(current);
        }
    }

    #[test]
    fn preset_swatches_keep_distinct_expressive_identities_independent_of_active_scheme() {
        let mut state = M3eSettingsDrawerState::default();
        let swatches = *state.preset_swatches_for(M3eContrast::Standard);
        let indigo_idx = PALETTE_PRESETS
            .iter()
            .position(|&p| p == M3eColorPreset::Indigo)
            .unwrap();
        let coral_idx = PALETTE_PRESETS
            .iter()
            .position(|&p| p == M3eColorPreset::Coral)
            .unwrap();
        let mono_idx = PALETTE_PRESETS
            .iter()
            .position(|&p| p == M3eColorPreset::Monochrome)
            .unwrap();
        assert_ne!(swatches[indigo_idx][1], swatches[coral_idx][1]);
        let mono_prim = swatches[mono_idx][1];
        assert!(
            mono_prim.r().abs_diff(mono_prim.g()) <= 2 && mono_prim.g().abs_diff(mono_prim.b()) <= 2,
            "Monochrome preset swatch must remain achromatic: {mono_prim:?}"
        );
    }

    #[test]
    fn audio_and_crossfade_group_emits_all_three_actions_and_settles_idle() {
        let ctx = egui::Context::default();
        fonts::configure_vietnamese_fonts(&ctx);
        let palette = generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let mut appearance = AppearanceConfig {
            ui_family: UiFamily::M3eExpressive,
            ..Default::default()
        };
        let mut drawer_state = M3eSettingsDrawerState {
            active_tab: M3eSettingsTab::Audio,
            ..Default::default()
        };
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 2600.0));
        let make_input = || M3eSettingsInput {
            palette: &palette,
            seed: DEFAULT_M3E_SEED,
            lang: AppLanguage::En,
            is_dark: true,
            edit_mode: false,
            wallpaper_loading: false,
            wallpaper_error: None,
            top_inset: crate::ui::m3e::shell::TOP_BAR_H,
            bottom_inset: 0.0,
            crossfade_ms: 2500,
            crossfade_style: CrossfadeStyle::Smooth,
            instant_pause: false,
        };

        let mut last_shapes = Vec::new();
        let mut settled_out = M3eSettingsOutput::default();
        let mut time = 0.0_f64;
        for _ in 0..80 {
            time += 0.016;
            let frame = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(time),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        settled_out = render_m3e_full_settings_view(
                            ui,
                            &mut appearance,
                            &mut drawer_state,
                            make_input(),
                            None,
                        );
                    });
                },
            );
            last_shapes = frame.shapes;
        }
        assert!(!settled_out.needs_repaint, "audio settings must settle with zero idle repaint");
        assert!(settled_out.set_crossfade_ms.is_none());
        assert!(settled_out.set_crossfade_style.is_none());
        assert!(settled_out.set_instant_pause.is_none());

        fn find_label_rect(shape: &Shape, needle: &str, out: &mut Option<Rect>) {
            match shape {
                Shape::Text(ts) if ts.galley.job.text == needle => {
                    *out = Some(Rect::from_min_size(ts.pos, ts.galley.size()));
                }
                Shape::Vec(children) => {
                    for c in children {
                        find_label_rect(c, needle, out);
                    }
                }
                _ => {}
            }
        }
        let locate = |needle: &str| -> Rect {
            let mut hit = None;
            for cs in &last_shapes {
                find_label_rect(&cs.shape, needle, &mut hit);
            }
            hit.unwrap_or_else(|| panic!("expected label {needle:?} in full settings view"))
        };

        let mut click = |pos: egui::Pos2| -> M3eSettingsOutput {
            let mut agg = M3eSettingsOutput::default();
            for pressed in [true, false] {
                time += 0.016;
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        time: Some(time),
                        events: vec![
                            egui::Event::PointerMoved(pos),
                            egui::Event::PointerButton {
                                pos,
                                button: PointerButton::Primary,
                                pressed,
                                modifiers: egui::Modifiers::NONE,
                            },
                        ],
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            let out = render_m3e_full_settings_view(
                                ui,
                                &mut appearance,
                                &mut drawer_state,
                                make_input(),
                                None,
                            );
                            agg.set_crossfade_style =
                                agg.set_crossfade_style.or(out.set_crossfade_style);
                            agg.set_crossfade_ms = agg.set_crossfade_ms.or(out.set_crossfade_ms);
                            agg.set_instant_pause = agg.set_instant_pause.or(out.set_instant_pause);
                            agg.set_auto_radio_enabled =
                                agg.set_auto_radio_enabled.or(out.set_auto_radio_enabled);
                            agg.save_dsp_config |= out.save_dsp_config;
                        });
                    },
                );
            }
            agg
        };

        let autodj_rect = locate("AutoDJ");
        let style_out = click(autodj_rect.center());
        assert_eq!(style_out.set_crossfade_style, Some(CrossfadeStyle::AutoDj));

        let dur_label = locate("Crossfade Duration");
        let readout_label = locate("2.5s");
        let slider_click = pos2(
            (dur_label.left() + readout_label.right()) * 0.5,
            dur_label.bottom() + 22.0,
        );
        let ms_out = click(slider_click);
        let picked_ms = ms_out.set_crossfade_ms.expect("clicking slider must emit set_crossfade_ms");
        assert_eq!(picked_ms % 500, 0);
        assert!(picked_ms <= MAX_CROSSFADE_MS && picked_ms != 2500);

        let pause_label = locate("Instant Pause");
        fn find_switch_rect(shape: &Shape, target_y: f32, out: &mut Option<Rect>) {
            match shape {
                Shape::Rect(r)
                    if (r.rect.width() - 52.0).abs() < 0.5
                        && (r.rect.height() - 32.0).abs() < 0.5
                        && (r.rect.center().y - target_y).abs() < 16.0 =>
                {
                    *out = Some(r.rect);
                }
                Shape::Vec(children) => {
                    for c in children {
                        find_switch_rect(c, target_y, out);
                    }
                }
                _ => {}
            }
        }
        let mut switch_rect = None;
        for cs in &last_shapes {
            find_switch_rect(&cs.shape, pause_label.center().y, &mut switch_rect);
        }
        let switch_click = switch_rect
            .expect("expected 52x32 Instant Pause switch next to label")
            .center();
        let pause_out = click(switch_click);
        assert_eq!(pause_out.set_instant_pause, Some(true));

        let auto_label = locate("Autoplay similar songs");
        let mut auto_sw_rect = None;
        for cs in &last_shapes {
            find_switch_rect(&cs.shape, auto_label.center().y, &mut auto_sw_rect);
        }
        let auto_out = click(auto_sw_rect.expect("auto radio switch").center());
        assert_eq!(auto_out.set_auto_radio_enabled, Some(true));

        let late_label = locate("Late Night Mode");
        let mut late_sw_rect = None;
        for cs in &last_shapes {
            find_switch_rect(&cs.shape, late_label.center().y, &mut late_sw_rect);
        }
        let dsp_out = click(late_sw_rect.expect("late night switch").center());
        assert!(dsp_out.save_dsp_config);
        assert!(appearance.audio_dsp.late_night);

        // Quick Studio drawer shows compact shortcut link to Audio & Equalizer.
        let mut drawer_out = M3eSettingsOutput::default();
        let mut drawer_shapes = Vec::new();
        for _ in 0..80 {
            time += 0.016;
            let frame = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(time),
                    ..Default::default()
                },
                |ctx| {
                    drawer_out = render_m3e_settings_drawer(
                        ctx,
                        true,
                        &mut appearance,
                        &mut drawer_state,
                        make_input(),
                    );
                },
            );
            drawer_shapes = frame.shapes;
        }
        assert!(!drawer_out.needs_repaint, "drawer must settle cleanly");
        assert!(collect_rendered_text(&drawer_shapes).contains("Audio & Equalizer"));
    }


    #[test]
    fn full_settings_reclaims_desktop_height_and_keeps_narrow_navigation_in_two_rows() {
        let palette = generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        for (width, desktop) in [
            (1280.0, true),
            (880.0, true),
            (656.0, true),
            (640.0, false),
            (600.0, false),
        ] {
            // The central panel adds an 8px margin on each side.
            for lang in [AppLanguage::En, AppLanguage::Vi] {
                let ctx = egui::Context::default();
                fonts::configure_vietnamese_fonts(&ctx);
                let mut appearance = AppearanceConfig::default();
                let mut state = M3eSettingsDrawerState::default();
                let screen = Rect::from_min_size(Pos2::ZERO, vec2(width, 720.0));
                let mut frame = egui::FullOutput::default();
                for step in 0..30 {
                    frame = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(screen),
                            time: Some(step as f64 * 0.04),
                            ..Default::default()
                        },
                        |ctx| {
                            egui::CentralPanel::default().show(ctx, |ui| {
                                render_m3e_full_settings_view(
                                    ui,
                                    &mut appearance,
                                    &mut state,
                                    M3eSettingsInput {
                                        palette: &palette,
                                        seed: DEFAULT_M3E_SEED,
                                        lang,
                                        is_dark: true,
                                        edit_mode: false,
                                        wallpaper_loading: false,
                                        wallpaper_error: None,
                                        top_inset: 0.0,
                                        bottom_inset: 0.0,
                                        crossfade_ms: 0,
                                        crossfade_style: CrossfadeStyle::Smooth,
                                        instant_pause: false,
                                    },
                                    None,
                                );
                            });
                        },
                    );
                }
                let find_label = |label| {
                    frame
                        .shapes
                        .iter()
                        .find_map(|entry| match &entry.shape {
                            Shape::Text(text) if text.galley.text() == label => Some((
                                Rect::from_min_size(text.pos, text.galley.size()),
                                entry.clip_rect,
                            )),
                            _ => None,
                        })
                        .unwrap_or_else(|| panic!("missing {label} at width {width}, {lang:?}"))
                };
                let primary = [
                    "M3E Studio",
                    tr(lang, "Âm thanh", "Audio"),
                    "Equalizer",
                    tr(lang, "Hệ thống", "System"),
                    tr(lang, "Phím tắt", "Shortcuts"),
                ]
                .map(|label| find_label(label).0);
                let modules = StudioModule::options(lang).map(|(_, label)| find_label(label).0);
                let (content, clip) = find_label(m3e_text(lang, M3eTextKey::ExpressivePalette));
                if desktop {
                    let rail = frame
                        .shapes
                        .iter()
                        .find_map(|entry| match &entry.shape {
                            Shape::Rect(rect)
                                if rect.fill == palette.surface_container_low
                                    && rect.rect.width() == 196.0 =>
                            {
                                Some(rect.rect)
                            }
                            _ => None,
                        })
                        .expect("196px navigation rail");
                    assert!(content.left() >= rail.right() + 16.0);
                    assert!(content.top() < 55.0 && clip.height() > 640.0);
                    assert!(
                        primary
                            .iter()
                            .chain(&modules)
                            .all(|rect| rail.contains_rect(*rect))
                    );

                    let active_pill = |fill, height| {
                        frame.shapes.iter().find_map(|entry| match &entry.shape {
                            Shape::Rect(rect) if rail.contains_rect(rect.rect)
                                && rect.fill == fill && rect.rect.height() == height => Some(rect.rect),
                            _ => None,
                        }).expect("active rail pill")
                    };
                    let studio_pill = active_pill(palette.primary_container, 34.0);
                    let module_pill = active_pill(palette.primary, 30.0);
                    assert_eq!(module_pill.left() - studio_pill.left(), 14.0);
                    assert_eq!(primary[0].left() - studio_pill.left(), 38.0);
                    assert_eq!(modules[0].left() - module_pill.left(), 32.0);
                    assert!(
                        modules[0].top() > primary[0].bottom()
                            && primary[1].top() > modules[3].bottom()
                    );
                    // All 4 Studio submodules render leading vector icon meshes inside the rail.
                    let sub_icon_count = frame
                        .shapes
                        .iter()
                        .filter(|entry| match &entry.shape {
                            Shape::Mesh(mesh) => {
                                let b = mesh.calc_bounds();
                                rail.contains_rect(b)
                                    && (b.center().x - (module_pill.left() + 16.0)).abs() < 2.0
                                    && b.top() >= modules[0].top() - 12.0
                                    && b.bottom() <= modules[3].bottom() + 12.0
                            }
                            _ => false,
                        })
                        .count();
                    assert_eq!(sub_icon_count, 4, "all 4 Studio submodules must render leading icons");
                } else {
                    let fits_row = |row: &[Rect]| {
                        assert!(row.iter().all(|rect| screen.contains_rect(*rect)));
                        assert!(row.windows(2).all(|pair| pair[0].right() < pair[1].left()
                            && (pair[0].center().y - pair[1].center().y).abs() < 1.0));
                    };
                    fits_row(&primary);
                    fits_row(&modules);
                    assert!(modules[0].top() > primary[0].bottom());
                    assert!(content.top() > modules[0].bottom() && content.top() < 125.0);
                }
            }
        }
    }

    #[test]
    fn full_settings_four_tabs_switch_emit_actions_and_settle_idle() {
        let ctx = egui::Context::default();
        fonts::configure_vietnamese_fonts(&ctx);
        let palette = generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let appearance = AppearanceConfig {
            ui_family: UiFamily::M3eExpressive,
            ..Default::default()
        };
        let drawer_state = M3eSettingsDrawerState::default();
        let storage = cache::Storage::default();
        let cache_status = None;
        let downloads = DownloadsUiState::default();
        let account = AccountUiState::default();
        let temp_dir = std::env::temp_dir().join("bong-m3e-settings-4tab-test");
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 2600.0));
        let time = 0.0_f64;

        let make_input = || M3eSettingsInput {
            palette: &palette,
            seed: DEFAULT_M3E_SEED,
            lang: AppLanguage::En,
            is_dark: true,
            edit_mode: false,
            wallpaper_loading: false,
            wallpaper_error: None,
            top_inset: crate::ui::m3e::shell::TOP_BAR_H,
            bottom_inset: 0.0,
            crossfade_ms: 2500,
            crossfade_style: CrossfadeStyle::Smooth,
            instant_pause: false,
        };

        let find_text = |shapes: &[egui::epaint::ClippedShape], needle: &str| -> Option<Rect> {
            fn walk(shape: &Shape, needle: &str, out: &mut Option<Rect>) {
                if out.is_some() {
                    return;
                }
                match shape {
                    Shape::Text(ts) if ts.galley.job.text == needle => {
                        *out = Some(Rect::from_min_size(ts.pos, ts.galley.size()));
                    }
                    Shape::Vec(children) => {
                        for c in children {
                            walk(c, needle, out);
                        }
                    }
                    _ => {}
                }
            }
            let mut hit = None;
            for cs in shapes {
                walk(&cs.shape, needle, &mut hit);
            }
            hit
        };

        // Cycle through all 4 tabs via segmented tab bar and verify settled idle state.
        struct Harness {
            appearance: AppearanceConfig,
            drawer_state: M3eSettingsDrawerState,
            storage: cache::Storage,
            cache_status: Option<String>,
            downloads: DownloadsUiState,
            account: AccountUiState,
            temp_dir: PathBuf,
            time: f64,
        }
        impl Harness {
            fn step_frame(
                &mut self,
                ctx: &egui::Context,
                screen: Rect,
                palette: &M3ePalette,
                events: Vec<egui::Event>,
            ) -> (Vec<egui::epaint::ClippedShape>, M3eSettingsOutput, ViewsActions) {
                self.time += 0.016;
                let mut out = M3eSettingsOutput::default();
                let mut actions = ViewsActions::default();
                let frame = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        time: Some(self.time),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            out = render_m3e_full_settings_view(
                                ui,
                                &mut self.appearance,
                                &mut self.drawer_state,
                                M3eSettingsInput {
                                    palette,
                                    seed: DEFAULT_M3E_SEED,
                                    lang: AppLanguage::En,
                                    is_dark: true,
                                    edit_mode: false,
                                    wallpaper_loading: false,
                                    wallpaper_error: None,
                                    top_inset: crate::ui::m3e::shell::TOP_BAR_H,
                                    bottom_inset: 0.0,
                                    crossfade_ms: 2500,
                                    crossfade_style: CrossfadeStyle::Smooth,
                                    instant_pause: false,
                                },
                                Some(M3eFullSettingsExtras {
                                    volume: 0.8,
                                    auto_radio_enabled: true,
                                    generation_id: 7,
                                    active_voices: 1,
                                    ram: ProcessMemoryMb {
                                        private_working_set_mb: 42.5,
                                        working_set_mb: 68.0,
                                        private_commit_mb: 55.2,
                                    },
                                    gpu_adapter_name: "TestD3D11Adapter",
                                    storage: Some((
                                        &mut self.storage,
                                        &self.temp_dir,
                                        &mut self.cache_status,
                                    )),
                                    downloads: Some(&mut self.downloads),
                                    account: Some(&mut self.account),
                                    mascot: None,
                                    actions: &mut actions,
                                }),
                            );
                        });
                    },
                );
                (frame.shapes, out, actions)
            }

            fn settle(
                &mut self,
                ctx: &egui::Context,
                screen: Rect,
                palette: &M3ePalette,
                expected_needle: &str,
            ) -> Vec<egui::epaint::ClippedShape> {
                let mut shapes = Vec::new();
                let mut out = M3eSettingsOutput::default();
                for _ in 0..80 {
                    let (s, o, _) = self.step_frame(ctx, screen, palette, Vec::new());
                    shapes = s;
                    out = o;
                }
                assert!(!out.needs_repaint, "tab {expected_needle} must settle idle");
                let text = collect_rendered_text(&shapes);
                assert!(
                    text.contains(expected_needle),
                    "expected {expected_needle:?} in tab {:?}",
                    self.drawer_state.active_tab
                );
                shapes
            }

            fn click_at(
                &mut self,
                ctx: &egui::Context,
                screen: Rect,
                palette: &M3ePalette,
                pos: egui::Pos2,
            ) -> (M3eSettingsOutput, ViewsActions) {
                let mut agg_out = M3eSettingsOutput::default();
                let mut agg_actions = ViewsActions::default();
                for pressed in [true, false] {
                    let (_, out, actions) = self.step_frame(
                        ctx,
                        screen,
                        palette,
                        vec![
                            egui::Event::PointerMoved(pos),
                            egui::Event::PointerButton {
                                pos,
                                button: PointerButton::Primary,
                                pressed,
                                modifiers: egui::Modifiers::NONE,
                            },
                        ],
                    );
                    agg_out.config_changed |= out.config_changed;
                    agg_out.save_dsp_config |= out.save_dsp_config;
                    agg_actions.save_dsp_config |= actions.save_dsp_config;
                    agg_actions.clear_cache |= actions.clear_cache;
                }
                (agg_out, agg_actions)
            }
        }

        let mut h = Harness {
            appearance,
            drawer_state,
            storage,
            cache_status,
            downloads,
            account,
            temp_dir,
            time,
        };

        // Switch through all Studio modules using the pinned selector.
        let color_shapes = h.settle(&ctx, screen, &palette, "Contrast");
        let color_text = collect_rendered_text(&color_shapes);
        for label in ["Expressive Palette", "Color scheme", "Color source", "Contrast", "Bento Color Strategy"] {
            assert!(color_text.to_lowercase().contains(&label.to_lowercase()), "{label}");
        }
        assert!(find_text(&color_shapes, "Clock Font Preference").is_none());
        assert!(find_text(&color_shapes, "Sync Random").is_none());

        let mut studio_shapes = color_shapes;
        for (module, label, group_labels) in [
            (StudioModule::BackdropDecor, "Backdrop", &[
                "Block Decor Shapes", "Focus View Background", "Mini Player Background",
                "Listening Stats Decor", "Sync Random", "Randomize Backdrop", "Randomize Decor", "Reset",
            ][..]),
            (StudioModule::TypeClockMotion, "Clock", &[
                "Font Pairing", "Clock Style", "Clock Font Preference", "Card Corner Radius", "Motion",
            ][..]),
            (StudioModule::CanvasPersonal, "Canvas", &[
                "Canvas Widgets (Pin / Hide)", "Enable Edit & Pin Mode", "Personalization", "Player Bar & Typography",
            ][..]),
        ] {
            let position = find_text(&studio_shapes, label).expect(label).center();
            h.click_at(&ctx, screen, &palette, position);
            assert_eq!(h.drawer_state.studio_module, module);
            studio_shapes = h.settle(&ctx, screen, &palette, group_labels[0]);
            assert_eq!(find_text(&studio_shapes, label).expect(label).center(), position);
            let text = collect_rendered_text(&studio_shapes);
            if module == StudioModule::BackdropDecor {
                let focus = find_text(&studio_shapes, "Focus View Background").unwrap();
                let block = find_text(&studio_shapes, "Block Decor Shapes").unwrap();
                assert!(block.left() > focus.left() + 200.0, "wide layout puts cards in two columns");
                let narrow = Rect::from_min_size(screen.min, vec2(700.0, screen.height()));
                let narrow_shapes = h.settle(&ctx, narrow, &palette, "Block Decor Shapes");
                let focus = find_text(&narrow_shapes, "Focus View Background").unwrap();
                let block = find_text(&narrow_shapes, "Block Decor Shapes").unwrap();
                assert!((block.left() - focus.left()).abs() < 20.0 && block.top() > focus.bottom(),
                    "narrow layout stacks the same cards");
                studio_shapes = h.settle(&ctx, screen, &palette, "Block Decor Shapes");
            }
            for label in group_labels {
                assert!(find_text(&studio_shapes, label).is_some(), "missing {label} in {module:?}");
            }
            assert!(!text.contains("Randomize Layout"));
            assert_eq!(text.matches("Sync Random").count(), usize::from(module == StudioModule::BackdropDecor));
            assert_eq!(text.matches("Clock Font Preference").count(), usize::from(module == StudioModule::TypeClockMotion));
        }
        // Switch to Audio and catch the accordion mid-collapse.
        let shortcuts_open = find_text(&studio_shapes, "Shortcuts").unwrap().center().y;
        assert_eq!(h.drawer_state.studio_sub_spring.spec, PANEL_SLIDE);
        let _ = h.click_at(
            &ctx,
            screen,
            &palette,
            find_text(&studio_shapes, "Audio").expect("Audio tab").center(),
        );
        assert_eq!(h.drawer_state.active_tab, M3eSettingsTab::Audio);
        let (midway_shapes, midway_out, _) = h.step_frame(&ctx, screen, &palette, Vec::new());
        assert!(midway_out.needs_repaint);
        let reveal = h.drawer_state.studio_sub_spring.value;
        assert!(reveal > 0.0 && reveal < 1.0);
        let shortcuts_midway = find_text(&midway_shapes, "Shortcuts").unwrap().center().y;
        let audio_shapes = h.settle(&ctx, screen, &palette, "Playback & Crossfade");
        let shortcuts_closed = find_text(&audio_shapes, "Shortcuts").unwrap().center().y;
        assert!(shortcuts_closed < shortcuts_midway && shortcuts_midway < shortcuts_open);
        assert_eq!(h.drawer_state.studio_sub_spring.value, 0.0);
        assert!(!h.drawer_state.studio_sub_spring.step(0.016));

        // Switch -> Equalizer
        let _ = h.click_at(
            &ctx,
            screen,
            &palette,
            find_text(&audio_shapes, "Equalizer").expect("EQ tab").center(),
        );
        assert_eq!(h.drawer_state.active_tab, M3eSettingsTab::Equalizer);
        let eq_shapes = h.settle(&ctx, screen, &palette, "10-Band Equalizer");
        let preset_name = eq::PRESETS[1].0;
        let (eq_out, eq_actions) = h.click_at(
            &ctx,
            screen,
            &palette,
            find_text(&eq_shapes, preset_name)
                .expect("EQ preset chip")
                .center(),
        );
        assert!(eq_out.save_dsp_config && eq_actions.save_dsp_config);
        assert_eq!(h.appearance.audio_dsp.eq_gains, eq::PRESETS[1].1);

        // Reset EQ back to flat
        let eq_shapes2 = h.settle(&ctx, screen, &palette, "Reset");
        let (rst_out, rst_actions) = h.click_at(
            &ctx,
            screen,
            &palette,
            find_text(&eq_shapes2, "Reset")
                .expect("EQ reset button")
                .center(),
        );
        assert!(rst_out.save_dsp_config && rst_actions.save_dsp_config);
        assert_eq!(h.appearance.audio_dsp.eq_gains, [0.0; 10]);

        // Switch -> System
        let _ = h.click_at(
            &ctx,
            screen,
            &palette,
            find_text(&eq_shapes2, "System").expect("System tab").center(),
        );
        assert_eq!(h.drawer_state.active_tab, M3eSettingsTab::System);
        let sys_shapes = h.settle(&ctx, screen, &palette, "TestD3D11Adapter");
        assert!(collect_rendered_text(&sys_shapes).contains("42.5 MB"));

        let (lang_out, _) = h.click_at(
            &ctx,
            screen,
            &palette,
            find_text(&sys_shapes, "English")
                .expect("English language option")
                .center(),
        );
        assert!(lang_out.config_changed);
        assert_eq!(h.appearance.language, AppLanguage::En);

        let (_, cache_actions) = h.click_at(
            &ctx,
            screen,
            &palette,
            find_text(&sys_shapes, "Clear cache")
                .expect("Clear cache button")
                .center(),
        );
        assert!(cache_actions.clear_cache);
        let _ = make_input;
    }

    #[test]
    fn drawer_paints_zero_dark_scrim_and_still_closes_on_outside_click() {
        let ctx = egui::Context::default();
        fonts::configure_vietnamese_fonts(&ctx);
        let palette = generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let mut appearance = AppearanceConfig::default();
        let mut drawer_state = M3eSettingsDrawerState::default();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));
        let make_input = || M3eSettingsInput {
            palette: &palette,
            seed: DEFAULT_M3E_SEED,
            lang: AppLanguage::En,
            is_dark: true,
            edit_mode: false,
            wallpaper_loading: false,
            wallpaper_error: None,
            top_inset: crate::ui::m3e::shell::TOP_BAR_H,
            bottom_inset: 100.0,
            crossfade_ms: 2500,
            crossfade_style: CrossfadeStyle::Smooth,
            instant_pause: false,
        };
        let mut out = M3eSettingsOutput::default();
        let mut full = egui::FullOutput::default();
        for i in 0..30 {
            full = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(i as f64 * 0.016),
                    ..Default::default()
                },
                |ctx| {
                    out = render_m3e_settings_drawer(
                        ctx,
                        true,
                        &mut appearance,
                        &mut drawer_state,
                        make_input(),
                    );
                },
            );
        }
        let scrim_rect = out.scrim_rect.expect("scrim_rect");
        let drawer_rect = out.drawer_rect.expect("drawer_rect");
        let has_scrim_fill = full.shapes.iter().any(|cs| match &cs.shape {
            Shape::Rect(rs) => {
                rs.rect.width() > scrim_rect.width() - 2.0
                    && rs.rect.height() > scrim_rect.height() - 2.0
                    && rs.fill.a() > 0
            }
            _ => false,
        });
        assert!(!has_scrim_fill, "M3E Studio drawer must paint zero dark scrim overlay");

        let click_pos = pos2(drawer_rect.left() - 60.0, scrim_rect.center().y);
        for pressed in [true, false] {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events: vec![
                        egui::Event::PointerMoved(click_pos),
                        egui::Event::PointerButton {
                            pos: click_pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ctx| {
                    out = render_m3e_settings_drawer(
                        ctx,
                        true,
                        &mut appearance,
                        &mut drawer_state,
                        make_input(),
                    );
                },
            );
        }
        assert!(out.close_requested, "outside click must still dismiss drawer");
    }

    #[test]
    fn studio_drawer_controls_fit_the_card_and_clip_in_both_languages() {
        let ctx = egui::Context::default();
        fonts::install_m3e_fonts(&ctx, false, M3eFontPairing::default());
        let palette = generate_palette(DEFAULT_M3E_SEED, M3eColorScheme::Expressive, M3eContrast::Standard, true);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(680.0, 2400.0));
        let mut appearance = AppearanceConfig::default();
        let mut drawer = M3eSettingsDrawerState::default();
        drawer.open_spring.snap(1.0);

        for (lang, labels) in [
            (AppLanguage::En, ["Balanced", "Expressive", "Calm Tonal", "Focus View Background",
                "Mini Player Background", "Listening Stats Decor", "Randomize Backdrop"]),
            (AppLanguage::Vi, ["Cân bằng", "Biểu cảm", "Dịu nhẹ", "Nền Focus View",
                "Nền Mini Player", "Họa tiết Thống kê", "Random Nền"]),
        ] {
            let mut bounds = Rect::NOTHING;
            let mut render = || ctx.run(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ctx| {
                bounds = render_m3e_settings_drawer(ctx, true, &mut appearance, &mut drawer, M3eSettingsInput {
                    palette: &palette,
                    seed: DEFAULT_M3E_SEED,
                    lang,
                    is_dark: true,
                    edit_mode: false,
                    wallpaper_loading: false,
                    wallpaper_error: None,
                    top_inset: 10.0,
                    bottom_inset: 10.0,
                    crossfade_ms: 2500,
                    crossfade_style: CrossfadeStyle::Smooth,
                    instant_pause: false,
                }).drawer_rect.unwrap();
            });
            let _ = render();
            let frame = render();
            let header = frame
                .shapes
                .iter()
                .find_map(|entry| match &entry.shape {
                    Shape::Rect(rect)
                        if rect.corner_radius.nw == DRAWER_OUTER_RADIUS_PX as u8
                            && rect.corner_radius.sw == 0
                            && rect.fill == palette.surface_container_low =>
                    {
                        Some(rect)
                    }
                    _ => None,
                })
                .expect("header uses the drawer surface");
            assert_eq!(header.stroke, Stroke::NONE);
            assert!(
                !frame.shapes.iter().any(|entry| matches!(&entry.shape,
                    Shape::LineSegment { points, .. }
                        if points[0].y == points[1].y
                            && (points[0].y - header.rect.bottom()).abs() <= 1.0
                            && (points[1].x - points[0].x).abs() >= header.rect.width() - 2.0
                )),
                "drawer header must have no hairline divider"
            );

            assert!(!frame.shapes.iter().any(|entry| matches!(&entry.shape,
                Shape::Mesh(mesh) if mesh.vertices.len() == 14 && mesh.indices.len() == 36
                    && mesh.vertices[0].color == palette.surface_container_low
                    && mesh.vertices[12].color == Color32::TRANSPARENT
                    && mesh.vertices[12].pos.y > mesh.vertices[2].pos.y
            )), "Studio must have no top fade at the initial scroll position");
            let strategy_title = tr(lang, "Chiến lược màu Bento", "Bento Color Strategy");
            let strategy_top = frame.shapes.iter().find_map(|entry| match &entry.shape {
                Shape::Text(text) if text.galley.text() == strategy_title => Some(text.pos.y),
                _ => None,
            }).expect("Bento Color Strategy title");
            let mut strategy_centers = Vec::new();
            for label in labels {
                let (text, clip) = frame.shapes.iter().find_map(|entry| match &entry.shape {
                    Shape::Text(text) if text.galley.text() == label && text.pos.y > strategy_top => {
                        Some((text, entry.clip_rect))
                    }
                    _ => None,
                }).unwrap_or_else(|| panic!("missing {lang:?} drawer label {label}"));
                assert!(
                    !text.galley.elided,
                    "drawer truncated {label} at {:?}, clip {clip:?}, rows {:?}", text.pos,
                    text.galley.rows.iter().map(|row| row.text()).collect::<Vec<_>>()
                );
                let ink = text.galley.mesh_bounds.translate(text.pos.to_vec2());
                assert!(clip.expand(0.5).contains_rect(ink), "{label}: {ink:?} exceeds {clip:?}");
                assert!(bounds.shrink2(vec2(DRAWER_SCROLL_SIDE_PAD_PX, 0.0)).contains_rect(ink));
                if strategy_centers.len() < 3 {
                    strategy_centers.push(ink.center());
                }
            }
            assert!(strategy_centers.windows(2).all(|pair| (pair[0].y - pair[1].y).abs() < 3.0 && pair[0].x < pair[1].x));
            assert!(frame.shapes.iter().all(|entry| !matches!(&entry.shape,
                Shape::Rect(rect) if rect.fill == palette.surface_container
                    && rect.rect.center().x > bounds.left() && rect.rect.right() > bounds.right()
            )));
        }
    }

    #[test]
    fn palette_and_scheme_cards_keep_full_bleed_art_and_shared_label_baseline() {
        let ctx = egui::Context::default();
        fonts::install_m3e_fonts(&ctx, false, M3eFontPairing::default());
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            for lang in [AppLanguage::En, AppLanguage::Vi] {
                let palettes = PALETTE_PRESETS.map(|p| m3e_color_preset_label(lang, p));
                let schemes = M3eColorScheme::ALL.map(|s| m3e_scheme_label(lang, s));
                for (labels, palette_card, card_h) in [
                    (palettes.as_slice(), true, 64.0),
                    (schemes.as_slice(), false, 76.0),
                ] {
                    for card_w in [120.0, 148.0, 180.0] {
                        let rect = Rect::from_min_size(Pos2::ZERO, vec2(card_w, card_h));
                        let mut baseline: Option<f32> = None;
                        let mut saw_wrap = false;
                        for &label in labels {
                            let (pos, galley, art) = swatch_label_uniform(&painter, rect, label, palette_card);
                            let row_baseline = pos.y + galley.rows.last().unwrap().glyphs[0].pos.y;
                            let ink = galley.mesh_bounds.translate(pos.to_vec2());
                            assert_eq!(galley.job.sections[0].format.font_id.size, 11.0);
                            assert_eq!(galley.text().replace('\n', " "), label);
                            assert!((ink.left() - 10.0).abs() < 0.01 && rect.contains_rect(ink));
                            assert!((row_baseline - *baseline.get_or_insert(row_baseline)).abs() < 0.01);
                            assert!(galley.rows.len() <= 2 && !galley.elided);
                            if !label.contains(' ') {
                                assert_eq!(galley.rows.len(), 1, "{label}");
                            }
                            assert_eq!(art, rect);
                            assert!((rect.bottom() - row_baseline - 13.0).abs() < 0.01);
                            saw_wrap |= galley.rows.len() == 2;
                        }
                        if card_w == 120.0 {
                            assert!(saw_wrap, "{lang:?}, palette={palette_card}");
                        }
                    }
                }
            }
        });
    }

    #[test]
    fn full_settings_page_paints_no_content_fade_only_the_rail_fade() {
        let ctx = egui::Context::default();
        fonts::configure_vietnamese_fonts(&ctx);
        let palette = generate_palette(DEFAULT_M3E_SEED, M3eColorScheme::Expressive, M3eContrast::Standard, true);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(960.0, 230.0));
        let mut state = M3eSettingsDrawerState::default();
        let mut appearance = AppearanceConfig::default();
        let frame = ctx.run(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                render_m3e_full_settings_view(
                    ui,
                    &mut appearance,
                    &mut state,
                    M3eSettingsInput {
                        palette: &palette,
                        seed: DEFAULT_M3E_SEED,
                        lang: AppLanguage::En,
                        is_dark: true,
                        edit_mode: false,
                        wallpaper_loading: false,
                        wallpaper_error: None,
                        top_inset: 0.0,
                        bottom_inset: 0.0,
                        crossfade_ms: 2000,
                        crossfade_style: CrossfadeStyle::Smooth,
                        instant_pause: false,
                    },
                    None,
                );
            });
        });
        let fades = frame.shapes.iter().filter(|entry| matches!(&entry.shape, Shape::Mesh(mesh)
                if mesh.vertices.len() == 14
                    && mesh.vertices[12].color == Color32::TRANSPARENT
                    && (mesh.vertices[2].pos.y - mesh.vertices[12].pos.y + 4.0 - 24.0).abs() < 0.01
        )).collect::<Vec<_>>();
        // Only the nav rail fade remains; the content pane paints none (Studio drawer is separate).
        assert_eq!(fades.len(), 1);
        for fade in fades {
            assert!(matches!(&fade.shape, Shape::Mesh(mesh)
                if mesh.vertices[0].color == palette.surface_container_low
            ));
        }
    }

    #[test]
    fn studio_drawer_scroll_fade_stays_above_rounded_bottom_left_corner() {
        let ctx = egui::Context::default();
        fonts::install_m3e_fonts(&ctx, false, M3eFontPairing::default());
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 720.0));
        let palette = generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let mut appearance = AppearanceConfig::default();
        let mut drawer_state = M3eSettingsDrawerState::default();
        let mut drawer_rect = Rect::NOTHING;
        let mut last_frame = egui::FullOutput::default();
        for i in 0..80 {
            last_frame = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(i as f64 * 0.016),
                    ..Default::default()
                },
                |ctx| {
                    let out = render_m3e_settings_drawer(
                        ctx,
                        true,
                        &mut appearance,
                        &mut drawer_state,
                        M3eSettingsInput {
                            palette: &palette,
                            seed: DEFAULT_M3E_SEED,
                            lang: AppLanguage::En,
                            is_dark: true,
                            edit_mode: false,
                            wallpaper_loading: false,
                            wallpaper_error: None,
                            top_inset: 52.0,
                            bottom_inset: 96.0,
                            crossfade_ms: 2000,
                            crossfade_style: CrossfadeStyle::Smooth,
                            instant_pause: false,
                        },
                    );
                    drawer_rect = out.drawer_rect.unwrap_or(Rect::NOTHING);
                },
            );
        }
        let bottom_edge = last_frame
            .shapes
            .iter()
            .find_map(|cs| match &cs.shape {
                Shape::Mesh(mesh)
                    if mesh.vertices.len() == 14
                        && mesh.vertices[0].color == palette.surface_container_low
                        && mesh.vertices[12].color == Color32::TRANSPARENT
                        && mesh.vertices[2].pos.y > mesh.vertices[12].pos.y =>
                {
                    Some((mesh.vertices[2].pos, mesh.vertices[12].pos))
                }
                _ => None,
            })
            .expect("overflowing Studio drawer paints a bottom fade");
        let (edge, end) = bottom_edge;
        let edge = edge + vec2(0.0, 4.0);
        assert!((edge.y - end.y - STUDIO_EDGE_FADE_H).abs() < 0.01);
        let corner_center = drawer_rect.left_bottom() + vec2(26.0, -26.0);
        assert!(edge.distance(corner_center) < 26.0, "bottom fade enters the rounded corner");
        assert!(drawer_rect.bottom() - edge.y <= f32::from(DRAWER_CORNER_CLEARANCE) + 0.5);
    }

    #[test]
    fn shortcuts_tab_records_rebinds_swaps_and_resets_defaults() {
        let ctx = egui::Context::default();
        fonts::install_m3e_fonts(&ctx, false, M3eFontPairing::default());
        let palette = generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 900.0));
        let mut appearance = AppearanceConfig::default();
        let mut drawer_state = M3eSettingsDrawerState {
            active_tab: M3eSettingsTab::Shortcuts,
            recording_hotkey: Some(bong::config::HotkeyAction::ToggleM3eStudio),
            ..Default::default()
        };
        let mut changed = false;
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                events: vec![egui::Event::Key {
                    key: egui::Key::V,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let out = render_m3e_full_settings_view(
                        ui,
                        &mut appearance,
                        &mut drawer_state,
                        M3eSettingsInput {
                            palette: &palette,
                            seed: DEFAULT_M3E_SEED,
                            lang: AppLanguage::En,
                            is_dark: true,
                            edit_mode: false,
                            wallpaper_loading: false,
                            wallpaper_error: None,
                            top_inset: 52.0,
                            bottom_inset: 96.0,
                            crossfade_ms: 2000,
                            crossfade_style: CrossfadeStyle::Smooth,
                            instant_pause: false,
                        },
                        None,
                    );
                    changed = out.config_changed;
                });
            },
        );
        assert!(changed);
        assert!(drawer_state.recording_hotkey.is_none());
        assert_eq!(
            appearance.m3e.hotkeys.binding_for(bong::config::HotkeyAction::ToggleM3eStudio),
            bong::config::HotkeyBinding::plain("V")
        );
        assert_eq!(
            appearance.m3e.hotkeys.binding_for(bong::config::HotkeyAction::JumpToVibe),
            bong::config::HotkeyBinding::plain("E")
        );
    }

    #[test]
    fn color_scheme_uses_two_columns_below_440_and_breakpoint_flip_resets_scroll() {
        let palette = generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let run_scheme = |width: f32| -> usize {
            let ctx = egui::Context::default();
            fonts::configure_vietnamese_fonts(&ctx);
            let mut appearance = AppearanceConfig::default();
            let mut state = M3eSettingsDrawerState::default();
            let mut out = M3eSettingsOutput::default();
            let screen = Rect::from_min_size(Pos2::ZERO, vec2(width + 48.0, 900.0));
            let frame = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        ui.set_max_width(width);
                        render_group_color_scheme(
                            ui,
                            &mut appearance,
                            &mut state,
                            &M3eSettingsInput {
                                palette: &palette,
                                seed: DEFAULT_M3E_SEED,
                                lang: AppLanguage::En,
                                is_dark: true,
                                edit_mode: false,
                                wallpaper_loading: false,
                                wallpaper_error: None,
                                top_inset: 0.0,
                                bottom_inset: 0.0,
                                crossfade_ms: 0,
                                crossfade_style: CrossfadeStyle::Smooth,
                                instant_pause: false,
                            },
                            &mut out,
                        );
                    });
                },
            );
            let mut first_row_y: Option<f32> = None;
            let mut cols = 0usize;
            for entry in &frame.shapes {
                if let Shape::Rect(rs) = &entry.shape {
                    if rs.corner_radius == CornerRadius::same(20)
                        && rs.fill != Color32::TRANSPARENT
                        && rs.rect.height() >= 70.0
                        && rs.rect.height() <= 96.0
                    {
                        let y = first_row_y.get_or_insert(rs.rect.top());
                        if (rs.rect.top() - *y).abs() < 2.0 {
                            cols += 1;
                        }
                    }
                }
            }
            cols
        };
        assert_eq!(run_scheme(420.0), 2, "avail_w < 440 must render 2 scheme columns");
        assert_eq!(run_scheme(480.0), 3, "avail_w >= 440 must render 3 scheme columns");

        // Breakpoint flip across 640.0 must reset scroll offset on bong_m3e_full_settings_scroll.
        let ctx = egui::Context::default();
        fonts::configure_vietnamese_fonts(&ctx);
        let mut appearance = AppearanceConfig::default();
        let mut state = M3eSettingsDrawerState::default();
        let mut run_full =
            |state: &mut M3eSettingsDrawerState, width: f32, time: f64| -> M3eSettingsOutput {
                let mut out = M3eSettingsOutput::default();
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 400.0))),
                        time: Some(time),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            out = render_m3e_full_settings_view(
                                ui,
                                &mut appearance,
                                state,
                                M3eSettingsInput {
                                    palette: &palette,
                                    seed: DEFAULT_M3E_SEED,
                                    lang: AppLanguage::En,
                                    is_dark: true,
                                    edit_mode: false,
                                    wallpaper_loading: false,
                                    wallpaper_error: None,
                                    top_inset: 0.0,
                                    bottom_inset: 0.0,
                                    crossfade_ms: 0,
                                    crossfade_style: CrossfadeStyle::Smooth,
                                    instant_pause: false,
                                },
                                None,
                            );
                        });
                    },
                );
                out
            };
        let _ = run_full(&mut state, 900.0, 0.016);
        assert_eq!(state.last_desktop_rail, Some(true));
        // Flip below 640 -> must reset scroll offset to 0.0.
        let out_flip = run_full(&mut state, 600.0, 0.032);
        assert_eq!(state.last_desktop_rail, Some(false));
        assert_eq!(out_flip.scroll_offset_y, 0.0);
    }

    #[test]
    fn studio_accordion_steps_once_on_close_click_in_either_tab_order() {
        let palette = generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let studio = (M3eSettingsTab::Studio, "M3E Studio", IconKey::Tune);
        let audio = (M3eSettingsTab::Audio, "Audio", IconKey::MusicNote);
        for tabs in [[audio, studio], [studio, audio]] {
            let ctx = egui::Context::default();
            fonts::configure_vietnamese_fonts(&ctx);
            let mut state = M3eSettingsDrawerState::default();
            let mut dt = 0.0;
            let mut frame = |state: &mut M3eSettingsDrawerState, events| {
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(320.0, 640.0))),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        if ctx.output(|out| out.num_completed_passes == 0) {
                            dt = super::super::motion::frame_animation_dt(ctx);
                        }
                        egui::CentralPanel::default().show(ctx, |ui| {
                            render_settings_nav_rail(
                                ui, state, &palette, true, &tabs, StudioModule::options(AppLanguage::En),
                            );
                        });
                    },
                );
                dt
            };
            frame(&mut state, Vec::new());
            let audio_pos = ctx
                .read_response(settings_nav_widget_id(SettingsNavId::Tab(M3eSettingsTab::Audio)))
                .expect("Audio rail button")
                .rect
                .center();
            let button = |pressed| egui::Event::PointerButton {
                pos: audio_pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            frame(&mut state, vec![egui::Event::PointerMoved(audio_pos), button(true)]);
            // Closing can interrupt an opening spring that has not yet settled.
            state.studio_sub_spring.value = 0.95;
            let mut expected = state.studio_sub_spring;
            let dt = frame(&mut state, vec![button(false)]);
            expected.set_target(0.0);
            assert!(dt > 0.0 && expected.step(dt));
            assert_eq!(state.active_tab, M3eSettingsTab::Audio);
            assert_eq!(state.studio_sub_spring, expected);
        }
    }

    #[test]
    fn studio_accordion_close_has_no_disable_alpha_drop_no_gap_snap_and_settles_idle() {
        let find_label_pos = |shapes: &[egui::epaint::ClippedShape], label: &str| -> Option<Pos2> {
            shapes.iter().find_map(|entry| match &entry.shape {
                Shape::Text(text) if text.galley.text() == label => Some(text.pos),
                _ => None,
            })
        };

        for is_dark in [true, false] {
            let palette = generate_palette(
                DEFAULT_M3E_SEED,
                M3eColorScheme::Expressive,
                M3eContrast::Standard,
                is_dark,
            );
            let ctx = egui::Context::default();
            fonts::configure_vietnamese_fonts(&ctx);
            let mut appearance = AppearanceConfig::default();
            let mut state = M3eSettingsDrawerState::default();
            let screen = Rect::from_min_size(Pos2::ZERO, vec2(960.0, 720.0));
            let expected_group_bg = if is_dark {
                palette.surface_container
            } else {
                palette.surface_container_highest
            };

            let mut step = |state: &mut M3eSettingsDrawerState,
                            t_sec: f64,
                            events: Vec<egui::Event>|
             -> (egui::FullOutput, M3eSettingsOutput) {
                let mut out = M3eSettingsOutput::default();
                let frame = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        time: Some(t_sec),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            out = render_m3e_full_settings_view(
                                ui,
                                &mut appearance,
                                state,
                                M3eSettingsInput {
                                    palette: &palette,
                                    seed: DEFAULT_M3E_SEED,
                                    lang: AppLanguage::En,
                                    is_dark,
                                    edit_mode: false,
                                    wallpaper_loading: false,
                                    wallpaper_error: None,
                                    top_inset: 0.0,
                                    bottom_inset: 0.0,
                                    crossfade_ms: 0,
                                    crossfade_style: CrossfadeStyle::Smooth,
                                    instant_pause: false,
                                },
                                None,
                            );
                        });
                    },
                );
                (frame, out)
            };

            let (open_frame, _) = step(&mut state, 0.016, Vec::new());
            // Tonal container uses CornerRadius(14) and expected surface fill; zero 2px outline_variant guide bar.
            assert!(
                open_frame.shapes.iter().any(|entry| match &entry.shape {
                    Shape::Rect(rs) => {
                        rs.corner_radius == CornerRadius::same(14) && rs.fill == expected_group_bg
                    }
                    _ => false,
                }),
                "missing nested M3E tonal container for is_dark={is_dark}"
            );
            assert!(
                !open_frame.shapes.iter().any(|entry| match &entry.shape {
                    Shape::Rect(rs) => rs.fill == palette.outline_variant && rs.rect.width() <= 3.0,
                    _ => false,
                }),
                "2px outline_variant guide bar must be removed"
            );

            // Click Audio tab -> starts closing on the exact click frame with zero 1-frame lag.
            let audio_pt = find_label_pos(&open_frame.shapes, "Audio").expect("Audio label") + vec2(10.0, 6.0);
            let _ = step(
                &mut state,
                0.032,
                vec![
                    egui::Event::PointerMoved(audio_pt),
                    egui::Event::PointerButton {
                        pos: audio_pt,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            let (_, click_out) = step(
                &mut state,
                0.048,
                vec![
                    egui::Event::PointerMoved(audio_pt),
                    egui::Event::PointerButton {
                        pos: audio_pt,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            assert_eq!(state.active_tab, M3eSettingsTab::Audio);
            assert!(click_out.needs_repaint);
            assert!(
                state.studio_sub_spring.value < 1.0,
                "closing must begin on exact click frame without 1-frame lag"
            );

            // Next frame: no child.disable() ~50% alpha flash on active submodule pill.
            let (frame1, _) = step(&mut state, 0.064, Vec::new());
            let t1 = state.studio_sub_spring.value;
            assert!(t1 > 0.7 && t1 < 1.0, "expected high-alpha early close frame, got {t1}");
            let sub_pill_alpha = frame1
                .shapes
                .iter()
                .find_map(|entry| match &entry.shape {
                    Shape::Rect(rs)
                        if (rs.rect.height() - 30.0).abs() < 0.5
                            && rs.rect.left() < 196.0
                            && rs.fill.a() > 0 =>
                    {
                        Some(rs.fill.a())
                    }
                    _ => None,
                })
                .expect("closing active submodule pill");
            let expected_min_alpha = (t1 * 255.0 * 0.80) as u8;
            assert!(
                sub_pill_alpha >= expected_min_alpha,
                "submodule alpha {sub_pill_alpha} dropped below expected {expected_min_alpha} (t={t1}); child.disable() must not double-dim"
            );

            // Near t -> 0.0: Audio label moves continuously with zero 4px snap pop.
            state.studio_sub_spring.snap(0.02);
            state.studio_sub_spring.set_target(0.0);
            let (near_zero_frame, _) = step(&mut state, 0.10, Vec::new());
            let audio_near_zero_y = find_label_pos(&near_zero_frame.shapes, "Audio").unwrap().y;
            state.studio_sub_spring.snap(0.0);
            let (zero_frame, zero_out) = step(&mut state, 0.116, Vec::new());
            let audio_zero_y = find_label_pos(&zero_frame.shapes, "Audio").unwrap().y;
            let snap_delta = (audio_near_zero_y - audio_zero_y).abs();
            assert!(
                snap_delta < 3.5,
                "expected smooth gap collapse near t=0 without 4px snap, got delta={snap_delta}"
            );
            assert!(!zero_out.needs_repaint, "settled accordion must request 0 repaint");
        }
    }

    #[test]
    fn settings_drawer_ignores_escape_while_hotkey_recording() {
        let ctx = egui::Context::default();
        fonts::configure_vietnamese_fonts(&ctx);
        let palette = generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let mut appearance = AppearanceConfig::default();
        let mut state = M3eSettingsDrawerState {
            recording_hotkey: Some(bong::config::HotkeyAction::ToggleM3eStudio),
            ..Default::default()
        };
        let mut out = M3eSettingsOutput::default();
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 720.0))),
                events: vec![egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ctx| {
                out = render_m3e_settings_drawer(
                    ctx,
                    true,
                    &mut appearance,
                    &mut state,
                    M3eSettingsInput {
                        palette: &palette,
                        seed: DEFAULT_M3E_SEED,
                        lang: AppLanguage::En,
                        is_dark: true,
                        edit_mode: false,
                        wallpaper_loading: false,
                        wallpaper_error: None,
                        top_inset: 52.0,
                        bottom_inset: 96.0,
                        crossfade_ms: 0,
                        crossfade_style: CrossfadeStyle::Smooth,
                        instant_pause: false,
                    },
                );
            },
        );
        assert!(
            !out.close_requested,
            "Escape during hotkey recording must never close the Settings drawer"
        );
    }
}
