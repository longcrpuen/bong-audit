//! Material 3 Expressive (M3E) V8 Now Playing / Bento stage (Wave UI-1e).
//!
//! - Balanced 2-column stage (`~1.12fr : 0.96fr`, `20 px` gap)
//! - Frameless center-locked rotating & continuously morphing Living Album Disc (zero rectangular box)
//! - Compact Player Card with inline monospace codec chip (zero `Audio Telemetry` card)
//! - `Gần đây & Gợi ý` tonal card with 4 hover-morphing M3E shape tiles
//! - Spring-segmented `Tiếp theo (N)` / `Đã thích (N)` queue card
//! - `Sửa & Ghim` Edit Mode with `2 px` dashed `tertiary` outlines, drag-swap, and pin/hide controls

use std::collections::HashSet;
use std::f32::consts::TAU;

use bong::audio::AudioState;
use bong::config::{
    AppLanguage, AudioDspConfig, DEFAULT_M3E_BENTO_PRESET, M3E_CARD_RADIUS_MAX,
    M3E_CARD_RADIUS_MIN, M3E_GRID_MAX_H, M3eConfig, M3eWidgetPlacement,
};
use bong::models::{CrossfadeStyle, PlayHistoryEntry, RepeatMode, StreamProtocol, Track};
use egui::{
    Align, Color32, CornerRadius, CursorIcon, FontFamily, FontId, Layout, Margin, Pos2, Rect,
    Response, RichText, Sense, Stroke, Ui, UiBuilder, Vec2, pos2, vec2,
};

use crate::ui::artwork::ArtworkCache;
use crate::ui::classic::vector::{IconKey, paint_icon};
use crate::ui::classic::widgets::show_vertical_scroll;
use crate::ui::color::unorm_tint;
use crate::ui::fonts::{bold, m3e_body, m3e_display, m3e_medium, m3e_semibold, medium, regular, semibold};
use crate::ui::i18n::{M3eTextKey, m3e_text, tr};
use crate::ui::m3e::color::M3ePalette;
use crate::ui::m3e::controls::{
    SeekbarSpringState, SegmentedControlState, SquircleToggleState, TransportGroupState,
    m3e_buffer_loader, m3e_codec_chip, m3e_expressive_seekbar, m3e_pill_action_button,
    m3e_pill_volume_slider, m3e_segmented_control, m3e_squircle_icon_button,
    m3e_transport_button_group,
};
use crate::ui::m3e::motion::{FAST_EFFECTS, Spring1D, SpringSpec};
use crate::ui::m3e::shapes::{
    HoverMorphTileState, M3eShapeKind, PLAYING_DISC_MORPH_SHAPES, ShapePolygon, morph_shapes,
    paint_dashed_rect_stroke, paint_hover_morph_tile, paint_morphed_artwork, paint_shape_shadow,
    rotate_polygon,
};
use crate::ui::state::{
    DownloadsUiState, HomeFeedState, PlayerBarActions, TrackDownloadStatus, ViewsActions,
    format_duration_ms,
};

pub const BENTO_COLS: u8 = 12;
pub const BENTO_GUTTER: f32 = 20.0;

pub const WIDGET_HERO_ART: &str = "hero_art";
pub const WIDGET_PLAYER_CONTROLS: &str = "player_controls";
pub const WIDGET_UP_NEXT: &str = "up_next";
pub const WIDGET_QUICK_PICKS: &str = "quick_picks";
pub const ALL_WIDGET_IDS: [&str; 4] = [
    WIDGET_HERO_ART,
    WIDGET_PLAYER_CONTROLS,
    WIDGET_QUICK_PICKS,
    WIDGET_UP_NEXT,
];

const MAX_BENTO_ROW: u8 = 24;
const QUICK_PICKS_LIMIT: usize = 8;
const DISC_MORPH_CYCLE_SECS: f32 = 4.0;
const DISC_ROTATE_DEG_PER_SEC: f32 = 9.0;
const RECENT_HOVER_SHAPES: [M3eShapeKind; 4] = [
    M3eShapeKind::Cookie9,
    M3eShapeKind::Flower,
    M3eShapeKind::SoftBurst,
    M3eShapeKind::Clover8,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WidgetBounds {
    pub min_w: u8,
    pub min_h: u8,
    pub max_w: u8,
    pub max_h: u8,
}

pub fn widget_bounds(id: &str) -> WidgetBounds {
    match id {
        WIDGET_HERO_ART => WidgetBounds {
            min_w: 3,
            min_h: 2,
            max_w: 12,
            max_h: 8,
        },
        WIDGET_PLAYER_CONTROLS => WidgetBounds {
            min_w: 4,
            min_h: 2,
            max_w: 12,
            max_h: 4,
        },
        WIDGET_UP_NEXT | WIDGET_QUICK_PICKS => WidgetBounds {
            min_w: 3,
            min_h: 2,
            max_w: 12,
            max_h: 8,
        },
        _ => WidgetBounds {
            min_w: 2,
            min_h: 1,
            max_w: 12,
            max_h: 8,
        },
    }
}

fn placement(id: &str, col: u8, row: u8, w: u8, h: u8) -> M3eWidgetPlacement {
    M3eWidgetPlacement {
        id: id.to_string(),
        col,
        row,
        w,
        h,
    }
}

fn canonical_preset_id(preset_id: &str) -> &'static str {
    match preset_id.trim().to_ascii_lowercase().as_str() {
        "editorial_split" => "editorial_split",
        "minimal_zen" => "minimal_zen",
        _ => "center_stage",
    }
}

pub fn preset_widgets(preset_id: &str) -> Vec<M3eWidgetPlacement> {
    match canonical_preset_id(preset_id) {
        "editorial_split" => vec![
            placement(WIDGET_HERO_ART, 0, 0, 6, 4),
            placement(WIDGET_PLAYER_CONTROLS, 0, 4, 6, 2),
            placement(WIDGET_UP_NEXT, 6, 0, 6, 6),
        ],
        "minimal_zen" => vec![
            placement(WIDGET_HERO_ART, 3, 0, 6, 4),
            placement(WIDGET_PLAYER_CONTROLS, 2, 4, 8, 2),
        ],
        _ => vec![
            placement(WIDGET_HERO_ART, 0, 0, 6, 3),
            placement(WIDGET_PLAYER_CONTROLS, 0, 3, 6, 3),
            placement(WIDGET_QUICK_PICKS, 6, 0, 6, 2),
            placement(WIDGET_UP_NEXT, 6, 2, 6, 4),
        ],
    }
}

pub fn clamp_placement(p: &M3eWidgetPlacement) -> M3eWidgetPlacement {
    let bounds = widget_bounds(&p.id);
    let min_w = bounds.min_w.clamp(1, BENTO_COLS);
    let max_w = bounds.max_w.clamp(min_w, BENTO_COLS);
    let w = p.w.clamp(min_w, max_w);
    let col = p.col.min(BENTO_COLS - w);

    let min_h = bounds.min_h.clamp(1, M3E_GRID_MAX_H);
    let max_h = bounds.max_h.clamp(min_h, M3E_GRID_MAX_H);
    let h = p.h.clamp(min_h, max_h);
    let row = p.row.min(MAX_BENTO_ROW);

    M3eWidgetPlacement {
        id: p.id.clone(),
        col,
        row,
        w,
        h,
    }
}

pub fn ensure_valid_widgets(config: &mut M3eConfig) {
    if config.bento_preset.trim().is_empty() {
        config.bento_preset = DEFAULT_M3E_BENTO_PRESET.to_string();
    }
    let mut seen = HashSet::new();
    let mut valid = Vec::with_capacity(config.bento_widgets.len());
    for w in &config.bento_widgets {
        if ALL_WIDGET_IDS.contains(&w.id.as_str()) && seen.insert(w.id.clone()) {
            valid.push(clamp_placement(w));
        }
    }
    if valid.is_empty() {
        valid = preset_widgets(&config.bento_preset);
    }
    config.bento_widgets = valid;
}

pub fn move_widget_clamped(p: &M3eWidgetPlacement, d_col: i32, d_row: i32) -> M3eWidgetPlacement {
    let base = clamp_placement(p);
    let max_col = i32::from(BENTO_COLS.saturating_sub(base.w));
    let new_col = i32::from(base.col)
        .saturating_add(d_col)
        .clamp(0, max_col) as u8;
    let new_row = i32::from(base.row)
        .saturating_add(d_row)
        .clamp(0, i32::from(MAX_BENTO_ROW)) as u8;
    M3eWidgetPlacement {
        id: base.id,
        col: new_col,
        row: new_row,
        w: base.w,
        h: base.h,
    }
}

pub fn resize_widget_clamped(p: &M3eWidgetPlacement, d_w: i32, d_h: i32) -> M3eWidgetPlacement {
    let base = clamp_placement(p);
    let bounds = widget_bounds(&base.id);
    let min_w = bounds.min_w.clamp(1, BENTO_COLS);
    let avail_w = BENTO_COLS.saturating_sub(base.col).max(min_w);
    let max_w = bounds.max_w.clamp(min_w, BENTO_COLS).min(avail_w).max(min_w);
    let new_w = i32::from(base.w)
        .saturating_add(d_w)
        .clamp(i32::from(min_w), i32::from(max_w)) as u8;

    let min_h = bounds.min_h.clamp(1, M3E_GRID_MAX_H);
    let max_h = bounds.max_h.clamp(min_h, M3E_GRID_MAX_H);
    let new_h = i32::from(base.h)
        .saturating_add(d_h)
        .clamp(i32::from(min_h), i32::from(max_h)) as u8;

    M3eWidgetPlacement {
        id: base.id,
        col: base.col,
        row: base.row,
        w: new_w,
        h: new_h,
    }
}

pub fn remove_widget(widgets: &mut Vec<M3eWidgetPlacement>, id: &str) -> bool {
    let before = widgets.len();
    widgets.retain(|w| w.id != id);
    widgets.len() != before
}

fn placements_overlap(a: &M3eWidgetPlacement, b: &M3eWidgetPlacement) -> bool {
    let ax2 = a.col.saturating_add(a.w);
    let ay2 = a.row.saturating_add(a.h);
    let bx2 = b.col.saturating_add(b.w);
    let by2 = b.row.saturating_add(b.h);
    a.col < bx2 && ax2 > b.col && a.row < by2 && ay2 > b.row
}

pub fn add_widget_from_catalog(widgets: &mut Vec<M3eWidgetPlacement>, id: &str) -> bool {
    if !ALL_WIDGET_IDS.contains(&id) || widgets.iter().any(|w| w.id == id) {
        return false;
    }

    let default_slot = preset_widgets("center_stage")
        .into_iter()
        .find(|w| w.id == id)
        .map(|w| clamp_placement(&w))
        .unwrap_or_else(|| clamp_placement(&placement(id, 0, 0, 3, 2)));

    if !widgets.iter().any(|w| placements_overlap(w, &default_slot)) {
        widgets.push(default_slot);
        return true;
    }

    let max_bottom = widgets
        .iter()
        .map(|w| w.row.saturating_add(w.h))
        .max()
        .unwrap_or(0)
        .min(MAX_BENTO_ROW);
    let max_col = BENTO_COLS.saturating_sub(default_slot.w);

    for row in 0..=max_bottom {
        for col in 0..=max_col {
            let candidate = clamp_placement(&placement(id, col, row, default_slot.w, default_slot.h));
            if !widgets.iter().any(|w| placements_overlap(w, &candidate)) {
                widgets.push(candidate);
                return true;
            }
        }
    }

    widgets.push(clamp_placement(&placement(
        id,
        0,
        max_bottom,
        default_slot.w,
        default_slot.h,
    )));
    true
}

pub fn reset_layout_to_preset(config: &mut M3eConfig, preset_id: &str) {
    let canonical = canonical_preset_id(preset_id);
    config.bento_preset = canonical.to_string();
    config.bento_widgets = preset_widgets(canonical);
    config.show_recent_widget = canonical == "center_stage";
    config.show_queue_widget = canonical != "minimal_zen";
    config.swap_columns = false;
    config.right_column_reversed = false;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum QueueTab {
    #[default]
    UpNext,
    Liked,
}

#[derive(Debug, Clone)]
enum EditDrag {
    ColumnSwap { accum_x: f32 },
    RightSwap { accum_y: f32 },
}

pub struct BentoState {
    pub edit_mode: bool,
    synced_once: bool,
    hero_morph_spring: Spring1D,
    hero_from_poly: ShapePolygon,
    hero_to_poly: ShapePolygon,
    hero_target_kind: Option<M3eShapeKind>,
    hero_last_track_id: Option<u64>,
    hero_rotation_rad: f32,
    disc_cycle_elapsed: f32,
    disc_cycle_index: usize,
    transport_group: TransportGroupState,
    like_btn: SquircleToggleState,
    shuffle_btn: SquircleToggleState,
    seekbar: SeekbarSpringState,
    recent_tiles: [HoverMorphTileState; 4],
    queue_tab: QueueTab,
    queue_seg: SegmentedControlState,
    up_next_flash: Spring1D,
    edit_drag: Option<EditDrag>,
}

impl Default for BentoState {
    fn default() -> Self {
        let circle = *M3eShapeKind::Circle.polygon();
        Self {
            edit_mode: false,
            synced_once: false,
            hero_morph_spring: Spring1D::new(1.0, SpringSpec::default()),
            hero_from_poly: circle,
            hero_to_poly: circle,
            hero_target_kind: None,
            hero_last_track_id: None,
            hero_rotation_rad: 0.0,
            disc_cycle_elapsed: 0.0,
            disc_cycle_index: 0,
            transport_group: TransportGroupState::default(),
            like_btn: SquircleToggleState::default(),
            shuffle_btn: SquircleToggleState::default(),
            seekbar: SeekbarSpringState::default(),
            recent_tiles: [HoverMorphTileState::default(); 4],
            queue_tab: QueueTab::UpNext,
            queue_seg: SegmentedControlState::default(),
            up_next_flash: Spring1D::new(0.0, FAST_EFFECTS),
            edit_drag: None,
        }
    }
}

pub struct BentoRenderInput<'a> {
    pub audio: &'a AudioState,
    pub dsp: &'a AudioDspConfig,
    pub liked_ids: &'a HashSet<u64>,
    pub liked_tracks: &'a [Track],
    pub history: &'a [PlayHistoryEntry],
    pub home_feed: &'a HomeFeedState,
    pub downloads: &'a DownloadsUiState,
    pub artwork: &'a mut ArtworkCache,
    pub palette: &'a M3ePalette,
    pub lang: AppLanguage,
    pub is_dark: bool,
    pub arrive_active: bool,
}

#[derive(Default)]
pub struct BentoRenderOutput {
    pub player_actions: PlayerBarActions,
    pub view_actions: ViewsActions,
    pub config_changed: bool,
    pub needs_repaint: bool,
    pub playing_motion_active: bool,
}

#[inline]
fn has_m3e_fonts(ctx: &egui::Context) -> bool {
    ctx.fonts(|f| {
        f.families()
            .iter()
            .any(|fam| *fam == FontFamily::Name("m3e_display".into()))
    })
}

#[inline]
fn has_custom_fonts(ctx: &egui::Context) -> bool {
    ctx.fonts(|f| {
        f.families()
            .iter()
            .any(|fam| *fam == FontFamily::Name("semibold".into()))
    })
}

#[inline]
fn font_display(ctx: &egui::Context, size: f32) -> FontId {
    if has_m3e_fonts(ctx) {
        m3e_display(size)
    } else if has_custom_fonts(ctx) {
        bold(size)
    } else {
        FontId::new(size, FontFamily::Proportional)
    }
}

#[inline]
fn font_semibold(ctx: &egui::Context, size: f32) -> FontId {
    if has_m3e_fonts(ctx) {
        m3e_semibold(size)
    } else if has_custom_fonts(ctx) {
        semibold(size)
    } else {
        FontId::new(size, FontFamily::Proportional)
    }
}

#[inline]
fn font_medium(ctx: &egui::Context, size: f32) -> FontId {
    if has_m3e_fonts(ctx) {
        m3e_medium(size)
    } else if has_custom_fonts(ctx) {
        medium(size)
    } else {
        FontId::new(size, FontFamily::Proportional)
    }
}

#[inline]
fn font_regular(ctx: &egui::Context, size: f32) -> FontId {
    if has_m3e_fonts(ctx) {
        m3e_body(size)
    } else if has_custom_fonts(ctx) {
        regular(size)
    } else {
        FontId::new(size, FontFamily::Proportional)
    }
}

#[inline]
fn card_corner_radius(config: &M3eConfig) -> CornerRadius {
    let r = if config.card_radius_px.is_finite() {
        config
            .card_radius_px
            .clamp(M3E_CARD_RADIUS_MIN, M3E_CARD_RADIUS_MAX)
    } else {
        28.0
    };
    CornerRadius::same(r.round() as u8)
}

pub fn render_bento_canvas(
    ui: &mut Ui,
    config: &mut M3eConfig,
    bento: &mut BentoState,
    mut input: BentoRenderInput<'_>,
) -> BentoRenderOutput {
    let _ = (input.is_dark, input.dsp);
    let mut out = BentoRenderOutput::default();

    let dt = ui.input(|i| i.stable_dt);
    if bento.up_next_flash.step(dt) {
        out.needs_repaint = true;
    }
    if !bento.edit_mode {
        bento.edit_drag = None;
    }

    egui::Frame::new()
        .inner_margin(Margin::symmetric(24, 12))
        .show(ui, |ui| {
            let palette = input.palette;
            let lang = input.lang;

            if bento.edit_mode {
                render_edit_banner(ui, config, bento, palette, lang, &mut out);
                ui.add_space(10.0);
            }

            let stage_rect = ui.available_rect_before_wrap();
            let show_right = config.show_recent_widget || config.show_queue_widget;
            let card_r = card_corner_radius(config);

            let arrive_since = if input.arrive_active {
                crate::ui::arrive::group(ui, ("m3e_v8_now_playing", config.swap_columns))
            } else {
                None
            };

            if !show_right {
                // Centered single-column stage when both optional right-column cards are hidden.
                let center_w = stage_rect.width().clamp(280.0, 620.0);
                let center_rect = Rect::from_center_size(
                    stage_rect.center(),
                    vec2(center_w, stage_rect.height().max(260.0)),
                );
                ui.scope_builder(
                    UiBuilder::new()
                        .id_salt("m3e_np_centered_col")
                        .max_rect(center_rect),
                    |ui| {
                        render_left_disc_and_player(
                            ui,
                            config,
                            bento,
                            &mut input,
                            card_r,
                            arrive_since,
                            &mut out,
                        );
                    },
                );
                return;
            }

            // Balanced 2-column stage (~1.12fr : 0.96fr, 20 px gap).
            let gap = BENTO_GUTTER;
            let avail_w = (stage_rect.width() - gap).max(320.0);
            let total_fr = 1.12_f32 + 0.96_f32;
            let player_col_w = (avail_w * (1.12 / total_fr)).max(220.0);
            let right_col_w = (avail_w - player_col_w).max(200.0);

            let (left_rect, right_rect) = if !config.swap_columns {
                (
                    Rect::from_min_size(
                        stage_rect.min,
                        vec2(player_col_w, stage_rect.height().max(260.0)),
                    ),
                    Rect::from_min_size(
                        pos2(stage_rect.left() + player_col_w + gap, stage_rect.top()),
                        vec2(right_col_w, stage_rect.height().max(260.0)),
                    ),
                )
            } else {
                (
                    Rect::from_min_size(
                        pos2(stage_rect.left() + right_col_w + gap, stage_rect.top()),
                        vec2(player_col_w, stage_rect.height().max(260.0)),
                    ),
                    Rect::from_min_size(
                        stage_rect.min,
                        vec2(right_col_w, stage_rect.height().max(260.0)),
                    ),
                )
            };

            let _ = ui.allocate_rect(stage_rect, Sense::hover());

            ui.scope_builder(
                UiBuilder::new()
                    .id_salt("m3e_np_primary_col")
                    .max_rect(left_rect),
                |ui| {
                    ui.set_clip_rect(left_rect.intersect(ui.clip_rect()));
                    render_left_disc_and_player(
                        ui,
                        config,
                        bento,
                        &mut input,
                        card_r,
                        arrive_since,
                        &mut out,
                    );
                },
            );

            ui.scope_builder(
                UiBuilder::new()
                    .id_salt("m3e_np_secondary_col")
                    .max_rect(right_rect),
                |ui| {
                    ui.set_clip_rect(right_rect.intersect(ui.clip_rect()));
                    render_right_discovery_and_queue(
                        ui,
                        config,
                        bento,
                        &mut input,
                        card_r,
                        arrive_since,
                        &mut out,
                    );
                },
            );
        });

    out
}

fn render_edit_banner(
    ui: &mut Ui,
    config: &mut M3eConfig,
    bento: &mut BentoState,
    palette: &M3ePalette,
    lang: AppLanguage,
    out: &mut BentoRenderOutput,
) {
    egui::Frame::new()
        .fill(unorm_tint(palette.surface_container_low, 0.90))
        .corner_radius(CornerRadius::same(18))
        .inner_margin(Margin::symmetric(14, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                ui.label(
                    RichText::new(m3e_text(lang, M3eTextKey::EditAndPin))
                        .font(font_semibold(ui.ctx(), 13.0))
                        .color(palette.tertiary),
                );
                if !config.show_recent_widget {
                    let lbl = format!("+ {}", m3e_text(lang, M3eTextKey::RecentAndRecommended));
                    if m3e_pill_action_button(
                        ui,
                        &lbl,
                        false,
                        palette.tertiary,
                        palette.on_tertiary,
                        palette.primary_container,
                        palette.on_primary_container,
                        30.0,
                    )
                    .clicked()
                    {
                        config.show_recent_widget = true;
                        out.config_changed = true;
                    }
                }
                if !config.show_queue_widget {
                    let lbl = format!("+ {}", m3e_text(lang, M3eTextKey::WidgetUpNext));
                    if m3e_pill_action_button(
                        ui,
                        &lbl,
                        false,
                        palette.tertiary,
                        palette.on_tertiary,
                        palette.secondary_container,
                        palette.on_secondary_container,
                        30.0,
                    )
                    .clicked()
                    {
                        config.show_queue_widget = true;
                        out.config_changed = true;
                    }
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if m3e_pill_action_button(
                        ui,
                        m3e_text(lang, M3eTextKey::Done),
                        true,
                        palette.tertiary,
                        palette.on_tertiary,
                        palette.surface_container_high,
                        palette.on_surface,
                        30.0,
                    )
                    .clicked()
                    {
                        bento.edit_mode = false;
                        bento.edit_drag = None;
                    }
                    if m3e_pill_action_button(
                        ui,
                        m3e_text(lang, M3eTextKey::ResetLayout),
                        false,
                        palette.primary,
                        palette.on_primary,
                        palette.surface_container_high,
                        palette.on_surface,
                        30.0,
                    )
                    .clicked()
                    {
                        config.show_recent_widget = true;
                        config.show_queue_widget = true;
                        config.swap_columns = false;
                        config.right_column_reversed = false;
                        config.card_radius_px = 28.0;
                        out.config_changed = true;
                    }
                });
            });
        });
}

fn render_left_disc_and_player(
    ui: &mut Ui,
    config: &mut M3eConfig,
    bento: &mut BentoState,
    input: &mut BentoRenderInput<'_>,
    card_r: CornerRadius,
    arrive_since: Option<f64>,
    out: &mut BentoRenderOutput,
) {
    let avail = ui.available_rect_before_wrap();
    let player_h = (avail.height() * 0.44).clamp(204.0, 244.0);
    let disc_area_h = (avail.height() - player_h - 16.0).max(168.0);
    let disc_dim = (avail.width() * 0.62)
        .min(disc_area_h - 8.0)
        .clamp(160.0, 296.0);

    let disc_zone_rect = Rect::from_min_size(avail.min, vec2(avail.width(), disc_area_h));
    let mut draw_disc = |ui: &mut Ui| {
        render_living_album_disc(ui, disc_zone_rect, disc_dim, config, bento, input, out);
        if bento.edit_mode {
            render_edit_overlay(
                ui,
                disc_zone_rect,
                card_r,
                m3e_text(input.lang, M3eTextKey::WidgetMorphDisc),
                false,
                true,
                config,
                bento,
                input.palette,
                out,
            );
        }
    };
    if let Some(since) = arrive_since {
        crate::ui::arrive::item(ui, Some(since), 0, crate::ui::arrive::RISE, draw_disc);
    } else {
        draw_disc(ui);
    }

    let player_rect = Rect::from_min_size(
        pos2(avail.left(), disc_zone_rect.bottom() + 16.0),
        vec2(avail.width(), (avail.bottom() - (disc_zone_rect.bottom() + 16.0)).max(150.0)),
    );
    let mut draw_player = |ui: &mut Ui| {
        ui.scope_builder(
            UiBuilder::new()
                .id_salt("m3e_v8_player_card")
                .max_rect(player_rect),
            |ui| {
                render_player_card(ui, player_rect, config, bento, input, card_r, out);
            },
        );
        if bento.edit_mode {
            render_edit_overlay(
                ui,
                player_rect,
                card_r,
                m3e_text(input.lang, M3eTextKey::WidgetPlayer),
                false,
                true,
                config,
                bento,
                input.palette,
                out,
            );
        }
    };
    if let Some(since) = arrive_since {
        crate::ui::arrive::item(ui, Some(since), 1, crate::ui::arrive::RISE, draw_player);
    } else {
        draw_player(ui);
    }
}

fn render_living_album_disc(
    ui: &mut Ui,
    zone_rect: Rect,
    disc_dim: f32,
    config: &M3eConfig,
    bento: &mut BentoState,
    input: &mut BentoRenderInput<'_>,
    out: &mut BentoRenderOutput,
) {
    let track = input
        .audio
        .active_track
        .as_ref()
        .or(input.audio.loading_track.as_ref());
    let track_id = track.map(|t| t.id);

    let tex_id = track
        .and_then(|t| t.artwork_url.as_deref())
        .and_then(|url| input.artwork.get_or_request(ui.ctx(), url));

    let dt = ui.input(|i| i.stable_dt);
    let is_playing = input.audio.is_playing;

    if is_playing {
        if dt.is_finite() && dt > 0.0 {
            bento.disc_cycle_elapsed += dt;
            bento.hero_rotation_rad =
                (bento.hero_rotation_rad + dt * DISC_ROTATE_DEG_PER_SEC.to_radians())
                    .rem_euclid(TAU);
        }
        let step_idx = ((bento.disc_cycle_elapsed / DISC_MORPH_CYCLE_SECS).floor() as usize)
            % PLAYING_DISC_MORPH_SHAPES.len();
        bento.disc_cycle_index = step_idx;
        out.playing_motion_active = true;
    } else {
        bento.disc_cycle_elapsed = 0.0;
        bento.disc_cycle_index = 0;
    }

    let target_kind = if is_playing {
        PLAYING_DISC_MORPH_SHAPES[bento.disc_cycle_index]
    } else {
        M3eShapeKind::Circle
    };

    match bento.hero_target_kind {
        None => {
            let poly = *target_kind.polygon();
            bento.hero_from_poly = poly;
            bento.hero_to_poly = poly;
            bento.hero_morph_spring.snap(1.0);
            bento.hero_target_kind = Some(target_kind);
            bento.hero_last_track_id = track_id;
        }
        Some(prev_kind) => {
            if prev_kind != target_kind {
                let current = morph_shapes(
                    &bento.hero_from_poly,
                    &bento.hero_to_poly,
                    bento.hero_morph_spring.value,
                );
                bento.hero_from_poly = current;
                bento.hero_to_poly = *target_kind.polygon();
                bento.hero_morph_spring.value = 0.0;
                bento.hero_morph_spring.velocity = 0.0;
                bento
                    .hero_morph_spring
                    .set_spec(SpringSpec::from_preset(config.motion_preset));
                bento.hero_morph_spring.set_target(1.0);
                bento.hero_target_kind = Some(target_kind);
                bento.hero_last_track_id = track_id;
            } else if bento.hero_last_track_id != track_id {
                if is_playing {
                    bento.hero_from_poly = *M3eShapeKind::Circle.polygon();
                    bento.hero_to_poly = *target_kind.polygon();
                    bento.hero_morph_spring.value = 0.0;
                    bento.hero_morph_spring.velocity = 0.0;
                    bento
                        .hero_morph_spring
                        .set_spec(SpringSpec::from_preset(config.motion_preset));
                    bento.hero_morph_spring.set_target(1.0);
                }
                bento.hero_last_track_id = track_id;
            }
        }
    }

    bento
        .hero_morph_spring
        .set_spec(SpringSpec::from_preset(config.motion_preset));
    let morph_moving = bento.hero_morph_spring.step(dt);
    if morph_moving && !is_playing {
        out.needs_repaint = true;
    }

    let mut poly = morph_shapes(
        &bento.hero_from_poly,
        &bento.hero_to_poly,
        bento.hero_morph_spring.value,
    );
    if is_playing {
        poly = rotate_polygon(&poly, bento.hero_rotation_rad);
    } else if bento.hero_rotation_rad != 0.0 {
        if bento.hero_morph_spring.is_settled() {
            bento.hero_rotation_rad = 0.0;
        } else {
            poly = rotate_polygon(&poly, bento.hero_rotation_rad);
        }
    }

    let disc_rect = Rect::from_center_size(zone_rect.center(), Vec2::splat(disc_dim));
    let disc_resp = ui
        .interact(disc_rect, ui.id().with("living_disc_click"), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    if disc_resp.clicked() {
        out.player_actions.toggle_pause = true;
    }

    if ui.is_rect_visible(disc_rect) {
        paint_shape_shadow(
            ui.painter(),
            disc_rect,
            &poly,
            vec2(0.0, 12.0),
            unorm_tint(Color32::BLACK, 0.28),
        );
        paint_morphed_artwork(
            ui.painter(),
            disc_rect,
            &poly,
            tex_id,
            input.palette.primary_container,
            Color32::WHITE,
        );
        if tex_id.is_none() {
            let icon_sz = (disc_dim * 0.26).clamp(24.0, 58.0);
            paint_icon(
                ui.painter(),
                IconKey::MusicNote,
                disc_rect.center(),
                icon_sz,
                input.palette.on_primary_container,
            );
        }

        if input.audio.is_buffering {
            let loader_painted = m3e_buffer_loader(
                ui.painter(),
                disc_rect.center(),
                50.0_f32.min(disc_dim),
                true,
                ui.input(|i| i.time),
                input.palette,
            );
            if loader_painted {
                out.needs_repaint = true;
            }
        }

        // Bottom-right status pill badge (`COOKIE 9 · MORPHING` vs `PAUSED · 0% GPU IDLE`).
        let (badge_text, badge_bg, badge_fg) = if is_playing {
            (
                format!("{} · MORPHING", target_kind.badge_name()),
                input.palette.tertiary,
                input.palette.on_tertiary,
            )
        } else {
            (
                "PAUSED · 0% GPU IDLE".to_string(),
                input.palette.surface_container_high,
                input.palette.on_surface_variant,
            )
        };
        let galley = ui.painter().layout_no_wrap(
            badge_text,
            FontId::new(10.5, FontFamily::Monospace),
            badge_fg,
        );
        let pill_size = galley.size() + vec2(18.0, 10.0);
        let pill_center = pos2(
            (disc_rect.right() - pill_size.x * 0.36).min(zone_rect.right() - pill_size.x * 0.5),
            (disc_rect.bottom() - pill_size.y * 0.45).min(zone_rect.bottom() - pill_size.y * 0.5),
        );
        let pill_rect = Rect::from_center_size(pill_center, pill_size);
        ui.painter().rect_filled(
            pill_rect,
            CornerRadius::same((pill_size.y * 0.5).round() as u8),
            badge_bg,
        );
        ui.painter()
            .galley(pill_rect.center() - galley.size() * 0.5, galley, badge_fg);
    } else if input.audio.is_buffering {
        out.needs_repaint = true;
    }
}

fn codec_chip_label(
    track: Option<&Track>,
    audio: &AudioState,
    downloads: &DownloadsUiState,
) -> String {
    let codec = match track {
        None => "IDLE",
        Some(t) if matches!(downloads.status_of(t.id), TrackDownloadStatus::Downloaded) => {
            "OFFLINE"
        }
        Some(t) if t.transcodings.is_empty() => "STREAM",
        Some(t) => {
            let has_opus = t.transcodings.iter().any(|tr| {
                tr.mime_type.to_ascii_lowercase().contains("opus")
                    || tr
                        .preset
                        .as_deref()
                        .is_some_and(|p| p.to_ascii_lowercase().contains("opus"))
            });
            let has_aac = t.transcodings.iter().any(|tr| {
                let m = tr.mime_type.to_ascii_lowercase();
                m.contains("aac") || m.contains("mp4")
            });
            if has_opus {
                "OPUS 160K"
            } else if has_aac {
                "AAC 160K"
            } else if t.transcodings.iter().any(|tr| {
                let m = tr.mime_type.to_ascii_lowercase();
                m.contains("mpeg") || m.contains("mp3")
            }) {
                "MP3 128K"
            } else if t.transcodings.iter().any(|tr| tr.protocol == StreamProtocol::Hls) {
                "HLS"
            } else {
                "STREAM"
            }
        }
    };
    let mode = if audio.auto_radio_enabled {
        "AutoDJ"
    } else {
        match audio.crossfade_style {
            CrossfadeStyle::AutoDj => "AutoDJ",
            CrossfadeStyle::Smooth => "Smooth",
            CrossfadeStyle::Linear => "Linear",
        }
    };
    format!("{codec} · {mode}")
}

fn render_player_card(
    ui: &mut Ui,
    card_rect: Rect,
    config: &M3eConfig,
    bento: &mut BentoState,
    input: &BentoRenderInput<'_>,
    card_r: CornerRadius,
    out: &mut BentoRenderOutput,
) {
    let palette = input.palette;
    let track = input
        .audio
        .active_track
        .as_ref()
        .or(input.audio.loading_track.as_ref());
    let is_liked = track.is_some_and(|t| input.liked_ids.contains(&t.id));
    let shuffle_on = input.audio.shuffle_enabled;

    if !bento.synced_once {
        bento.transport_group =
            TransportGroupState::new([false, input.audio.is_playing, false], config.motion_preset);
        bento.like_btn = SquircleToggleState::new(is_liked, config.motion_preset);
        bento.shuffle_btn = SquircleToggleState::new(shuffle_on, config.motion_preset);
        bento.synced_once = true;
    }

    ui.painter()
        .rect_filled(card_rect, card_r, unorm_tint(palette.surface_container, 0.94));

    let inner = card_rect.shrink2(vec2(20.0, 16.0));
    ui.scope_builder(
        UiBuilder::new().id_salt("m3e_v8_player_inner").max_rect(inner),
        |ui| {
            ui.set_clip_rect(inner.intersect(ui.clip_rect()));

            // 1. Header: 2-line Display track title + artist on left; compact codec-chip on top-right.
            let chip_label = codec_chip_label(track, input.audio, input.downloads);
            ui.horizontal(|ui| {
                let chip_reserve = (chip_label.len() as f32 * 7.0 + 28.0).clamp(92.0, 170.0);
                let text_w = (ui.available_width() - chip_reserve - 10.0).max(100.0);
                ui.allocate_ui_with_layout(
                    vec2(text_w, 72.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_max_width(text_w);
                        if let Some(t) = track {
                            let (title_rect, _) =
                                ui.allocate_exact_size(vec2(text_w, 52.0), Sense::hover());
                            ui.scope_builder(
                                UiBuilder::new()
                                    .id_salt("m3e_v8_player_title")
                                    .max_rect(title_rect),
                                |ui| {
                                    ui.set_clip_rect(title_rect.intersect(ui.clip_rect()));
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&t.title)
                                                .font(font_display(ui.ctx(), 24.0))
                                                .color(palette.on_surface),
                                        )
                                        .wrap(),
                                    );
                                },
                            );
                            let artist_resp = ui
                                .add(
                                    egui::Label::new(
                                        RichText::new(&t.artist)
                                            .font(font_medium(ui.ctx(), 14.0))
                                            .color(palette.on_surface_variant),
                                    )
                                    .truncate()
                                    .sense(Sense::click()),
                                )
                                .on_hover_cursor(CursorIcon::PointingHand);
                            if artist_resp.clicked() {
                                out.player_actions.open_artist =
                                    Some((t.artist.clone(), t.permalink_url.clone()));
                            }
                        } else {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(m3e_text(input.lang, M3eTextKey::NoTrackPlaying))
                                        .font(font_display(ui.ctx(), 24.0))
                                        .color(palette.on_surface_variant),
                                )
                                .truncate(),
                            );
                        }
                    },
                );
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    m3e_codec_chip(ui, &chip_label, palette);
                });
            });

            ui.add_space(6.0);

            // 2. Wavy Seekbar + monospace tabular-nums timestamps.
            let dur_ms = input
                .audio
                .duration_ms
                .max(track.map_or(0, |t| t.duration_ms));
            let pos_ms = input.audio.position_ms.min(dur_ms.max(input.audio.position_ms));
            let progress = if dur_ms > 0 {
                (pos_ms as f64 / dur_ms as f64) as f32
            } else {
                0.0
            };
            let duration_secs = (dur_ms as f64 / 1000.0) as f32;

            let seek_out = m3e_expressive_seekbar(
                ui,
                progress,
                duration_secs,
                input.audio.is_playing,
                palette,
                config.motion_preset,
                &mut bento.seekbar,
            );
            out.needs_repaint |= seek_out.needs_repaint;
            if input.audio.is_playing {
                out.playing_motion_active = true;
            }
            let shown_pos_ms = if let Some(p) = seek_out.seek_to {
                let target_ms = (f64::from(p.clamp(0.0, 1.0)) * dur_ms as f64)
                    .round()
                    .max(0.0) as u64;
                if seek_out.response.dragged() {
                    out.player_actions.seek_preview_ms = Some(target_ms);
                } else {
                    out.player_actions.seek_commit_ms = Some(target_ms);
                }
                target_ms
            } else {
                pos_ms
            };

            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format_duration_ms(shown_pos_ms))
                        .font(FontId::monospace(12.0))
                        .color(palette.on_surface_variant),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format_duration_ms(dur_ms))
                            .font(FontId::monospace(12.0))
                            .color(palette.on_surface_variant),
                    );
                });
            });

            ui.add_space(6.0);

            // 3. Controls row: Left [Like, Shuffle] | Center [Prev | Play/Pause | Next] | Right [Volume]
            let avail_w = ui.available_width();
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;

                let (like_resp, like_rep) = m3e_squircle_icon_button(
                    ui,
                    is_liked,
                    vec2(36.0, 36.0),
                    palette,
                    config.motion_preset,
                    &mut bento.like_btn,
                    |painter, r, fg| {
                        paint_icon(
                            painter,
                            if is_liked {
                                IconKey::HeartFilled
                            } else {
                                IconKey::HeartOutline
                            },
                            r.center(),
                            16.0,
                            fg,
                        );
                    },
                );
                out.needs_repaint |= like_rep;
                if like_resp.clicked() {
                    if let Some(t) = track {
                        out.player_actions.toggle_like_track = Some(t.clone());
                    }
                }

                let (shuf_resp, shuf_rep) = m3e_squircle_icon_button(
                    ui,
                    shuffle_on,
                    vec2(36.0, 36.0),
                    palette,
                    config.motion_preset,
                    &mut bento.shuffle_btn,
                    |painter, r, fg| {
                        paint_icon(painter, IconKey::Shuffle, r.center(), 16.0, fg);
                    },
                );
                out.needs_repaint |= shuf_rep;
                if shuf_resp.clicked() {
                    out.player_actions.toggle_shuffle = true;
                }

                ui.add_space(6.0);

                let t_out = m3e_transport_button_group(
                    ui,
                    input.audio.is_playing,
                    44.0,
                    palette,
                    config.motion_preset,
                    &mut bento.transport_group,
                );
                out.needs_repaint |= t_out.needs_repaint;
                if t_out.prev {
                    out.player_actions.prev = true;
                }
                if t_out.toggle_pause {
                    out.player_actions.toggle_pause = true;
                }
                if t_out.next {
                    out.player_actions.next = true;
                }

                if avail_w >= 410.0 {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if let Some(next_vol) = m3e_pill_volume_slider(
                            ui,
                            input.audio.volume,
                            palette,
                            (avail_w - 330.0).clamp(46.0, 88.0),
                        ) {
                            out.player_actions.set_volume = Some(next_vol);
                        }
                    });
                }
            });
        },
    );
}

fn render_right_discovery_and_queue(
    ui: &mut Ui,
    config: &mut M3eConfig,
    bento: &mut BentoState,
    input: &mut BentoRenderInput<'_>,
    card_r: CornerRadius,
    arrive_since: Option<f64>,
    out: &mut BentoRenderOutput,
) {
    let avail = ui.available_rect_before_wrap();
    let show_recent = config.show_recent_widget;
    let show_queue = config.show_queue_widget;
    let gap = 16.0;

    let (recent_rect, queue_rect) = match (show_recent, show_queue) {
        (true, true) => {
            let recent_h = (avail.height() * 0.34).clamp(146.0, 204.0);
            let queue_h = (avail.height() - recent_h - gap).max(160.0);
            if !config.right_column_reversed {
                (
                    Some(Rect::from_min_size(avail.min, vec2(avail.width(), recent_h))),
                    Some(Rect::from_min_size(
                        pos2(avail.left(), avail.top() + recent_h + gap),
                        vec2(avail.width(), queue_h),
                    )),
                )
            } else {
                (
                    Some(Rect::from_min_size(
                        pos2(avail.left(), avail.top() + queue_h + gap),
                        vec2(avail.width(), recent_h),
                    )),
                    Some(Rect::from_min_size(avail.min, vec2(avail.width(), queue_h))),
                )
            }
        }
        (true, false) => (Some(avail), None),
        (false, true) => (None, Some(avail)),
        (false, false) => (None, None),
    };

    if let Some(rr) = recent_rect {
        let mut draw_recent = |ui: &mut Ui| {
            ui.scope_builder(
                UiBuilder::new().id_salt("m3e_v8_recent_card").max_rect(rr),
                |ui| {
                    render_recent_recommended_card(ui, rr, config, bento, input, card_r, out);
                },
            );
            if bento.edit_mode {
                render_edit_overlay(
                    ui,
                    rr,
                    card_r,
                    m3e_text(input.lang, M3eTextKey::RecentAndRecommended),
                    true,
                    false,
                    config,
                    bento,
                    input.palette,
                    out,
                );
            }
        };
        if let Some(since) = arrive_since {
            crate::ui::arrive::item(ui, Some(since), 2, crate::ui::arrive::RISE, draw_recent);
        } else {
            draw_recent(ui);
        }
    }

    if let Some(qr) = queue_rect {
        let mut draw_queue = |ui: &mut Ui| {
            ui.scope_builder(
                UiBuilder::new().id_salt("m3e_v8_queue_card").max_rect(qr),
                |ui| {
                    render_queue_card(ui, qr, config, bento, input, card_r, out);
                },
            );
            if bento.edit_mode {
                render_edit_overlay(
                    ui,
                    qr,
                    card_r,
                    m3e_text(input.lang, M3eTextKey::WidgetUpNext),
                    true,
                    false,
                    config,
                    bento,
                    input.palette,
                    out,
                );
            }
        };
        if let Some(since) = arrive_since {
            crate::ui::arrive::item(ui, Some(since), 3, crate::ui::arrive::RISE, draw_queue);
        } else {
            draw_queue(ui);
        }
    }
}

fn collect_recent_and_recommended(
    history: &[PlayHistoryEntry],
    home_feed: &HomeFeedState,
    liked_tracks: &[Track],
) -> Vec<Track> {
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(QUICK_PICKS_LIMIT);
    for entry in history {
        if out.len() >= QUICK_PICKS_LIMIT {
            return out;
        }
        if seen.insert(entry.track_id) {
            out.push(entry.to_track());
        }
    }
    for t in &home_feed.quick_picks {
        if out.len() >= QUICK_PICKS_LIMIT {
            return out;
        }
        if seen.insert(t.id) {
            out.push(t.clone());
        }
    }
    for t in liked_tracks {
        if out.len() >= QUICK_PICKS_LIMIT {
            return out;
        }
        if seen.insert(t.id) {
            out.push(t.clone());
        }
    }
    out
}

fn render_recent_recommended_card(
    ui: &mut Ui,
    card_rect: Rect,
    config: &M3eConfig,
    bento: &mut BentoState,
    input: &mut BentoRenderInput<'_>,
    card_r: CornerRadius,
    out: &mut BentoRenderOutput,
) {
    let palette = input.palette;
    ui.painter()
        .rect_filled(card_rect, card_r, palette.primary_container);

    let inner = card_rect.shrink2(vec2(18.0, 14.0));
    let picks = collect_recent_and_recommended(input.history, input.home_feed, input.liked_tracks);
    let dt = ui.input(|i| i.stable_dt);

    ui.scope_builder(
        UiBuilder::new().id_salt("m3e_v8_recent_inner").max_rect(inner),
        |ui| {
            ui.set_clip_rect(inner.intersect(ui.clip_rect()));

            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(m3e_text(input.lang, M3eTextKey::RecentAndRecommended))
                        .font(font_semibold(ui.ctx(), 15.5))
                        .color(palette.on_primary_container),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let hint = m3e_text(input.lang, M3eTextKey::HoverToMorph);
                    let galley = ui.painter().layout_no_wrap(
                        hint.to_string(),
                        font_medium(ui.ctx(), 11.0),
                        palette.on_primary_container,
                    );
                    let pill_size = galley.size() + vec2(16.0, 7.0);
                    let (r, _) = ui.allocate_exact_size(pill_size, Sense::hover());
                    ui.painter().rect_filled(
                        r,
                        CornerRadius::same((pill_size.y * 0.5).round() as u8),
                        unorm_tint(palette.on_primary_container, 0.14),
                    );
                    ui.painter()
                        .galley(r.center() - galley.size() * 0.5, galley, palette.on_primary_container);
                });
            });

            ui.add_space(10.0);

            if picks.is_empty() {
                ui.centered_and_justified(|ui| {
                    ui.label(
                        RichText::new(m3e_text(input.lang, M3eTextKey::NoTracksYet))
                            .font(font_regular(ui.ctx(), 13.0))
                            .color(palette.on_primary_container),
                    );
                });
                return;
            }

            let shown_count = picks.len().min(4);
            let tile_gap = 12.0;
            let avail_w = ui.available_width();
            let avail_h = (ui.available_height() - 20.0).max(48.0);
            let tile_dim = ((avail_w - tile_gap * 3.0) / 4.0)
                .min(avail_h)
                .clamp(48.0, 128.0);

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = tile_gap;
                for i in 0..4 {
                    if i >= shown_count {
                        let _ = bento.recent_tiles[i].step(false, config.motion_preset, dt);
                        continue;
                    }
                    let track = &picks[i];
                    let (col_rect, resp) = ui.allocate_exact_size(
                        vec2(tile_dim, tile_dim + 18.0),
                        Sense::click(),
                    );
                    let resp = resp
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .on_hover_text(format!("{} — {}", track.title, track.artist));
                    let hovered = resp.hovered();
                    if bento.recent_tiles[i].step(hovered, config.motion_preset, dt) {
                        out.needs_repaint = true;
                    }
                    if resp.clicked() {
                        out.view_actions.set_queue_and_play = Some((picks.clone(), i));
                    }

                    let art_rect = Rect::from_min_size(col_rect.min, Vec2::splat(tile_dim));
                    let tex_id = track
                        .artwork_url
                        .as_deref()
                        .and_then(|u| input.artwork.get_or_request(ui.ctx(), u));
                    paint_hover_morph_tile(
                        ui.painter(),
                        art_rect,
                        M3eShapeKind::Squircle,
                        RECENT_HOVER_SHAPES[i],
                        bento.recent_tiles[i].hover_spring.value,
                        tex_id,
                        palette.secondary_container,
                        palette,
                    );
                    if tex_id.is_none() && bento.recent_tiles[i].hover_spring.value < 0.25 {
                        paint_icon(
                            ui.painter(),
                            IconKey::MusicNote,
                            art_rect.center(),
                            18.0,
                            palette.on_secondary_container,
                        );
                    }

                    let cap_rect = Rect::from_min_max(
                        pos2(col_rect.left(), art_rect.bottom() + 2.0),
                        col_rect.max,
                    );
                    ui.scope_builder(
                        UiBuilder::new()
                            .id_salt(("m3e_recent_cap", i))
                            .max_rect(cap_rect),
                        |ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&track.title)
                                        .font(font_medium(ui.ctx(), 11.5))
                                        .color(palette.on_primary_container),
                                )
                                .truncate(),
                            );
                        },
                    );
                }
            });
        },
    );
}

fn render_queue_card(
    ui: &mut Ui,
    card_rect: Rect,
    config: &M3eConfig,
    bento: &mut BentoState,
    input: &mut BentoRenderInput<'_>,
    card_r: CornerRadius,
    out: &mut BentoRenderOutput,
) {
    let palette = input.palette;
    ui.painter().rect_filled(
        card_rect,
        card_r,
        unorm_tint(palette.surface_container_low, 0.90),
    );
    if bento.up_next_flash.value > 0.01 {
        let flash_alpha = (bento.up_next_flash.value * 0.20).clamp(0.0, 0.20);
        ui.painter()
            .rect_filled(card_rect, card_r, unorm_tint(palette.primary, flash_alpha));
    }

    let inner = card_rect.shrink2(vec2(18.0, 14.0));
    ui.scope_builder(
        UiBuilder::new().id_salt("m3e_v8_queue_inner").max_rect(inner),
        |ui| {
            ui.set_clip_rect(inner.intersect(ui.clip_rect()));

            let up_next_label = format!(
                "{} ({})",
                m3e_text(input.lang, M3eTextKey::WidgetUpNext),
                input.audio.queue.len()
            );
            let liked_label = format!(
                "{} ({})",
                m3e_text(input.lang, M3eTextKey::LikedTab),
                input.liked_tracks.len()
            );
            let opts = [
                (QueueTab::UpNext, up_next_label.as_str()),
                (QueueTab::Liked, liked_label.as_str()),
            ];
            let (picked, seg_rep) = m3e_segmented_control(
                ui,
                &opts,
                bento.queue_tab,
                palette,
                config.motion_preset,
                &mut bento.queue_seg,
            );
            out.needs_repaint |= seg_rep;
            if let Some(tab) = picked {
                bento.queue_tab = tab;
            }

            ui.add_space(10.0);

            match bento.queue_tab {
                QueueTab::UpNext => render_up_next_list(ui, input, out),
                QueueTab::Liked => render_liked_list(ui, input, out),
            }
        },
    );
}

fn render_up_next_list(
    ui: &mut Ui,
    input: &mut BentoRenderInput<'_>,
    out: &mut BentoRenderOutput,
) {
    let palette = input.palette;
    if input.audio.queue.is_empty() {
        ui.centered_and_justified(|ui| {
            ui.label(
                RichText::new(m3e_text(input.lang, M3eTextKey::EmptyQueue))
                    .font(font_regular(ui.ctx(), 13.0))
                    .color(palette.on_surface_variant),
            );
        });
        return;
    }

    show_vertical_scroll(ui, "bento_up_next_scroll", false, |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        for (idx, track) in input.audio.queue.iter().enumerate() {
            let is_active = input.audio.queue_index == Some(idx);
            let row_w = ui.available_width().max(40.0);
            let row_h = 54.0;
            let (row_rect, _) = ui.allocate_exact_size(vec2(row_w, row_h), Sense::hover());

            let remove_rect = if !is_active {
                Some(Rect::from_center_size(
                    pos2(row_rect.right() - 16.0, row_rect.center().y),
                    vec2(24.0, 24.0),
                ))
            } else {
                None
            };
            let click_rect = match remove_rect {
                Some(rr) => Rect::from_min_max(
                    row_rect.min,
                    pos2((rr.left() - 4.0).max(row_rect.left() + 12.0), row_rect.bottom()),
                ),
                None => row_rect,
            };

            let row_resp = ui
                .interact(click_rect, ui.id().with(("bento_queue_row", idx)), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            if row_resp.clicked() {
                out.view_actions.play_queue_index = Some(idx);
            }
            let remove_resp = remove_rect.map(|rr| {
                ui.interact(rr, ui.id().with(("bento_queue_rm", idx)), Sense::click())
                    .on_hover_cursor(CursorIcon::PointingHand)
            });
            if remove_resp.as_ref().is_some_and(Response::clicked) {
                out.view_actions.remove_queue_index = Some(idx);
            }

            paint_queue_track_row(
                ui,
                row_rect,
                track,
                is_active,
                row_resp.hovered(),
                remove_rect,
                remove_resp.as_ref(),
                input.artwork,
                palette,
                ("bento_queue_txt", idx),
            );
        }
    });
}

fn render_liked_list(
    ui: &mut Ui,
    input: &mut BentoRenderInput<'_>,
    out: &mut BentoRenderOutput,
) {
    let palette = input.palette;
    if input.liked_tracks.is_empty() {
        ui.centered_and_justified(|ui| {
            ui.label(
                RichText::new(m3e_text(input.lang, M3eTextKey::NoTracksYet))
                    .font(font_regular(ui.ctx(), 13.0))
                    .color(palette.on_surface_variant),
            );
        });
        return;
    }

    show_vertical_scroll(ui, "bento_liked_scroll", false, |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        let liked_slice: Vec<Track> = input.liked_tracks.iter().take(120).cloned().collect();
        for (idx, track) in liked_slice.iter().enumerate() {
            let is_active = input.audio.active_track.as_ref().is_some_and(|t| t.id == track.id);
            let row_w = ui.available_width().max(40.0);
            let (row_rect, row_resp) =
                ui.allocate_exact_size(vec2(row_w, 54.0), Sense::click());
            let row_resp = row_resp.on_hover_cursor(CursorIcon::PointingHand);
            if row_resp.clicked() {
                out.view_actions.set_queue_and_play = Some((liked_slice.clone(), idx));
            }
            paint_queue_track_row(
                ui,
                row_rect,
                track,
                is_active,
                row_resp.hovered(),
                None,
                None,
                input.artwork,
                palette,
                ("bento_liked_txt", idx),
            );
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn paint_queue_track_row(
    ui: &mut Ui,
    row_rect: Rect,
    track: &Track,
    is_active: bool,
    hovered: bool,
    remove_rect: Option<Rect>,
    remove_resp: Option<&Response>,
    artwork: &mut ArtworkCache,
    palette: &M3ePalette,
    id_salt: (&str, usize),
) {
    if !ui.is_rect_visible(row_rect) {
        return;
    }
    let rounding = CornerRadius::same(14);
    let row_bg = if is_active {
        palette.secondary_container
    } else if hovered {
        unorm_tint(palette.on_surface, 0.06)
    } else {
        Color32::TRANSPARENT
    };
    if row_bg != Color32::TRANSPARENT {
        ui.painter().rect_filled(row_rect, rounding, row_bg);
    }

    let title_fg = if is_active {
        palette.on_secondary_container
    } else {
        palette.on_surface
    };
    let sub_fg = if is_active {
        palette.on_secondary_container
    } else {
        palette.on_surface_variant
    };

    let thumb_rect = Rect::from_center_size(
        pos2(row_rect.left() + 26.0, row_rect.center().y),
        vec2(40.0, 40.0),
    );
    paint_track_thumb(ui, thumb_rect, track.artwork_url.as_deref(), artwork, palette);

    let dur_str = format_duration_ms(track.duration_ms);
    let dur_galley = ui
        .painter()
        .layout_no_wrap(dur_str, FontId::monospace(11.5), sub_fg);
    let right_pad = if remove_rect.is_some() { 34.0 } else { 10.0 };
    let dur_x = (row_rect.right() - right_pad - dur_galley.size().x).max(thumb_rect.right() + 40.0);
    ui.painter().galley(
        pos2(dur_x, row_rect.center().y - dur_galley.size().y * 0.5),
        dur_galley,
        sub_fg,
    );

    let text_left = thumb_rect.right() + 12.0;
    let text_right = (dur_x - 10.0).max(text_left + 16.0);
    let text_rect = Rect::from_min_max(
        pos2(text_left, row_rect.top() + 8.0),
        pos2(text_right, row_rect.bottom() - 8.0),
    );
    ui.scope_builder(
        UiBuilder::new().id_salt(id_salt).max_rect(text_rect),
        |ui| {
            ui.set_clip_rect(text_rect.intersect(ui.clip_rect()));
            ui.add(
                egui::Label::new(
                    RichText::new(&track.title)
                        .font(font_semibold(ui.ctx(), 13.0))
                        .color(title_fg),
                )
                .truncate(),
            );
            ui.add(
                egui::Label::new(
                    RichText::new(&track.artist)
                        .font(font_regular(ui.ctx(), 11.5))
                        .color(sub_fg),
                )
                .truncate(),
            );
        },
    );

    if let (Some(rr), Some(r_resp)) = (remove_rect, remove_resp) {
        if r_resp.hovered() {
            ui.painter()
                .circle_filled(rr.center(), 11.0, unorm_tint(palette.on_surface, 0.10));
        }
        paint_icon(
            ui.painter(),
            IconKey::Close,
            rr.center(),
            10.5,
            palette.on_surface_variant,
        );
    }
}

fn paint_track_thumb(
    ui: &mut Ui,
    rect: Rect,
    url: Option<&str>,
    artwork: &mut ArtworkCache,
    palette: &M3ePalette,
) {
    let rounding = CornerRadius::same(10);
    let visible = ui.is_rect_visible(rect);
    let tex_id = url.and_then(|u| {
        if visible {
            artwork.get_or_request(ui.ctx(), u)
        } else {
            artwork.get_cached_peek(u)
        }
    });
    if let Some(id) = tex_id {
        egui::Image::from_texture(egui::load::SizedTexture::new(id, rect.size()))
            .corner_radius(rounding)
            .paint_at(ui, rect);
    } else if visible {
        ui.painter()
            .rect_filled(rect, rounding, palette.surface_container_highest);
        paint_icon(
            ui.painter(),
            IconKey::MusicNote,
            rect.center(),
            15.0,
            palette.on_surface_variant,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn render_edit_overlay(
    ui: &mut Ui,
    rect: Rect,
    card_r: CornerRadius,
    label: &str,
    can_hide: bool,
    is_left_col: bool,
    config: &mut M3eConfig,
    bento: &mut BentoState,
    palette: &M3ePalette,
    out: &mut BentoRenderOutput,
) {
    paint_dashed_rect_stroke(
        ui.painter(),
        rect,
        f32::from(card_r.nw),
        8.0,
        6.0,
        Stroke::new(2.0_f32, palette.tertiary),
    );

    let badge_text = format!(":: {label}");
    let galley = ui.painter().layout_no_wrap(
        badge_text,
        font_semibold(ui.ctx(), 11.5),
        palette.on_tertiary,
    );
    let badge_rect = Rect::from_min_size(
        pos2(rect.left() + 12.0, rect.top() + 8.0),
        galley.size() + vec2(18.0, 8.0),
    );
    let drag_resp = ui
        .interact(
            badge_rect,
            ui.id().with(("m3e_edit_pin", label)),
            Sense::drag(),
        )
        .on_hover_cursor(if bento.edit_drag.is_some() {
            CursorIcon::Grabbing
        } else {
            CursorIcon::Grab
        });

    ui.painter().rect_filled(
        badge_rect,
        CornerRadius::same(12),
        palette.tertiary,
    );
    ui.painter().galley(
        badge_rect.center() - galley.size() * 0.5,
        galley,
        palette.on_tertiary,
    );

    if drag_resp.drag_started() {
        bento.edit_drag = Some(if is_left_col {
            EditDrag::ColumnSwap { accum_x: 0.0 }
        } else {
            EditDrag::RightSwap { accum_y: 0.0 }
        });
    }
    if drag_resp.dragged() {
        let delta = drag_resp.drag_delta();
        match &mut bento.edit_drag {
            Some(EditDrag::ColumnSwap { accum_x }) => {
                *accum_x += delta.x;
                if accum_x.abs() >= 110.0 {
                    config.swap_columns = !config.swap_columns;
                    *accum_x = 0.0;
                    out.config_changed = true;
                }
            }
            Some(EditDrag::RightSwap { accum_y }) => {
                *accum_y += delta.y;
                if accum_y.abs() >= 80.0 {
                    config.right_column_reversed = !config.right_column_reversed;
                    *accum_y = 0.0;
                    out.config_changed = true;
                }
            }
            None => {}
        }
    } else if drag_resp.drag_stopped() {
        bento.edit_drag = None;
    }

    if can_hide {
        let close_rect = Rect::from_center_size(
            pos2(rect.right() - 18.0, rect.top() + 18.0),
            vec2(24.0, 24.0),
        );
        let close_resp = ui
            .interact(
                close_rect,
                ui.id().with(("m3e_edit_hide", label)),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand);
        let bg = if close_resp.hovered() {
            palette.error_container
        } else {
            palette.tertiary
        };
        let fg = if close_resp.hovered() {
            palette.on_error_container
        } else {
            palette.on_tertiary
        };
        ui.painter().circle_filled(close_rect.center(), 11.0, bg);
        paint_icon(ui.painter(), IconKey::Close, close_rect.center(), 11.0, fg);
        if close_resp.clicked() {
            if label == m3e_text(AppLanguage::Vi, M3eTextKey::RecentAndRecommended)
                || label == m3e_text(AppLanguage::En, M3eTextKey::RecentAndRecommended)
            {
                config.show_recent_widget = false;
            } else {
                config.show_queue_widget = false;
            }
            out.config_changed = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bong::config::{DEFAULT_M3E_SEED, M3eColorScheme, M3eContrast};
    use bong::models::{RepeatMode, Track};
    use crate::ui::fonts::configure_vietnamese_fonts;
    use crate::ui::m3e::color::generate_palette;

    fn sample_audio(is_playing: bool, is_buffering: bool) -> AudioState {
        AudioState {
            is_playing,
            is_buffering,
            is_crossfading: false,
            next_ready: false,
            position_ms: 42_000,
            duration_ms: 180_000,
            active_track: Some(Track {
                id: 77,
                title: "Bento Night".to_string(),
                artist: "Bong Artist".to_string(),
                duration_ms: 180_000,
                artwork_url: None,
                waveform_url: None,
                permalink_url: "https://soundcloud.com/bong/bento-night".to_string(),
                transcodings: Vec::new(),
            }),
            loading_track: None,
            queue: Vec::new().into(),
            queue_index: None,
            crossfade_ms: 3000,
            crossfade_style: CrossfadeStyle::Smooth,
            repeat_mode: RepeatMode::Off,
            shuffle_enabled: false,
            volume: 0.75,
            auto_radio_enabled: false,
            instant_pause: false,
            generation_id: 1,
            confirmed_generation_id: 1,
            active_voices: 0,
            last_error: None,
        }
    }

    fn collect_text(shapes: &[egui::epaint::ClippedShape]) -> String {
        fn walk(s: &egui::Shape, out: &mut String) {
            match s {
                egui::Shape::Text(t) => {
                    out.push_str(&t.galley.job.text);
                    out.push('\n');
                }
                egui::Shape::Vec(v) => {
                    for c in v {
                        walk(c, out);
                    }
                }
                _ => {}
            }
        }
        let mut out = String::new();
        for cs in shapes {
            walk(&cs.shape, &mut out);
        }
        out
    }

    #[test]
    fn all_three_presets_generate_non_empty_in_bounds_placements() {
        for preset_id in ["center_stage", "editorial_split", "minimal_zen", "unknown_fallback"] {
            let widgets = preset_widgets(preset_id);
            assert!(!widgets.is_empty(), "{preset_id} must not be empty");
            let mut ids = HashSet::new();
            for (i, w) in widgets.iter().enumerate() {
                assert!(ALL_WIDGET_IDS.contains(&w.id.as_str()));
                assert!(ids.insert(w.id.clone()), "duplicate id {} in {preset_id}", w.id);
                let bounds = widget_bounds(&w.id);
                assert!(w.w >= bounds.min_w && w.w <= bounds.max_w);
                assert!(w.h >= bounds.min_h && w.h <= bounds.max_h);
                assert!(w.col + w.w <= BENTO_COLS);
                for other in &widgets[i + 1..] {
                    assert!(!placements_overlap(w, other));
                }
            }
        }
    }

    #[test]
    fn move_and_resize_clamping_respect_grid_and_widget_bounds() {
        let p = M3eWidgetPlacement {
            id: WIDGET_HERO_ART.to_string(),
            col: 4,
            row: 1,
            w: 6,
            h: 4,
        };
        let bounds = widget_bounds(WIDGET_HERO_ART);
        assert_eq!(move_widget_clamped(&p, 50, 0).col, BENTO_COLS - p.w);
        assert_eq!(move_widget_clamped(&p, -20, -20).col, 0);
        assert_eq!(resize_widget_clamped(&p, -20, -20).w, bounds.min_w);
        assert_eq!(resize_widget_clamped(&p, 30, 30).h, bounds.max_h);
    }

    #[test]
    fn remove_add_from_catalog_and_reset_layout_are_deterministic() {
        let mut cfg = M3eConfig::default();
        ensure_valid_widgets(&mut cfg);
        assert_eq!(cfg.bento_widgets.len(), 4);
        assert!(remove_widget(&mut cfg.bento_widgets, WIDGET_UP_NEXT));
        assert!(add_widget_from_catalog(&mut cfg.bento_widgets, WIDGET_UP_NEXT));
        reset_layout_to_preset(&mut cfg, "editorial_split");
        assert_eq!(cfg.bento_preset, "editorial_split");
        assert!(!cfg.show_recent_widget);
        assert!(cfg.show_queue_widget);
    }

    #[test]
    fn settled_paused_bento_canvas_reports_zero_idle_repaint_and_no_audio_telemetry() {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let palette = generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let audio = sample_audio(false, false);
        let dsp = AudioDspConfig::default();
        let liked_ids = HashSet::new();
        let home_feed = HomeFeedState::default();
        let downloads = DownloadsUiState::default();

        let mut cfg = M3eConfig::default();
        let mut bento = BentoState::default();
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);

        let mut first_repaint = true;
        let mut second_repaint = true;
        let mut first_motion = true;
        let mut second_motion = true;
        let mut last_out = egui::FullOutput::default();

        for frame in 0..2 {
            last_out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 760.0))),
                    time: Some(frame as f64 * 0.016),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let out = render_bento_canvas(
                            ui,
                            &mut cfg,
                            &mut bento,
                            BentoRenderInput {
                                audio: &audio,
                                dsp: &dsp,
                                liked_ids: &liked_ids,
                                liked_tracks: &[],
                                history: &[],
                                home_feed: &home_feed,
                                downloads: &downloads,
                                artwork: &mut artwork,
                                palette: &palette,
                                lang: AppLanguage::Vi,
                                is_dark: true,
                                arrive_active: false,
                            },
                        );
                        if frame == 0 {
                            first_repaint = out.needs_repaint;
                            first_motion = out.playing_motion_active;
                        } else {
                            second_repaint = out.needs_repaint;
                            second_motion = out.playing_motion_active;
                        }
                    });
                },
            );
        }

        assert!(!first_repaint && !first_motion);
        assert!(!second_repaint && !second_motion);
        let rendered = collect_text(&last_out.shapes);
        assert!(!rendered.contains("Audio Telemetry"));
        assert!(!rendered.contains("Thông số âm thanh"));
        assert!(rendered.contains("PAUSED · 0% GPU IDLE"));
        assert!(rendered.contains("Gần đây & Gợi ý"));
    }

    #[test]
    fn playing_bento_canvas_rotates_and_morphs_disc_then_settles_on_pause() {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let palette = generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let mut audio = sample_audio(true, false);
        let dsp = AudioDspConfig::default();
        let liked_ids = HashSet::new();
        let home_feed = HomeFeedState::default();
        let downloads = DownloadsUiState::default();

        let mut cfg = M3eConfig::default();
        let mut bento = BentoState::default();
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);

        let mut time_secs = 0.0_f64;
        let mut prev_rot = 0.0_f32;
        let mut last_motion = false;
        let mut last_shapes_out = egui::FullOutput::default();
        for frame in 0..8 {
            time_secs += 0.033;
            last_shapes_out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 760.0))),
                    time: Some(time_secs),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let out = render_bento_canvas(
                            ui,
                            &mut cfg,
                            &mut bento,
                            BentoRenderInput {
                                audio: &audio,
                                dsp: &dsp,
                                liked_ids: &liked_ids,
                                liked_tracks: &[],
                                history: &[],
                                home_feed: &home_feed,
                                downloads: &downloads,
                                artwork: &mut artwork,
                                palette: &palette,
                                lang: AppLanguage::Vi,
                                is_dark: true,
                                arrive_active: false,
                            },
                        );
                        last_motion = out.playing_motion_active;
                    });
                },
            );
            assert!(last_motion);
            if frame >= 1 {
                assert!(bento.hero_rotation_rad > prev_rot);
            }
            prev_rot = bento.hero_rotation_rad;
        }
        assert!(collect_text(&last_shapes_out.shapes).contains("COOKIE 9 · MORPHING"));

        // Advance past 4.0s (egui stable_dt ~1/60 in headless) to verify continuous morph cycle transitions to Flower.
        for _ in 0..270 {
            time_secs += 0.020;
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 760.0))),
                    time: Some(time_secs),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let _ = render_bento_canvas(
                            ui,
                            &mut cfg,
                            &mut bento,
                            BentoRenderInput {
                                audio: &audio,
                                dsp: &dsp,
                                liked_ids: &liked_ids,
                                liked_tracks: &[],
                                history: &[],
                                home_feed: &home_feed,
                                downloads: &downloads,
                                artwork: &mut artwork,
                                palette: &palette,
                                lang: AppLanguage::Vi,
                                is_dark: true,
                                arrive_active: false,
                            },
                        );
                    });
                },
            );
        }
        assert_eq!(bento.hero_target_kind, Some(M3eShapeKind::Flower));

        audio.is_playing = false;
        let mut last_repaint = true;
        for _ in 0..90 {
            time_secs += 0.016;
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 760.0))),
                    time: Some(time_secs),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let out = render_bento_canvas(
                            ui,
                            &mut cfg,
                            &mut bento,
                            BentoRenderInput {
                                audio: &audio,
                                dsp: &dsp,
                                liked_ids: &liked_ids,
                                liked_tracks: &[],
                                history: &[],
                                home_feed: &home_feed,
                                downloads: &downloads,
                                artwork: &mut artwork,
                                palette: &palette,
                                lang: AppLanguage::Vi,
                                is_dark: true,
                                arrive_active: false,
                            },
                        );
                        last_motion = out.playing_motion_active;
                        last_repaint = out.needs_repaint;
                    });
                },
            );
        }
        assert!(!last_motion);
        assert!(!last_repaint);
        assert_eq!(bento.hero_target_kind, Some(M3eShapeKind::Circle));
        assert_eq!(bento.hero_rotation_rad, 0.0);
    }
}
