//! Material 3 Expressive (M3E) 12-column Bento layout engine and live widgets (Wave UI-1d).
//!
//! Pure tonal elevation (`surface_container*`), `24 px` rounded cards, zero hard gray borders,
//! zero blur, strictly `unorm_*` alpha, and strict zero-idle settle (`needs_repaint == false`
//! whenever paused/settled).

use std::collections::HashSet;
use std::f32::consts::TAU;

use bong::audio::AudioState;
use bong::config::{
    AppLanguage, AudioDspConfig, DEFAULT_M3E_BENTO_PRESET, M3E_GRID_MAX_H, M3eConfig,
    M3eWidgetPlacement,
};
use bong::models::{CrossfadeStyle, PlayHistoryEntry, RepeatMode, StreamProtocol, Track};
use egui::{
    Align, Color32, CornerRadius, CursorIcon, FontFamily, FontId, Id, Layout, Pos2, Rect, Response,
    RichText, Sense, Stroke, Ui, UiBuilder, Vec2, pos2, vec2,
};

use crate::ui::artwork::ArtworkCache;
use crate::ui::classic::vector::{IconKey, paint_icon};
use crate::ui::classic::widgets::show_vertical_scroll;
use crate::ui::color::unorm_tint;
use crate::ui::fonts::{bold, medium, regular, semibold};
use crate::ui::i18n::{M3eTextKey, m3e_text, tr};
use crate::ui::m3e::color::M3ePalette;
use crate::ui::m3e::controls::{
    SeekbarSpringState, TransportGroupState, UtilityGroupState, m3e_buffer_loader,
    m3e_expressive_seekbar, m3e_transport_button_group, m3e_utility_button_group,
};
use crate::ui::m3e::motion::{FAST_EFFECTS, Spring1D, SpringSpec};
use crate::ui::m3e::shapes::{
    M3eShapeKind, ShapePolygon, morph_shapes, paint_morphed_artwork, rotate_polygon,
};
use crate::ui::state::{
    DownloadsUiState, HomeFeedState, PlayerBarActions, TrackDownloadStatus, ViewsActions,
    format_duration_ms,
};

pub const BENTO_COLS: u8 = 12;
pub const BENTO_GUTTER: f32 = 14.0;

pub const WIDGET_HERO_ART: &str = "hero_art";
pub const WIDGET_PLAYER_CONTROLS: &str = "player_controls";
pub const WIDGET_UP_NEXT: &str = "up_next";
pub const WIDGET_QUICK_PICKS: &str = "quick_picks";
pub const WIDGET_AUDIO_STATS: &str = "audio_stats";
pub const ALL_WIDGET_IDS: [&str; 5] = [
    WIDGET_HERO_ART,
    WIDGET_PLAYER_CONTROLS,
    WIDGET_UP_NEXT,
    WIDGET_QUICK_PICKS,
    WIDGET_AUDIO_STATS,
];

const MAX_BENTO_ROW: u8 = 24;
const CARD_CORNER_RADIUS: u8 = 24;
const CANVAS_OUTER_PADDING: i8 = 20;
const EDIT_HANDLE_HEIGHT: f32 = 28.0;
const QUICK_PICKS_LIMIT: usize = 12;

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
        WIDGET_AUDIO_STATS => WidgetBounds {
            min_w: 3,
            min_h: 1,
            max_w: 12,
            max_h: 4,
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
            placement(WIDGET_HERO_ART, 0, 0, 5, 5),
            placement(WIDGET_AUDIO_STATS, 0, 5, 5, 1),
            placement(WIDGET_PLAYER_CONTROLS, 5, 0, 7, 3),
            placement(WIDGET_UP_NEXT, 5, 3, 7, 3),
        ],
        "minimal_zen" => vec![
            placement(WIDGET_HERO_ART, 4, 0, 4, 4),
            placement(WIDGET_PLAYER_CONTROLS, 2, 4, 8, 2),
        ],
        _ => vec![
            placement(WIDGET_HERO_ART, 0, 0, 4, 4),
            placement(WIDGET_PLAYER_CONTROLS, 4, 0, 8, 3),
            placement(WIDGET_AUDIO_STATS, 4, 3, 8, 1),
            placement(WIDGET_UP_NEXT, 0, 4, 6, 2),
            placement(WIDGET_QUICK_PICKS, 6, 4, 6, 2),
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
}

#[derive(Debug, Clone)]
enum BentoDragOp {
    Move {
        widget_id: String,
        start: M3eWidgetPlacement,
        accum: Vec2,
    },
    Resize {
        widget_id: String,
        start: M3eWidgetPlacement,
        accum: Vec2,
    },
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
    transport_group: TransportGroupState,
    utility_group: UtilityGroupState,
    seekbar: SeekbarSpringState,
    up_next_flash: Spring1D,
    drag_op: Option<BentoDragOp>,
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
            transport_group: TransportGroupState::default(),
            utility_group: UtilityGroupState::default(),
            seekbar: SeekbarSpringState::default(),
            up_next_flash: Spring1D::new(0.0, FAST_EFFECTS),
            drag_op: None,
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
fn has_custom_fonts(ctx: &egui::Context) -> bool {
    ctx.fonts(|f| {
        f.families()
            .iter()
            .any(|fam| *fam == FontFamily::Name("semibold".into()))
    })
}

#[inline]
fn font_bold(ctx: &egui::Context, size: f32) -> FontId {
    if has_custom_fonts(ctx) {
        bold(size)
    } else {
        FontId::new(size, FontFamily::Proportional)
    }
}

#[inline]
fn font_semibold(ctx: &egui::Context, size: f32) -> FontId {
    if has_custom_fonts(ctx) {
        semibold(size)
    } else {
        FontId::new(size, FontFamily::Proportional)
    }
}

#[inline]
fn font_medium(ctx: &egui::Context, size: f32) -> FontId {
    if has_custom_fonts(ctx) {
        medium(size)
    } else {
        FontId::new(size, FontFamily::Proportional)
    }
}

#[inline]
fn font_regular(ctx: &egui::Context, size: f32) -> FontId {
    if has_custom_fonts(ctx) {
        regular(size)
    } else {
        FontId::new(size, FontFamily::Proportional)
    }
}

fn widget_label(lang: AppLanguage, id: &str) -> &'static str {
    match id {
        WIDGET_HERO_ART => m3e_text(lang, M3eTextKey::WidgetHeroArt),
        WIDGET_PLAYER_CONTROLS => m3e_text(lang, M3eTextKey::WidgetPlayerControls),
        WIDGET_UP_NEXT => m3e_text(lang, M3eTextKey::WidgetUpNext),
        WIDGET_QUICK_PICKS => m3e_text(lang, M3eTextKey::WidgetQuickPicks),
        WIDGET_AUDIO_STATS => m3e_text(lang, M3eTextKey::WidgetAudioStats),
        _ => "Widget",
    }
}

fn paint_tonal_chip(
    ui: &mut Ui,
    label: &str,
    bg: Color32,
    fg: Color32,
    accent_selected: bool,
) -> Response {
    let font = font_medium(ui.ctx(), 12.5);
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, fg);
    let size = vec2(galley.size().x + 22.0, 30.0);
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click());
    resp = resp.on_hover_cursor(CursorIcon::PointingHand);

    if ui.is_rect_visible(rect) {
        let rounding = CornerRadius::same(15);
        let painter = ui.painter();
        painter.rect_filled(rect, rounding, bg);
        if accent_selected {
            let dot_c = pos2(rect.left() + 10.0, rect.center().y);
            painter.circle_filled(dot_c, 2.5, fg);
        }
        let state_alpha = if resp.is_pointer_button_down_on() {
            0.12
        } else if resp.hovered() {
            0.08
        } else {
            0.0
        };
        if state_alpha > 0.0 {
            painter.rect_filled(rect, rounding, unorm_tint(fg, state_alpha));
        }
        let text_pos = pos2(
            rect.center().x - galley.size().x * 0.5 + if accent_selected { 3.0 } else { 0.0 },
            rect.center().y - galley.size().y * 0.5,
        );
        painter.galley(text_pos, galley, fg);
    }
    resp
}

fn render_edit_toolbar(
    ui: &mut Ui,
    config: &mut M3eConfig,
    bento: &mut BentoState,
    palette: &M3ePalette,
    lang: AppLanguage,
    out: &mut BentoRenderOutput,
) {
    let bar_rounding = CornerRadius::same(18);
    let bar_bg = palette.surface_container_low;

    egui::Frame::new()
        .fill(bar_bg)
        .corner_radius(bar_rounding)
        .inner_margin(egui::Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 6.0);

                ui.label(
                    RichText::new(m3e_text(lang, M3eTextKey::BentoPreset))
                        .font(font_semibold(ui.ctx(), 12.5))
                        .color(palette.on_surface_variant),
                );

                let presets = [
                    ("center_stage", m3e_text(lang, M3eTextKey::BentoCenterStage)),
                    ("editorial_split", m3e_text(lang, M3eTextKey::BentoEditorialSplit)),
                    ("minimal_zen", m3e_text(lang, M3eTextKey::BentoMinimalZen)),
                ];
                let active_preset = canonical_preset_id(&config.bento_preset);
                for (id, label) in presets {
                    let selected = active_preset == id;
                    let (bg, fg) = if selected {
                        (palette.secondary_container, palette.on_secondary_container)
                    } else {
                        (palette.surface_container_high, palette.on_surface)
                    };
                    if paint_tonal_chip(ui, label, bg, fg, selected).clicked() {
                        reset_layout_to_preset(config, id);
                        crate::ui::arrive::page(ui.ctx(), ui.input(|i| i.time));
                        out.config_changed = true;
                        out.needs_repaint = true;
                    }
                }

                ui.add_space(6.0);
                ui.label(
                    RichText::new(m3e_text(lang, M3eTextKey::WidgetCatalog))
                        .font(font_semibold(ui.ctx(), 12.5))
                        .color(palette.on_surface_variant),
                );

                let mut missing_any = false;
                for id in ALL_WIDGET_IDS {
                    if !config.bento_widgets.iter().any(|w| w.id == id) {
                        missing_any = true;
                        let chip_label = format!("+ {}", widget_label(lang, id));
                        if paint_tonal_chip(
                            ui,
                            &chip_label,
                            palette.tertiary_container,
                            palette.on_tertiary_container,
                            false,
                        )
                        .clicked()
                            && add_widget_from_catalog(&mut config.bento_widgets, id)
                        {
                            out.config_changed = true;
                        }
                    }
                }
                if !missing_any {
                    ui.label(
                        RichText::new(m3e_text(lang, M3eTextKey::AllWidgetsVisible))
                            .font(font_regular(ui.ctx(), 12.0))
                            .color(palette.on_surface_variant),
                    );
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if paint_tonal_chip(
                        ui,
                        m3e_text(lang, M3eTextKey::Done),
                        palette.primary,
                        palette.on_primary,
                        false,
                    )
                    .clicked()
                    {
                        bento.edit_mode = false;
                        bento.drag_op = None;
                    }

                    if paint_tonal_chip(
                        ui,
                        m3e_text(lang, M3eTextKey::ResetLayout),
                        palette.surface_container_high,
                        palette.on_surface,
                        false,
                    )
                    .clicked()
                    {
                        let preset = config.bento_preset.clone();
                        reset_layout_to_preset(config, &preset);
                        crate::ui::arrive::page(ui.ctx(), ui.input(|i| i.time));
                        out.config_changed = true;
                        out.needs_repaint = true;
                    }
                });
            });
        });
    ui.add_space(10.0);
}

fn placement_rect(
    grid_origin: Pos2,
    col_w: f32,
    row_h: f32,
    p: &M3eWidgetPlacement,
) -> Rect {
    let x = grid_origin.x + f32::from(p.col) * (col_w + BENTO_GUTTER);
    let y = grid_origin.y + f32::from(p.row) * (row_h + BENTO_GUTTER);
    let w = f32::from(p.w) * col_w + f32::from(p.w.saturating_sub(1)) * BENTO_GUTTER;
    let h = f32::from(p.h) * row_h + f32::from(p.h.saturating_sub(1)) * BENTO_GUTTER;
    Rect::from_min_size(pos2(x, y), vec2(w.max(1.0), h.max(1.0)))
}

fn paint_grid_guides(
    painter: &egui::Painter,
    grid_origin: Pos2,
    col_w: f32,
    row_h: f32,
    total_rows: u8,
    palette: &M3ePalette,
) {
    let guide_fill = unorm_tint(palette.outline_variant, 0.14);
    let rounding = CornerRadius::same(12);
    for row in 0..total_rows {
        for col in 0..BENTO_COLS {
            let x = grid_origin.x + f32::from(col) * (col_w + BENTO_GUTTER);
            let y = grid_origin.y + f32::from(row) * (row_h + BENTO_GUTTER);
            let r = Rect::from_min_size(pos2(x, y), vec2(col_w, row_h));
            painter.rect_filled(r, rounding, guide_fill);
        }
    }
}

pub fn render_bento_canvas(
    ui: &mut Ui,
    config: &mut M3eConfig,
    bento: &mut BentoState,
    mut input: BentoRenderInput<'_>,
) -> BentoRenderOutput {
    let _ = input.is_dark;
    let mut out = BentoRenderOutput::default();
    ensure_valid_widgets(config);

    let dt = ui.input(|i| i.stable_dt);
    if bento.up_next_flash.step(dt) {
        out.needs_repaint = true;
    }

    egui::Frame::new()
        .inner_margin(egui::Margin::same(CANVAS_OUTER_PADDING))
        .show(ui, |ui| {
            if bento.edit_mode {
                render_edit_toolbar(ui, config, bento, input.palette, input.lang, &mut out);
            } else if bento.drag_op.is_some() {
                bento.drag_op = None;
            }

            let avail_rect = ui.available_rect_before_wrap();
            let avail_h = avail_rect.height().max(120.0);
            let total_rows = config
                .bento_widgets
                .iter()
                .map(|w| w.row.saturating_add(w.h))
                .max()
                .unwrap_or(6)
                .max(6);
            let row_h = ((avail_h - 5.0 * BENTO_GUTTER) / 6.0).clamp(58.0, 128.0);
            let content_h = f32::from(total_rows) * row_h
                + f32::from(total_rows.saturating_sub(1)) * BENTO_GUTTER;

            let arrive_active = input.arrive_active;
            let mut render_grid = |ui: &mut Ui| {
                let card_since = if arrive_active {
                    crate::ui::arrive::group(
                        ui,
                        ("m3e_bento_cards", canonical_preset_id(&config.bento_preset)),
                    )
                } else {
                    None
                };

                let grid_w = ui.available_width().max(160.0);
                let col_w = ((grid_w - BENTO_GUTTER * f32::from(BENTO_COLS - 1))
                    / f32::from(BENTO_COLS))
                    .max(8.0);
                let (grid_rect, _) =
                    ui.allocate_exact_size(vec2(grid_w, content_h), Sense::hover());

                if bento.edit_mode && ui.is_rect_visible(grid_rect) {
                    paint_grid_guides(
                        ui.painter(),
                        grid_rect.min,
                        col_w,
                        row_h,
                        total_rows,
                        input.palette,
                    );
                }

                let mut remove_id: Option<String> = None;
                let can_remove = config.bento_widgets.len() > 1;
                let widget_count = config.bento_widgets.len();

                for idx in 0..widget_count {
                    let placement_snapshot = config.bento_widgets[idx].clone();
                    let widget_id = placement_snapshot.id.clone();
                    let widget_rect =
                        placement_rect(grid_rect.min, col_w, row_h, &placement_snapshot);
                    let rounding = CornerRadius::same(CARD_CORNER_RADIUS);

                    let card_bg = match widget_id.as_str() {
                        WIDGET_HERO_ART | WIDGET_AUDIO_STATS => input.palette.surface_container_low,
                        WIDGET_PLAYER_CONTROLS => input.palette.surface_container_high,
                        WIDGET_UP_NEXT | WIDGET_QUICK_PICKS => input.palette.surface_container,
                        _ => input.palette.surface_container_low,
                    };

                    let mut draw_card = |ui: &mut Ui| {
                        if ui.is_rect_visible(widget_rect) {
                            ui.painter().rect_filled(widget_rect, rounding, card_bg);
                            if widget_id == WIDGET_UP_NEXT && bento.up_next_flash.value > 0.01 {
                                let flash_alpha =
                                    (bento.up_next_flash.value * 0.20).clamp(0.0, 0.20);
                                ui.painter().rect_filled(
                                    widget_rect,
                                    rounding,
                                    unorm_tint(input.palette.primary, flash_alpha),
                                );
                            }
                        }

                        let pad = if bento.edit_mode { 14.0 } else { 18.0 };
                        let inner_top = if bento.edit_mode {
                            widget_rect.top() + EDIT_HANDLE_HEIGHT + 4.0
                        } else {
                            widget_rect.top() + pad
                        };
                        let inner_rect = Rect::from_min_max(
                            pos2(widget_rect.left() + pad, inner_top),
                            pos2(widget_rect.right() - pad, widget_rect.bottom() - pad),
                        );

                        if inner_rect.width() > 8.0 && inner_rect.height() > 8.0 {
                            ui.scope_builder(
                                UiBuilder::new()
                                    .id_salt(("bento_widget_content", &widget_id))
                                    .max_rect(inner_rect),
                                |ui| {
                                    ui.set_clip_rect(inner_rect.intersect(ui.clip_rect()));
                                    match widget_id.as_str() {
                                        WIDGET_HERO_ART => {
                                            render_hero_art(
                                                ui,
                                                config,
                                                bento,
                                                &mut input,
                                                &mut out,
                                            );
                                        }
                                        WIDGET_PLAYER_CONTROLS => {
                                            render_player_controls(
                                                ui,
                                                config,
                                                bento,
                                                &input,
                                                &mut out,
                                            );
                                        }
                                        WIDGET_UP_NEXT => {
                                            render_up_next(ui, &mut input, &mut out);
                                        }
                                        WIDGET_QUICK_PICKS => {
                                            render_quick_picks(ui, &mut input, &mut out);
                                        }
                                        WIDGET_AUDIO_STATS => {
                                            render_audio_stats(ui, &input);
                                        }
                                        _ => {}
                                    }
                                },
                            );
                        }

                        if bento.edit_mode {
                            render_widget_edit_chrome(
                                ui,
                                widget_rect,
                                &mut config.bento_widgets[idx],
                                can_remove,
                                col_w,
                                row_h,
                                bento,
                                input.palette,
                                input.lang,
                                &mut out,
                                &mut remove_id,
                            );
                        }
                    };

                    if arrive_active {
                        crate::ui::arrive::item(
                            ui,
                            card_since,
                            idx,
                            crate::ui::arrive::RISE,
                            draw_card,
                        );
                    } else {
                        draw_card(ui);
                    }
                }

                if let Some(id) = remove_id {
                    if remove_widget(&mut config.bento_widgets, &id) {
                        out.config_changed = true;
                    }
                }
            };

            if content_h > avail_h + 1.0 {
                show_vertical_scroll(ui, "bento_canvas_scroll", false, render_grid);
            } else {
                render_grid(ui);
            }
        });

    out
}

#[allow(clippy::too_many_arguments)]
fn render_widget_edit_chrome(
    ui: &mut Ui,
    widget_rect: Rect,
    widget: &mut M3eWidgetPlacement,
    can_remove: bool,
    col_w: f32,
    row_h: f32,
    bento: &mut BentoState,
    palette: &M3ePalette,
    lang: AppLanguage,
    out: &mut BentoRenderOutput,
    remove_id: &mut Option<String>,
) {
    let widget_id = widget.id.clone();
    let header_rect = Rect::from_min_max(
        pos2(widget_rect.left() + 8.0, widget_rect.top() + 4.0),
        pos2(widget_rect.right() - 8.0, widget_rect.top() + EDIT_HANDLE_HEIGHT),
    );
    let close_size = vec2(22.0, 22.0);
    let close_rect = Rect::from_center_size(
        pos2(header_rect.right() - 12.0, header_rect.center().y),
        close_size,
    );
    let drag_rect = Rect::from_min_max(
        header_rect.min,
        pos2((close_rect.left() - 6.0).max(header_rect.left() + 24.0), header_rect.bottom()),
    );

    if ui.is_rect_visible(header_rect) {
        ui.painter().rect_filled(
            header_rect,
            CornerRadius::same(12),
            unorm_tint(palette.surface_container_highest, 0.72),
        );
    }

    let drag_id = ui.id().with(("bento_drag_move", &widget_id));
    let drag_resp = ui.interact(drag_rect, drag_id, Sense::drag());
    let is_dragging_move = drag_resp.dragged();
    let drag_resp = drag_resp.on_hover_cursor(if is_dragging_move {
        CursorIcon::Grabbing
    } else {
        CursorIcon::Grab
    });

    if ui.is_rect_visible(drag_rect) {
        let painter = ui.painter();
        let dot_color = palette.on_surface_variant;
        let gx = drag_rect.left() + 10.0;
        let gy = drag_rect.center().y;
        for dx in [0.0_f32, 4.0, 8.0] {
            for dy in [-2.5_f32, 2.5] {
                painter.circle_filled(pos2(gx + dx, gy + dy), 1.1, dot_color);
            }
        }
        let title_galley = painter.layout_no_wrap(
            widget_label(lang, &widget_id).to_string(),
            font_semibold(ui.ctx(), 11.5),
            palette.on_surface,
        );
        painter.galley(
            pos2(gx + 16.0, drag_rect.center().y - title_galley.size().y * 0.5),
            title_galley,
            palette.on_surface,
        );
    }

    if drag_resp.drag_started() {
        bento.drag_op = Some(BentoDragOp::Move {
            widget_id: widget_id.clone(),
            start: widget.clone(),
            accum: Vec2::ZERO,
        });
    }
    if drag_resp.dragged() {
        if let Some(BentoDragOp::Move {
            widget_id: active_id,
            start,
            accum,
        }) = &mut bento.drag_op
        {
            if *active_id == widget_id {
                *accum += drag_resp.drag_delta();
                let step_x = (col_w + BENTO_GUTTER).max(1.0);
                let step_y = (row_h + BENTO_GUTTER).max(1.0);
                let d_col = (accum.x / step_x).round() as i32;
                let d_row = (accum.y / step_y).round() as i32;
                let next = move_widget_clamped(start, d_col, d_row);
                if next != *widget {
                    *widget = next;
                    out.config_changed = true;
                }
            }
        }
    } else if drag_resp.drag_stopped()
        && matches!(
            &bento.drag_op,
            Some(BentoDragOp::Move { widget_id: active_id, .. }) if active_id == &widget_id
        )
    {
        bento.drag_op = None;
    }

    if can_remove {
        let close_id = ui.id().with(("bento_remove_btn", &widget_id));
        let close_resp = ui
            .interact(close_rect, close_id, Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        if ui.is_rect_visible(close_rect) {
            let fg = if close_resp.hovered() {
                palette.on_error_container
            } else {
                palette.on_surface_variant
            };
            let bg = if close_resp.hovered() {
                palette.error_container
            } else {
                unorm_tint(palette.on_surface, 0.08)
            };
            ui.painter()
                .circle_filled(close_rect.center(), 9.5, bg);
            paint_icon(ui.painter(), IconKey::Close, close_rect.center(), 10.5, fg);
        }
        if close_resp.clicked() {
            *remove_id = Some(widget_id.clone());
        }
    }

    // Bottom-right resize handle + live monospace "w×h" badge.
    let badge_text = format!("{}×{}", widget.w, widget.h);
    let badge_galley = ui.painter().layout_no_wrap(
        badge_text,
        FontId::monospace(10.5),
        palette.on_secondary_container,
    );
    let handle_w = (badge_galley.size().x + 24.0).max(46.0);
    let handle_rect = Rect::from_min_max(
        pos2(
            (widget_rect.right() - handle_w - 6.0).max(widget_rect.left() + 6.0),
            (widget_rect.bottom() - 26.0).max(widget_rect.top() + 6.0),
        ),
        pos2(widget_rect.right() - 6.0, widget_rect.bottom() - 6.0),
    );
    let resize_id = ui.id().with(("bento_resize_handle", &widget_id));
    let resize_resp = ui
        .interact(handle_rect, resize_id, Sense::drag())
        .on_hover_cursor(CursorIcon::ResizeNwSe);

    if ui.is_rect_visible(handle_rect) {
        let painter = ui.painter();
        let pill_bg = if resize_resp.dragged() || resize_resp.hovered() {
            palette.primary_container
        } else {
            palette.secondary_container
        };
        let pill_fg = if resize_resp.dragged() || resize_resp.hovered() {
            palette.on_primary_container
        } else {
            palette.on_secondary_container
        };
        painter.rect_filled(handle_rect, CornerRadius::same(10), pill_bg);
        painter.galley(
            pos2(
                handle_rect.left() + 7.0,
                handle_rect.center().y - badge_galley.size().y * 0.5,
            ),
            badge_galley,
            pill_fg,
        );
        let br = pos2(handle_rect.right() - 5.0, handle_rect.bottom() - 5.0);
        painter.line_segment(
            [pos2(br.x - 6.0, br.y), pos2(br.x, br.y - 6.0)],
            Stroke::new(1.5_f32, pill_fg),
        );
        painter.line_segment(
            [pos2(br.x - 3.0, br.y), pos2(br.x, br.y - 3.0)],
            Stroke::new(1.5_f32, pill_fg),
        );
    }

    if resize_resp.drag_started() {
        bento.drag_op = Some(BentoDragOp::Resize {
            widget_id: widget_id.clone(),
            start: widget.clone(),
            accum: Vec2::ZERO,
        });
    }
    if resize_resp.dragged() {
        if let Some(BentoDragOp::Resize {
            widget_id: active_id,
            start,
            accum,
        }) = &mut bento.drag_op
        {
            if *active_id == widget_id {
                *accum += resize_resp.drag_delta();
                let step_x = (col_w + BENTO_GUTTER).max(1.0);
                let step_y = (row_h + BENTO_GUTTER).max(1.0);
                let d_w = (accum.x / step_x).round() as i32;
                let d_h = (accum.y / step_y).round() as i32;
                let next = resize_widget_clamped(start, d_w, d_h);
                if next != *widget {
                    *widget = next;
                    out.config_changed = true;
                }
            }
        }
    } else if resize_resp.drag_stopped()
        && matches!(
            &bento.drag_op,
            Some(BentoDragOp::Resize { widget_id: active_id, .. }) if active_id == &widget_id
        )
    {
        bento.drag_op = None;
    }
}

fn render_hero_art(
    ui: &mut Ui,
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

    let target_kind = if input.audio.is_playing {
        M3eShapeKind::from_id(&config.album_shape)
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
                if input.audio.is_playing {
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

    let dt = ui.input(|i| i.stable_dt);
    bento
        .hero_morph_spring
        .set_spec(SpringSpec::from_preset(config.motion_preset));
    if bento.hero_morph_spring.step(dt) {
        out.needs_repaint = true;
    }

    let mut poly = morph_shapes(
        &bento.hero_from_poly,
        &bento.hero_to_poly,
        bento.hero_morph_spring.value,
    );
    if input.audio.is_playing {
        if dt.is_finite() && dt > 0.0 {
            bento.hero_rotation_rad =
                (bento.hero_rotation_rad + dt * 7.0_f32.to_radians()).rem_euclid(TAU);
        }
        poly = rotate_polygon(&poly, bento.hero_rotation_rad);
        out.playing_motion_active = true;
    } else if bento.hero_rotation_rad != 0.0 {
        if bento.hero_morph_spring.is_settled() {
            bento.hero_rotation_rad = 0.0;
        } else {
            poly = rotate_polygon(&poly, bento.hero_rotation_rad);
        }
    }

    let avail = ui.available_rect_before_wrap();
    let art_dim = (avail.width().min(avail.height()) - 8.0)
        .max(32.0)
        .min(avail.width().min(avail.height()).max(32.0));
    let art_rect = Rect::from_center_size(avail.center(), Vec2::splat(art_dim));

    let art_resp = ui
        .interact(art_rect, ui.id().with("hero_art_click"), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    if art_resp.clicked() {
        out.player_actions.toggle_pause = true;
    }

    if ui.is_rect_visible(art_rect) {
        paint_morphed_artwork(
            ui.painter(),
            art_rect,
            &poly,
            tex_id,
            input.palette.primary_container,
            Color32::WHITE,
        );
        if tex_id.is_none() {
            let icon_sz = (art_dim * 0.28).clamp(20.0, 56.0);
            paint_icon(
                ui.painter(),
                IconKey::MusicNote,
                art_rect.center(),
                icon_sz,
                input.palette.on_primary_container,
            );
        }

        if input.audio.is_buffering {
            let elapsed = ui.input(|i| i.time);
            let loader_painted = m3e_buffer_loader(
                ui.painter(),
                art_rect.center(),
                48.0_f32.min(art_dim),
                true,
                elapsed,
                input.palette,
            );
            if loader_painted {
                out.needs_repaint = true;
            }
        }
    } else if input.audio.is_buffering {
        out.needs_repaint = true;
    }
}

fn paint_compact_icon_btn(
    ui: &mut Ui,
    size: Vec2,
    key: IconKey,
    icon_size: f32,
    bg: Color32,
    fg: Color32,
) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click());
    resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    if ui.is_rect_visible(rect) {
        let rounding = CornerRadius::same((rect.height() * 0.5).round().clamp(0.0, 255.0) as u8);
        let painter = ui.painter();
        painter.rect_filled(rect, rounding, bg);
        let state_alpha = if resp.is_pointer_button_down_on() {
            0.12
        } else if resp.hovered() {
            0.08
        } else {
            0.0
        };
        if state_alpha > 0.0 {
            painter.rect_filled(rect, rounding, unorm_tint(fg, state_alpha));
        }
        paint_icon(painter, key, rect.center(), icon_size, fg);
    }
    resp
}

fn render_volume_control(
    ui: &mut Ui,
    volume: f32,
    palette: &M3ePalette,
    bar_w: f32,
    out: &mut BentoRenderOutput,
) {
    let vol = if volume.is_finite() {
        volume.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let speaker_key = if vol <= 0.01 {
        IconKey::SpeakerMuted
    } else if vol < 0.5 {
        IconKey::SpeakerLow
    } else {
        IconKey::SpeakerHigh
    };
    if paint_compact_icon_btn(
        ui,
        vec2(26.0, 26.0),
        speaker_key,
        14.0,
        Color32::TRANSPARENT,
        palette.on_surface_variant,
    )
    .clicked()
    {
        out.player_actions.set_volume = Some(if vol <= 0.01 { 0.8 } else { 0.0 });
    }

    let (track_hit, mut track_resp) =
        ui.allocate_exact_size(vec2(bar_w.max(36.0), 22.0), Sense::click_and_drag());
    track_resp = track_resp.on_hover_cursor(CursorIcon::PointingHand);

    if (track_resp.dragged() || track_resp.clicked()) && track_hit.width() > 1.0 {
        if let Some(pos) = track_resp.interact_pointer_pos() {
            let p = ((pos.x - track_hit.left()) / track_hit.width()).clamp(0.0, 1.0);
            out.player_actions.set_volume = Some(p);
        }
    }

    if ui.is_rect_visible(track_hit) {
        let bar_rect = Rect::from_center_size(track_hit.center(), vec2(track_hit.width(), 6.0));
        let painter = ui.painter();
        painter.rect_filled(
            bar_rect,
            CornerRadius::same(3),
            palette.surface_container_highest,
        );
        let fill_w = (bar_rect.width() * vol).max(0.0);
        if fill_w > 0.5 {
            let fill_rect =
                Rect::from_min_size(bar_rect.min, vec2(fill_w, bar_rect.height()));
            painter.rect_filled(fill_rect, CornerRadius::same(3), palette.primary);
        }
    }

    ui.label(
        RichText::new(format!("{:.0}%", vol * 100.0))
            .font(FontId::monospace(11.0))
            .color(palette.on_surface_variant),
    );
}

fn render_player_controls(
    ui: &mut Ui,
    config: &mut M3eConfig,
    bento: &mut BentoState,
    input: &BentoRenderInput<'_>,
    out: &mut BentoRenderOutput,
) {
    let track = input
        .audio
        .active_track
        .as_ref()
        .or(input.audio.loading_track.as_ref());
    let is_liked = track.is_some_and(|t| input.liked_ids.contains(&t.id));
    let shuffle_on = input.audio.shuffle_enabled;
    let repeat_on = input.audio.repeat_mode != RepeatMode::Off;
    let queue_visible = config.bento_widgets.iter().any(|w| w.id == WIDGET_UP_NEXT);

    if !bento.synced_once {
        bento.transport_group =
            TransportGroupState::new([false, input.audio.is_playing, false], config.motion_preset);
        bento.utility_group = UtilityGroupState::new(
            [is_liked, shuffle_on, repeat_on, queue_visible],
            config.motion_preset,
        );
        bento.synced_once = true;
    }

    let avail = ui.available_rect_before_wrap();
    let compact_h = avail.height() < 156.0;
    let title_size = if compact_h { 20.0 } else { 25.0 };

    // 1. Track title + clickable artist.
    if let Some(t) = track {
        if avail.height() < 126.0 {
            ui.horizontal(|ui| {
                ui.add(
                    egui::Label::new(
                        RichText::new(&t.title)
                            .font(font_bold(ui.ctx(), title_size))
                            .color(input.palette.on_surface),
                    )
                    .truncate(),
                );
                ui.add_space(6.0);
                let artist_resp = ui
                    .add(
                        egui::Label::new(
                            RichText::new(&t.artist)
                                .font(font_medium(ui.ctx(), 14.0))
                                .color(input.palette.on_surface_variant),
                        )
                        .truncate()
                        .sense(Sense::click()),
                    )
                    .on_hover_cursor(CursorIcon::PointingHand);
                if artist_resp.clicked() {
                    out.player_actions.open_artist =
                        Some((t.artist.clone(), t.permalink_url.clone()));
                }
            });
        } else {
            ui.add(
                egui::Label::new(
                    RichText::new(&t.title)
                        .font(font_bold(ui.ctx(), title_size))
                        .color(input.palette.on_surface),
                )
                .truncate(),
            );
            ui.add_space(2.0);
            let artist_resp = ui
                .add(
                    egui::Label::new(
                        RichText::new(&t.artist)
                            .font(font_medium(ui.ctx(), 14.0))
                            .color(input.palette.on_surface_variant),
                    )
                    .truncate()
                    .sense(Sense::click()),
                )
                .on_hover_cursor(CursorIcon::PointingHand);
            if artist_resp.clicked() {
                out.player_actions.open_artist =
                    Some((t.artist.clone(), t.permalink_url.clone()));
            }
        }
    } else {
        ui.add(
            egui::Label::new(
                RichText::new(m3e_text(input.lang, M3eTextKey::NoTrackPlaying))
                    .font(font_bold(ui.ctx(), title_size))
                    .color(input.palette.on_surface_variant),
            )
            .truncate(),
        );
    }

    ui.add_space(if compact_h { 4.0 } else { 8.0 });

    // 2. Expressive Wavy Seekbar + monospace tabular-nums elapsed/total timestamps.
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
        input.palette,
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
                .color(input.palette.on_surface_variant),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(
                RichText::new(format_duration_ms(dur_ms))
                    .font(FontId::monospace(12.0))
                    .color(input.palette.on_surface_variant),
            );
        });
    });

    ui.add_space(if compact_h { 4.0 } else { 8.0 });

    // 3. Connected M3E Transport & Utility button groups + inline or stacked volume bar.
    let transport_h = if compact_h { 38.0 } else { 44.0 };
    let util_h = if compact_h { 32.0 } else { 36.0 };
    let wide_vol = avail.width() >= 530.0;
    let same_row_groups = avail.width() >= 340.0;

    if same_row_groups {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            render_transport_controls(ui, config, bento, input, transport_h, out);
            render_utility_controls(
                ui,
                config,
                bento,
                input,
                track,
                [is_liked, shuffle_on, repeat_on, queue_visible],
                util_h,
                out,
            );
            if wide_vol {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    render_volume_control(ui, input.audio.volume, input.palette, 68.0, out);
                });
            }
        });
    } else {
        ui.horizontal(|ui| {
            render_transport_controls(ui, config, bento, input, transport_h, out);
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            render_utility_controls(
                ui,
                config,
                bento,
                input,
                track,
                [is_liked, shuffle_on, repeat_on, queue_visible],
                util_h,
                out,
            );
        });
    }

    if !wide_vol && ui.available_height() >= 24.0 {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let vol_w = (ui.available_width() - 80.0).clamp(42.0, 140.0);
            render_volume_control(ui, input.audio.volume, input.palette, vol_w, out);
        });
    }
}

fn render_transport_controls(
    ui: &mut Ui,
    config: &M3eConfig,
    bento: &mut BentoState,
    input: &BentoRenderInput<'_>,
    transport_h: f32,
    out: &mut BentoRenderOutput,
) {
    let t_out = m3e_transport_button_group(
        ui,
        input.audio.is_playing,
        transport_h,
        input.palette,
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
}

#[allow(clippy::too_many_arguments)]
fn render_utility_controls(
    ui: &mut Ui,
    config: &mut M3eConfig,
    bento: &mut BentoState,
    input: &BentoRenderInput<'_>,
    track: Option<&Track>,
    states: [bool; 4],
    util_h: f32,
    out: &mut BentoRenderOutput,
) {
    let u_out = m3e_utility_button_group(
        ui,
        states,
        input.audio.repeat_mode == RepeatMode::One,
        util_h,
        input.palette,
        config.motion_preset,
        &mut bento.utility_group,
    );
    out.needs_repaint |= u_out.needs_repaint;
    if u_out.toggle_like {
        if let Some(t) = track {
            out.player_actions.toggle_like_track = Some(t.clone());
        }
    }
    if u_out.toggle_shuffle {
        out.player_actions.toggle_shuffle = true;
    }
    if u_out.cycle_repeat {
        out.player_actions.cycle_repeat = true;
    }
    if u_out.toggle_queue {
        if states[3] {
            bento.up_next_flash.value = 1.0;
            bento.up_next_flash.velocity = 0.0;
            bento.up_next_flash.set_target(0.0);
            out.needs_repaint = true;
        } else if add_widget_from_catalog(&mut config.bento_widgets, WIDGET_UP_NEXT) {
            out.config_changed = true;
        }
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
            14.0,
            palette.on_surface_variant,
        );
    }
}

fn paint_count_pill(ui: &mut Ui, count: usize, bg: Color32, fg: Color32) {
    egui::Frame::new()
        .fill(bg)
        .corner_radius(CornerRadius::same(11))
        .inner_margin(egui::Margin::symmetric(9, 2))
        .show(ui, |ui| {
            ui.label(
                RichText::new(format!("{count}"))
                    .font(FontId::monospace(12.0))
                    .color(fg),
            );
        });
}

fn render_up_next(
    ui: &mut Ui,
    input: &mut BentoRenderInput<'_>,
    out: &mut BentoRenderOutput,
) {
    let palette = input.palette;
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(m3e_text(input.lang, M3eTextKey::WidgetUpNext))
                .font(font_semibold(ui.ctx(), 15.0))
                .color(palette.on_surface),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            paint_count_pill(
                ui,
                input.audio.queue.len(),
                palette.secondary_container,
                palette.on_secondary_container,
            );
        });
    });
    ui.add_space(8.0);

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
            let row_h = 50.0;
            let (row_rect, _) = ui.allocate_exact_size(vec2(row_w, row_h), Sense::hover());

            let remove_rect = if !is_active {
                Some(Rect::from_center_size(
                    pos2(row_rect.right() - 18.0, row_rect.center().y),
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
                .interact(
                    click_rect,
                    ui.id().with(("bento_queue_row", idx)),
                    Sense::click(),
                )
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

            if ui.is_rect_visible(row_rect) {
                let rounding = CornerRadius::same(14);
                let row_bg = if is_active {
                    palette.secondary_container
                } else if row_resp.hovered() {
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
                    vec2(36.0, 36.0),
                );
                paint_track_thumb(
                    ui,
                    thumb_rect,
                    track.artwork_url.as_deref(),
                    input.artwork,
                    palette,
                );

                let right_pad = if remove_rect.is_some() { 36.0 } else { 10.0 };
                let text_left = thumb_rect.right() + 10.0;
                let text_right = (row_rect.right() - right_pad).max(text_left + 16.0);
                let text_rect = Rect::from_min_max(
                    pos2(text_left, row_rect.top() + 7.0),
                    pos2(text_right, row_rect.bottom() - 7.0),
                );

                ui.scope_builder(
                    UiBuilder::new()
                        .id_salt(("bento_queue_txt", idx))
                        .max_rect(text_rect),
                    |ui| {
                        ui.set_clip_rect(text_rect.intersect(ui.clip_rect()));
                        ui.add(
                            egui::Label::new(
                                RichText::new(&track.title)
                                    .font(font_medium(ui.ctx(), 13.0))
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

                if let (Some(rr), Some(r_resp)) = (remove_rect, remove_resp.as_ref()) {
                    if r_resp.hovered() {
                        ui.painter().circle_filled(
                            rr.center(),
                            11.0,
                            unorm_tint(palette.on_surface, 0.10),
                        );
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
        }
    });
}

fn collect_quick_picks(
    home_feed: &HomeFeedState,
    liked_tracks: &[Track],
    history: &[PlayHistoryEntry],
) -> Vec<Track> {
    let mut seen = HashSet::new();
    let mut picks = Vec::with_capacity(QUICK_PICKS_LIMIT);

    for t in &home_feed.quick_picks {
        if picks.len() >= QUICK_PICKS_LIMIT {
            return picks;
        }
        if seen.insert(t.id) {
            picks.push(t.clone());
        }
    }
    for t in liked_tracks {
        if picks.len() >= QUICK_PICKS_LIMIT {
            return picks;
        }
        if seen.insert(t.id) {
            picks.push(t.clone());
        }
    }
    for entry in history {
        if picks.len() >= QUICK_PICKS_LIMIT {
            return picks;
        }
        if seen.insert(entry.track_id) {
            picks.push(entry.to_track());
        }
    }
    picks
}

fn render_quick_picks(
    ui: &mut Ui,
    input: &mut BentoRenderInput<'_>,
    out: &mut BentoRenderOutput,
) {
    let palette = input.palette;
    let picks = collect_quick_picks(input.home_feed, input.liked_tracks, input.history);

    ui.horizontal(|ui| {
        ui.label(
            RichText::new(m3e_text(input.lang, M3eTextKey::WidgetQuickPicks))
                .font(font_semibold(ui.ctx(), 15.0))
                .color(palette.on_surface),
        );
        if !picks.is_empty() {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                paint_count_pill(
                    ui,
                    picks.len(),
                    palette.tertiary_container,
                    palette.on_tertiary_container,
                );
            });
        }
    });
    ui.add_space(8.0);

    if picks.is_empty() {
        ui.centered_and_justified(|ui| {
            ui.label(
                RichText::new(m3e_text(input.lang, M3eTextKey::NoTracksYet))
                    .font(font_regular(ui.ctx(), 13.0))
                    .color(palette.on_surface_variant),
            );
        });
        return;
    }

    show_vertical_scroll(ui, "bento_quick_picks_scroll", false, |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        for (idx, track) in picks.iter().enumerate() {
            let row_w = ui.available_width().max(40.0);
            let row_h = 50.0;
            let (row_rect, row_resp) =
                ui.allocate_exact_size(vec2(row_w, row_h), Sense::click());
            let row_resp = row_resp.on_hover_cursor(CursorIcon::PointingHand);
            if row_resp.clicked() {
                out.view_actions.set_queue_and_play = Some((picks.clone(), idx));
            }

            if ui.is_rect_visible(row_rect) {
                if row_resp.hovered() {
                    ui.painter().rect_filled(
                        row_rect,
                        CornerRadius::same(14),
                        unorm_tint(palette.on_surface, 0.06),
                    );
                }
                let thumb_rect = Rect::from_center_size(
                    pos2(row_rect.left() + 26.0, row_rect.center().y),
                    vec2(36.0, 36.0),
                );
                paint_track_thumb(
                    ui,
                    thumb_rect,
                    track.artwork_url.as_deref(),
                    input.artwork,
                    palette,
                );

                let text_left = thumb_rect.right() + 10.0;
                let text_right = (row_rect.right() - 10.0).max(text_left + 16.0);
                let text_rect = Rect::from_min_max(
                    pos2(text_left, row_rect.top() + 7.0),
                    pos2(text_right, row_rect.bottom() - 7.0),
                );
                ui.scope_builder(
                    UiBuilder::new()
                        .id_salt(("bento_picks_txt", idx))
                        .max_rect(text_rect),
                    |ui| {
                        ui.set_clip_rect(text_rect.intersect(ui.clip_rect()));
                        ui.add(
                            egui::Label::new(
                                RichText::new(&track.title)
                                    .font(font_medium(ui.ctx(), 13.0))
                                    .color(palette.on_surface),
                            )
                            .truncate(),
                        );
                        ui.add(
                            egui::Label::new(
                                RichText::new(&track.artist)
                                    .font(font_regular(ui.ctx(), 11.5))
                                    .color(palette.on_surface_variant),
                            )
                            .truncate(),
                        );
                    },
                );
            }
        }
    });
}

fn codec_label(track: Option<&Track>) -> &'static str {
    let Some(track) = track else {
        return "Idle";
    };
    if track.transcodings.is_empty() {
        return "Idle";
    }
    let has_opus = track.transcodings.iter().any(|t| {
        t.mime_type.to_ascii_lowercase().contains("opus")
            || t.preset
                .as_deref()
                .is_some_and(|p| p.to_ascii_lowercase().contains("opus"))
    });
    if has_opus {
        return "Opus";
    }
    let has_mp3 = track.transcodings.iter().any(|t| {
        let mime = t.mime_type.to_ascii_lowercase();
        mime.contains("mpeg") || mime.contains("mp3")
    });
    if has_mp3 {
        return "MP3";
    }
    if track
        .transcodings
        .iter()
        .any(|t| t.protocol == StreamProtocol::Hls)
    {
        "HLS"
    } else {
        "Progressive"
    }
}

fn eq_label(dsp: &AudioDspConfig, lang: AppLanguage) -> String {
    let mut parts = Vec::with_capacity(3);
    parts.push(if dsp.eq_enabled {
        tr(lang, "Bật", "On")
    } else {
        tr(lang, "Tắt", "Off")
    });
    if dsp.eq_no_clip {
        parts.push("NoClip");
    }
    if dsp.dynamic_loudness {
        parts.push("Loudness");
    }
    parts.join(" · ")
}

fn crossfade_label(crossfade_ms: u32, style: CrossfadeStyle) -> String {
    let style_str = match style {
        CrossfadeStyle::AutoDj => "AutoDJ",
        CrossfadeStyle::Smooth => "Smooth",
        CrossfadeStyle::Linear => "Linear",
    };
    format!("{:.1}s · {}", f64::from(crossfade_ms) / 1000.0, style_str)
}

fn paint_stat_pill(ui: &mut Ui, text: &str, bg: Color32, fg: Color32) {
    egui::Frame::new()
        .fill(bg)
        .corner_radius(CornerRadius::same(12))
        .inner_margin(egui::Margin::symmetric(9, 3))
        .show(ui, |ui| {
            ui.label(
                RichText::new(text)
                    .font(FontId::monospace(11.5))
                    .color(fg),
            );
        });
}

fn render_audio_stats(ui: &mut Ui, input: &BentoRenderInput<'_>) {
    let palette = input.palette;
    let track = input
        .audio
        .active_track
        .as_ref()
        .or(input.audio.loading_track.as_ref());

    let stream_val = codec_label(track);
    let eq_val = eq_label(input.dsp, input.lang);
    let xfade_val = crossfade_label(input.audio.crossfade_ms, input.audio.crossfade_style);
    let (badge_text, is_offline) = match track.map(|t| input.downloads.status_of(t.id)) {
        Some(TrackDownloadStatus::Downloaded) => {
            (m3e_text(input.lang, M3eTextKey::OfflineBadge).to_string(), true)
        }
        Some(TrackDownloadStatus::Downloading { progress }) => (
            format!(
                "{} {:.0}%",
                tr(input.lang, "Tải", "DL"),
                (progress * 100.0).clamp(0.0, 100.0)
            ),
            false,
        ),
        _ => (m3e_text(input.lang, M3eTextKey::OnlineBadge).to_string(), false),
    };

    let (badge_bg, badge_fg) = if is_offline {
        (palette.primary_container, palette.on_primary_container)
    } else {
        (palette.secondary_container, palette.on_secondary_container)
    };

    let stat_pills = [
        (
            m3e_text(input.lang, M3eTextKey::CodecStream),
            stream_val,
            palette.primary_container,
            palette.on_primary_container,
        ),
        (
            m3e_text(input.lang, M3eTextKey::EqPreset),
            eq_val.as_str(),
            palette.secondary_container,
            palette.on_secondary_container,
        ),
        (
            m3e_text(input.lang, M3eTextKey::Crossfade),
            xfade_val.as_str(),
            palette.tertiary_container,
            palette.on_tertiary_container,
        ),
    ];

    let avail = ui.available_rect_before_wrap();
    let horizontal_mode = avail.height() < 92.0 && avail.width() > 240.0;

    if horizontal_mode {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
            ui.label(
                RichText::new(m3e_text(input.lang, M3eTextKey::WidgetAudioStats))
                    .font(font_semibold(ui.ctx(), 13.0))
                    .color(palette.on_surface),
            );
            for (k, v, bg, fg) in stat_pills {
                paint_stat_pill(ui, &format!("{k}: {v}"), bg, fg);
            }
            paint_stat_pill(ui, &badge_text, badge_bg, badge_fg);
        });
        return;
    }

    ui.horizontal(|ui| {
        ui.label(
            RichText::new(m3e_text(input.lang, M3eTextKey::WidgetAudioStats))
                .font(font_semibold(ui.ctx(), 14.5))
                .color(palette.on_surface),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            paint_stat_pill(ui, &badge_text, badge_bg, badge_fg);
        });
    });
    ui.add_space(6.0);

    for (k, v, bg, fg) in stat_pills {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(k)
                    .font(font_regular(ui.ctx(), 12.0))
                    .color(palette.on_surface_variant),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                paint_stat_pill(ui, v, bg, fg);
            });
        });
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
                assert!(
                    w.w >= bounds.min_w && w.w <= bounds.max_w,
                    "{preset_id}: widget {} w={} outside {}..={}",
                    w.id,
                    w.w,
                    bounds.min_w,
                    bounds.max_w
                );
                assert!(
                    w.h >= bounds.min_h && w.h <= bounds.max_h,
                    "{preset_id}: widget {} h={} outside {}..={}",
                    w.id,
                    w.h,
                    bounds.min_h,
                    bounds.max_h
                );
                assert!(
                    w.col + w.w <= BENTO_COLS,
                    "{preset_id}: widget {} exceeds 12 cols ({} + {})",
                    w.id,
                    w.col,
                    w.w
                );
                for other in &widgets[i + 1..] {
                    assert!(
                        !placements_overlap(w, other),
                        "{preset_id}: widgets {} and {} overlap",
                        w.id,
                        other.id
                    );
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

        let moved_right = move_widget_clamped(&p, 50, 0);
        assert_eq!(moved_right.col, BENTO_COLS - p.w);
        assert_eq!(moved_right.col + moved_right.w, BENTO_COLS);

        let moved_left_top = move_widget_clamped(&p, -20, -20);
        assert_eq!(moved_left_top.col, 0);
        assert_eq!(moved_left_top.row, 0);

        let shrunk = resize_widget_clamped(&p, -20, -20);
        assert_eq!(shrunk.w, bounds.min_w);
        assert_eq!(shrunk.h, bounds.min_h);

        let grown = resize_widget_clamped(&p, 30, 30);
        assert_eq!(grown.w, BENTO_COLS - p.col);
        assert!(grown.col + grown.w <= BENTO_COLS);
        assert_eq!(grown.h, bounds.max_h);
    }

    #[test]
    fn remove_add_from_catalog_and_reset_layout_are_deterministic() {
        let mut cfg = M3eConfig::default();
        ensure_valid_widgets(&mut cfg);
        assert_eq!(cfg.bento_widgets.len(), 5);

        assert!(remove_widget(&mut cfg.bento_widgets, WIDGET_UP_NEXT));
        assert!(!remove_widget(&mut cfg.bento_widgets, WIDGET_UP_NEXT));
        assert!(!cfg.bento_widgets.iter().any(|w| w.id == WIDGET_UP_NEXT));

        assert!(add_widget_from_catalog(&mut cfg.bento_widgets, WIDGET_UP_NEXT));
        assert!(!add_widget_from_catalog(&mut cfg.bento_widgets, WIDGET_UP_NEXT));
        assert!(!add_widget_from_catalog(&mut cfg.bento_widgets, "nonexistent"));

        let added = cfg
            .bento_widgets
            .iter()
            .find(|w| w.id == WIDGET_UP_NEXT)
            .expect("re-added up_next");
        assert!(added.col + added.w <= BENTO_COLS);

        reset_layout_to_preset(&mut cfg, "editorial_split");
        assert_eq!(cfg.bento_preset, "editorial_split");
        assert_eq!(cfg.bento_widgets, preset_widgets("editorial_split"));
    }

    #[test]
    fn settled_paused_bento_canvas_reports_zero_idle_repaint() {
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

        for frame in 0..2 {
            let _ = ctx.run(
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

        assert!(
            !first_repaint && !first_motion,
            "initial settled paused bento canvas must report needs_repaint == false && playing_motion_active == false"
        );
        assert!(
            !second_repaint && !second_motion,
            "subsequent settled paused bento canvas must report needs_repaint == false && playing_motion_active == false"
        );
    }

    #[test]
    fn playing_bento_canvas_rotates_hero_and_settles_on_pause() {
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
        for frame in 0..8 {
            time_secs += 0.033;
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
                    });
                },
            );
            assert!(last_motion, "playing frame {frame} must report playing_motion_active == true");
            if frame >= 1 {
                assert!(
                    bento.hero_rotation_rad > prev_rot,
                    "hero_rotation_rad must advance smoothly while playing (frame {frame}: {} <= {})",
                    bento.hero_rotation_rad,
                    prev_rot
                );
            }
            prev_rot = bento.hero_rotation_rad;
        }
        assert!(bento.hero_rotation_rad > 0.0);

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

        assert!(
            !last_motion,
            "paused bento canvas must report playing_motion_active == false"
        );
        assert!(
            !last_repaint,
            "paused bento canvas must settle to needs_repaint == false"
        );
    }
}
