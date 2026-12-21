//! Material 3 Expressive (M3E) 12x8 Freeform Dot-Grid Canvas & Upright Morph Art (Wave UI-1f).
//!
//! - Real `12 cols x 8 rows` `BentoCardLayout` Grid Canvas with collision enforcement
//! - Clean dot-grid matrix (`• • •`), `1 px` hairline outlines, corner hide/resize handles,
//!   direct body drag-to-move, and corner drag-to-resize
//! - Upright (`0.0 deg`) event-driven M3E shape morphing Album Art (`Squircle` paused ->
//!   7-shape expressive cycle on play/track-change, zero continuous spin, zero crop)
//! - Adaptive Compact Player Card (`row_span == 3` / compact window) preventing clipping

use std::collections::HashSet;

use bong::audio::AudioState;
use bong::config::{
    AppLanguage, AudioDspConfig, DEFAULT_M3E_BENTO_PRESET, M3E_CARD_RADIUS_MAX,
    M3E_CARD_RADIUS_MIN, M3E_GRID_ROWS, M3eConfig, M3eWidgetPlacement,
};
use bong::models::{CrossfadeStyle, PlayHistoryEntry, RepeatMode, StreamProtocol, Track};
use egui::{
    Align, Color32, CornerRadius, CursorIcon, FontFamily, FontId, Layout, Margin, Pos2, Rect,
    Response, RichText, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2, pos2, vec2,
};

use crate::ui::artwork::ArtworkCache;
use crate::ui::classic::vector::{IconKey, paint_icon};
use crate::ui::color::unorm_tint;
use crate::ui::fonts::{bold, m3e_body, m3e_display, m3e_medium, m3e_semibold, medium, regular, semibold};
use crate::ui::i18n::{M3eTextKey, m3e_text};
use crate::ui::m3e::color::M3ePalette;
use crate::ui::m3e::controls::{
    SeekbarSpringState, SegmentedControlState, SquircleToggleState, TransportGroupState,
    concentric_corner_radius, concentric_radius, m3e_buffer_loader, m3e_codec_chip,
    m3e_expressive_seekbar, m3e_pill_action_button, m3e_pill_volume_slider,
    m3e_segmented_control, m3e_squircle_icon_button, m3e_transport_button_group,
    m3e_vertical_scroll,
};
use crate::ui::m3e::motion::{FAST_EFFECTS, FAST_SPATIAL, Spring1D, SpringSpec};
use crate::ui::m3e::shapes::{
    HoverMorphTileState, M3eShapeKind, PLAYING_DISC_MORPH_SHAPES, ShapePolygon, morph_shapes,
    paint_hover_morph_tile, paint_morphed_artwork, paint_shape_shadow,
};
use crate::ui::seek_wheel::SeekWheel;
use crate::ui::state::{
    DownloadsUiState, HomeFeedState, PlayerBarActions, TrackDownloadStatus, ViewsActions,
    format_duration_ms,
};
use crate::ui::volume_wheel::VolumeWheel;

pub const BENTO_COLS: u8 = 12;
pub const BENTO_ROWS: u8 = M3E_GRID_ROWS;
pub const BENTO_GUTTER: f32 = 14.0;
pub const HERO_ART_ROTATION_DEG: f32 = 0.0;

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

const QUICK_PICKS_LIMIT: usize = 8;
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
            min_w: 2,
            min_h: 2,
            max_w: BENTO_COLS,
            max_h: BENTO_ROWS,
        },
        WIDGET_PLAYER_CONTROLS => WidgetBounds {
            min_w: 4,
            min_h: 3,
            max_w: BENTO_COLS,
            max_h: BENTO_ROWS,
        },
        WIDGET_QUICK_PICKS => WidgetBounds {
            min_w: 3,
            min_h: 2,
            max_w: BENTO_COLS,
            max_h: BENTO_ROWS,
        },
        WIDGET_UP_NEXT => WidgetBounds {
            min_w: 3,
            min_h: 3,
            max_w: BENTO_COLS,
            max_h: BENTO_ROWS,
        },
        _ => WidgetBounds {
            min_w: 2,
            min_h: 2,
            max_w: BENTO_COLS,
            max_h: BENTO_ROWS,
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
        visible: true,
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
            placement(WIDGET_PLAYER_CONTROLS, 0, 4, 6, 4),
            placement(WIDGET_UP_NEXT, 6, 0, 6, 8),
        ],
        "minimal_zen" => vec![
            placement(WIDGET_HERO_ART, 3, 0, 6, 4),
            placement(WIDGET_PLAYER_CONTROLS, 2, 4, 8, 4),
        ],
        _ => vec![
            placement(WIDGET_HERO_ART, 0, 0, 6, 4),
            placement(WIDGET_PLAYER_CONTROLS, 0, 4, 6, 4),
            placement(WIDGET_QUICK_PICKS, 6, 0, 6, 3),
            placement(WIDGET_UP_NEXT, 6, 3, 6, 5),
        ],
    }
}

pub fn clamp_placement(p: &M3eWidgetPlacement) -> M3eWidgetPlacement {
    let bounds = widget_bounds(&p.id);
    let min_w = bounds.min_w.clamp(1, BENTO_COLS);
    let max_w = bounds.max_w.clamp(min_w, BENTO_COLS);
    let w = p.w.clamp(min_w, max_w);
    let col = p.col.min(BENTO_COLS.saturating_sub(w));

    let min_h = bounds.min_h.clamp(1, BENTO_ROWS);
    let max_h = bounds.max_h.clamp(min_h, BENTO_ROWS);
    let h = p.h.clamp(min_h, max_h);
    let row = p.row.min(BENTO_ROWS.saturating_sub(h));

    M3eWidgetPlacement {
        id: p.id.clone(),
        col,
        row,
        w,
        h,
        visible: p.visible,
    }
}

fn placements_overlap(a: &M3eWidgetPlacement, b: &M3eWidgetPlacement) -> bool {
    let ax2 = a.col.saturating_add(a.w);
    let ay2 = a.row.saturating_add(a.h);
    let bx2 = b.col.saturating_add(b.w);
    let by2 = b.row.saturating_add(b.h);
    a.col < bx2 && ax2 > b.col && a.row < by2 && ay2 > b.row
}

/// Returns `true` if `candidate` overlaps any other visible widget in `widgets` (excluding `idx`).
pub fn overlaps_other(
    widgets: &[M3eWidgetPlacement],
    idx: usize,
    candidate: &M3eWidgetPlacement,
) -> bool {
    widgets
        .iter()
        .enumerate()
        .any(|(i, other)| i != idx && other.visible && placements_overlap(candidate, other))
}

fn find_free_slot(
    widgets: &[M3eWidgetPlacement],
    exclude_idx: Option<usize>,
    id: &str,
    pref: &M3eWidgetPlacement,
) -> Option<M3eWidgetPlacement> {
    let base = clamp_placement(pref);
    let overlaps = |cand: &M3eWidgetPlacement| -> bool {
        widgets.iter().enumerate().any(|(i, other)| {
            Some(i) != exclude_idx && other.visible && placements_overlap(cand, other)
        })
    };
    if !overlaps(&base) {
        return Some(base);
    }
    let bounds = widget_bounds(id);
    for (w, h) in [(base.w, base.h), (bounds.min_w, bounds.min_h)] {
        let max_col = BENTO_COLS.saturating_sub(w);
        let max_row = BENTO_ROWS.saturating_sub(h);
        for row in 0..=max_row {
            for col in 0..=max_col {
                let cand = clamp_placement(&placement(id, col, row, w, h));
                if !overlaps(&cand) {
                    return Some(cand);
                }
            }
        }
    }
    None
}

pub fn ensure_valid_widgets(config: &mut M3eConfig) {
    if config.bento_preset.trim().is_empty() {
        config.bento_preset = DEFAULT_M3E_BENTO_PRESET.to_string();
    }
    let mut seen = HashSet::new();
    let mut valid = Vec::with_capacity(ALL_WIDGET_IDS.len());
    for w in &config.bento_widgets {
        if ALL_WIDGET_IDS.contains(&w.id.as_str()) && seen.insert(w.id.clone()) {
            valid.push(clamp_placement(w));
        }
    }

    // Ensure core disc & player widgets are always present and visible.
    let defaults = preset_widgets("center_stage");
    let has_overlap = valid.iter().enumerate().any(|(i, a)| {
        a.visible
            && valid
                .iter()
                .enumerate()
                .skip(i + 1)
                .any(|(_, b)| b.visible && placements_overlap(a, b))
    });
    if valid.is_empty() || has_overlap {
        valid = preset_widgets(&config.bento_preset);
    }

    for core_id in [WIDGET_HERO_ART, WIDGET_PLAYER_CONTROLS] {
        if let Some(pos) = valid.iter().position(|w| w.id == core_id) {
            valid[pos].visible = true;
        } else if let Some(def) = defaults.iter().find(|w| w.id == core_id) {
            if let Some(slot) = find_free_slot(&valid, None, core_id, def) {
                valid.push(slot);
            } else {
                valid = defaults.clone();
                break;
            }
        }
    }

    // Sync optional widgets with config booleans (`show_recent_widget` / `show_queue_widget`).
    let sync_optional = |valid: &mut Vec<M3eWidgetPlacement>, id: &str, want_visible: bool| {
        if let Some(idx) = valid.iter().position(|w| w.id == id) {
            if want_visible && !valid[idx].visible {
                let current = valid[idx].clone();
                if let Some(slot) = find_free_slot(valid, Some(idx), id, &current) {
                    valid[idx] = slot;
                    valid[idx].visible = true;
                }
            } else {
                valid[idx].visible = want_visible;
            }
        } else if want_visible {
            if let Some(def) = defaults.iter().find(|w| w.id == id) {
                if let Some(slot) = find_free_slot(valid, None, id, def) {
                    valid.push(slot);
                }
            }
        }
    };
    sync_optional(&mut valid, WIDGET_QUICK_PICKS, config.show_recent_widget);
    sync_optional(&mut valid, WIDGET_UP_NEXT, config.show_queue_widget);

    config.show_recent_widget = valid
        .iter()
        .find(|w| w.id == WIDGET_QUICK_PICKS)
        .is_some_and(|w| w.visible);
    config.show_queue_widget = valid
        .iter()
        .find(|w| w.id == WIDGET_UP_NEXT)
        .is_some_and(|w| w.visible);
    config.bento_widgets = valid;
}

pub fn move_widget_clamped(p: &M3eWidgetPlacement, d_col: i32, d_row: i32) -> M3eWidgetPlacement {
    let base = clamp_placement(p);
    let max_col = i32::from(BENTO_COLS.saturating_sub(base.w));
    let max_row = i32::from(BENTO_ROWS.saturating_sub(base.h));
    let new_col = i32::from(base.col)
        .saturating_add(d_col)
        .clamp(0, max_col) as u8;
    let new_row = i32::from(base.row)
        .saturating_add(d_row)
        .clamp(0, max_row) as u8;
    M3eWidgetPlacement {
        id: base.id,
        col: new_col,
        row: new_row,
        w: base.w,
        h: base.h,
        visible: base.visible,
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

    let min_h = bounds.min_h.clamp(1, BENTO_ROWS);
    let avail_h = BENTO_ROWS.saturating_sub(base.row).max(min_h);
    let max_h = bounds.max_h.clamp(min_h, BENTO_ROWS).min(avail_h).max(min_h);
    let new_h = i32::from(base.h)
        .saturating_add(d_h)
        .clamp(i32::from(min_h), i32::from(max_h)) as u8;

    M3eWidgetPlacement {
        id: base.id,
        col: base.col,
        row: base.row,
        w: new_w,
        h: new_h,
        visible: base.visible,
    }
}

/// Attempts to move widget `idx` to `(target_col, target_row)` in the `12×8` grid.
/// Rejects and returns `false` if the target placement collides with any other visible widget.
pub fn try_move_widget(
    widgets: &mut [M3eWidgetPlacement],
    idx: usize,
    target_col: u8,
    target_row: u8,
) -> bool {
    let Some(curr) = widgets.get(idx) else {
        return false;
    };
    let d_col = i32::from(target_col) - i32::from(curr.col);
    let d_row = i32::from(target_row) - i32::from(curr.row);
    let cand = move_widget_clamped(curr, d_col, d_row);
    if overlaps_other(widgets, idx, &cand) {
        return false;
    }
    widgets[idx] = cand;
    true
}

/// Attempts to resize widget `idx` to `(target_w, target_h)` enforcing hard min spans and zero overlap.
pub fn try_resize_widget(
    widgets: &mut [M3eWidgetPlacement],
    idx: usize,
    target_w: u8,
    target_h: u8,
) -> bool {
    let Some(curr) = widgets.get(idx) else {
        return false;
    };
    let d_w = i32::from(target_w) - i32::from(curr.w);
    let d_h = i32::from(target_h) - i32::from(curr.h);
    let cand = resize_widget_clamped(curr, d_w, d_h);
    if overlaps_other(widgets, idx, &cand) {
        return false;
    }
    widgets[idx] = cand;
    true
}

pub fn remove_widget(widgets: &mut Vec<M3eWidgetPlacement>, id: &str) -> bool {
    let before = widgets.len();
    widgets.retain(|w| w.id != id);
    widgets.len() != before
}

pub fn add_widget_from_catalog(widgets: &mut Vec<M3eWidgetPlacement>, id: &str) -> bool {
    if !ALL_WIDGET_IDS.contains(&id) {
        return false;
    }
    if let Some(idx) = widgets.iter().position(|w| w.id == id) {
        if widgets[idx].visible {
            return false;
        }
        let pref = widgets[idx].clone();
        if let Some(slot) = find_free_slot(widgets, Some(idx), id, &pref) {
            widgets[idx] = slot;
            widgets[idx].visible = true;
            return true;
        }
        return false;
    }

    let default_slot = preset_widgets("center_stage")
        .into_iter()
        .find(|w| w.id == id)
        .map(|w| clamp_placement(&w))
        .unwrap_or_else(|| clamp_placement(&placement(id, 0, 0, 3, 2)));

    if let Some(slot) = find_free_slot(widgets, None, id, &default_slot) {
        widgets.push(slot);
        return true;
    }
    false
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

/// Computes the pixel `Rect` for a `12×8` grid placement inside `canvas_rect`.
pub fn grid_cell_rect(canvas_rect: Rect, p: &M3eWidgetPlacement) -> Rect {
    let gutter = BENTO_GUTTER;
    let total_w = (canvas_rect.width() - gutter * f32::from(BENTO_COLS - 1)).max(120.0);
    let total_h = (canvas_rect.height() - gutter * f32::from(BENTO_ROWS - 1)).max(120.0);
    let cell_w = total_w / f32::from(BENTO_COLS);
    let cell_h = total_h / f32::from(BENTO_ROWS);

    let x0 = canvas_rect.left() + f32::from(p.col) * (cell_w + gutter);
    let y0 = canvas_rect.top() + f32::from(p.row) * (cell_h + gutter);
    let w = (f32::from(p.w) * cell_w + f32::from(p.w.saturating_sub(1)) * gutter).max(24.0);
    let h = (f32::from(p.h) * cell_h + f32::from(p.h.saturating_sub(1)) * gutter).max(24.0);
    Rect::from_min_size(pos2(x0, y0), vec2(w, h))
}

/// Hard no-crop 1:1 album art diameter guarantee.
#[inline]
pub fn compute_disc_diameter(inner_w: f32, inner_h: f32) -> f32 {
    inner_w.min(inner_h).max(72.0)
}

/// Returns `true` when the Player Card should render in Adaptive Compact mode (`row_span <= 3` or height `< 215 px`).
#[inline]
pub fn is_compact_player(row_span: u8, card_height: f32) -> bool {
    row_span <= 3 || card_height < 215.0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum QueueTab {
    #[default]
    UpNext,
    Liked,
}

#[derive(Debug, Clone)]
enum EditDrag {
    Move {
        widget_idx: usize,
        grab_offset_cells: Vec2,
        preview: M3eWidgetPlacement,
        valid: bool,
    },
    Resize {
        widget_idx: usize,
        preview: M3eWidgetPlacement,
        valid: bool,
    },
}

pub struct BentoState {
    pub edit_mode: bool,
    synced_once: bool,
    pub hero_morph_spring: Spring1D,
    hero_hover_spring: Spring1D,
    hero_from_poly: ShapePolygon,
    hero_to_poly: ShapePolygon,
    pub hero_target_kind: Option<M3eShapeKind>,
    hero_last_track_id: Option<u64>,
    disc_cycle_index: usize,
    transport_group: TransportGroupState,
    like_btn: SquircleToggleState,
    shuffle_btn: SquircleToggleState,
    queue_btn: SquircleToggleState,
    focus_btn: SquircleToggleState,
    seekbar: SeekbarSpringState,
    recent_tiles: [HoverMorphTileState; 4],
    queue_tab: QueueTab,
    queue_seg: SegmentedControlState,
    up_next_flash: Spring1D,
    edit_drag: Option<EditDrag>,
}

impl Default for BentoState {
    fn default() -> Self {
        let squircle = *M3eShapeKind::Squircle.polygon();
        Self {
            edit_mode: false,
            synced_once: false,
            hero_morph_spring: Spring1D::new(1.0, SpringSpec::default()),
            hero_hover_spring: Spring1D::new(0.0, FAST_SPATIAL),
            hero_from_poly: squircle,
            hero_to_poly: squircle,
            hero_target_kind: None,
            hero_last_track_id: None,
            disc_cycle_index: 0,
            transport_group: TransportGroupState::default(),
            like_btn: SquircleToggleState::default(),
            shuffle_btn: SquircleToggleState::default(),
            queue_btn: SquircleToggleState::default(),
            focus_btn: SquircleToggleState::default(),
            seekbar: SeekbarSpringState::default(),
            recent_tiles: [HoverMorphTileState::default(); 4],
            queue_tab: QueueTab::UpNext,
            queue_seg: SegmentedControlState::default(),
            up_next_flash: Spring1D::new(0.0, FAST_EFFECTS),
            edit_drag: None,
        }
    }
}

impl BentoState {
    /// Steps the upright (`0.0 deg`) event-driven morph album art state machine.
    /// Paused rests at `Squircle`; playing morphs to `PLAYING_DISC_MORPH_SHAPES[disc_cycle_index]`
    /// and settles cleanly (`needs_repaint == false` once spring completes); track changes
    /// advance the cycle deterministically.
    pub fn step_upright_art_morph(
        &mut self,
        is_playing: bool,
        track_id: Option<u64>,
        hovered: bool,
        motion: bong::config::M3eMotionPreset,
        dt_secs: f32,
    ) -> (ShapePolygon, M3eShapeKind, bool) {
        if self.hero_target_kind.is_some()
            && track_id.is_some()
            && self.hero_last_track_id.is_some()
            && self.hero_last_track_id != track_id
        {
            self.disc_cycle_index =
                (self.disc_cycle_index + 1) % PLAYING_DISC_MORPH_SHAPES.len();
        }

        let target_kind = if is_playing {
            PLAYING_DISC_MORPH_SHAPES[self.disc_cycle_index % PLAYING_DISC_MORPH_SHAPES.len()]
        } else {
            M3eShapeKind::Squircle
        };

        let spec = SpringSpec::from_preset(motion);
        match self.hero_target_kind {
            None => {
                let poly = *target_kind.polygon();
                self.hero_from_poly = poly;
                self.hero_to_poly = poly;
                self.hero_morph_spring.set_spec(spec);
                self.hero_morph_spring.snap(1.0);
                self.hero_target_kind = Some(target_kind);
                self.hero_last_track_id = track_id;
            }
            Some(prev_kind) => {
                if prev_kind != target_kind || (is_playing && self.hero_last_track_id != track_id)
                {
                    let current = morph_shapes(
                        &self.hero_from_poly,
                        &self.hero_to_poly,
                        self.hero_morph_spring.value,
                    );
                    self.hero_from_poly = current;
                    self.hero_to_poly = *target_kind.polygon();
                    self.hero_morph_spring.value = 0.0;
                    self.hero_morph_spring.velocity = 0.0;
                    self.hero_morph_spring.set_spec(spec);
                    self.hero_morph_spring.set_target(1.0);
                    self.hero_target_kind = Some(target_kind);
                }
                self.hero_last_track_id = track_id;
            }
        }

        self.hero_morph_spring.set_spec(spec);
        let morph_moving = self.hero_morph_spring.step(dt_secs);
        self.hero_hover_spring
            .set_target(if hovered { 1.0 } else { 0.0 });
        let hover_moving = self.hero_hover_spring.step(dt_secs);

        let poly = morph_shapes(
            &self.hero_from_poly,
            &self.hero_to_poly,
            self.hero_morph_spring.value,
        );
        (poly, target_kind, morph_moving || hover_moving)
    }

    #[inline]
    pub fn hero_hover_t(&self) -> f32 {
        self.hero_hover_spring.value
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
    pub seek_wheel: &'a mut SeekWheel,
    pub volume_wheel: &'a mut VolumeWheel,
    pub wheel_target_ms: Option<u64>,
    pub queue_drawer_open: bool,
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
    ensure_valid_widgets(config);

    let dt = ui.input(|i| i.stable_dt);
    if bento.up_next_flash.step(dt) {
        out.needs_repaint = true;
    }
    if !bento.edit_mode {
        bento.edit_drag = None;
    }

    egui::Frame::new()
        .inner_margin(Margin::symmetric(20, 10))
        .show(ui, |ui| {
            let palette = input.palette;
            let lang = input.lang;

            if bento.edit_mode {
                render_edit_banner(ui, config, bento, palette, lang, &mut out);
                ui.add_space(10.0);
            }

            let stage_rect = ui.available_rect_before_wrap();
            let canvas_rect = Rect::from_min_size(
                stage_rect.min,
                vec2(stage_rect.width().max(320.0), stage_rect.height().max(260.0)),
            );
            let _ = ui.allocate_rect(canvas_rect, Sense::hover());

            if bento.edit_mode {
                paint_dot_grid_matrix(ui.painter(), canvas_rect, palette);
            }

            let card_r = card_corner_radius(config);
            let arrive_since = if input.arrive_active {
                crate::ui::arrive::group(ui, "m3e_v8_now_playing_grid")
            } else {
                None
            };

            let widget_count = config.bento_widgets.len();
            for idx in 0..widget_count {
                let placement = config.bento_widgets[idx].clone();
                if !placement.visible {
                    continue;
                }
                let cell_rect = grid_cell_rect(canvas_rect, &placement);
                let arrive_idx = match placement.id.as_str() {
                    WIDGET_HERO_ART => 0,
                    WIDGET_PLAYER_CONTROLS => 1,
                    WIDGET_QUICK_PICKS => 2,
                    _ => 3,
                };

                let mut draw_widget = |ui: &mut Ui| {
                    ui.scope_builder(
                        UiBuilder::new()
                            .id_salt(("m3e_bento_cell", placement.id.as_str()))
                            .max_rect(cell_rect),
                        |ui| {
                            ui.set_clip_rect(cell_rect.intersect(ui.clip_rect()));
                            match placement.id.as_str() {
                                WIDGET_HERO_ART => render_living_album_disc(
                                    ui,
                                    cell_rect,
                                    &placement,
                                    config,
                                    bento,
                                    &mut input,
                                    &mut out,
                                ),
                                WIDGET_PLAYER_CONTROLS => render_player_card(
                                    ui,
                                    cell_rect,
                                    placement.h,
                                    config,
                                    bento,
                                    &mut input,
                                    card_r,
                                    &mut out,
                                ),
                                WIDGET_QUICK_PICKS => render_recent_recommended_card(
                                    ui,
                                    cell_rect,
                                    config,
                                    bento,
                                    &mut input,
                                    card_r,
                                    &mut out,
                                ),
                                WIDGET_UP_NEXT => render_queue_card(
                                    ui,
                                    cell_rect,
                                    config,
                                    bento,
                                    &mut input,
                                    card_r,
                                    &mut out,
                                ),
                                _ => {}
                            }
                        },
                    );
                };

                if let Some(since) = arrive_since {
                    crate::ui::arrive::item(ui, Some(since), arrive_idx, crate::ui::arrive::RISE, draw_widget);
                } else {
                    draw_widget(ui);
                }
            }

            if bento.edit_mode {
                render_dot_grid_edit_overlays(
                    ui,
                    canvas_rect,
                    card_r,
                    config,
                    bento,
                    palette,
                    &mut out,
                );
            }
        });

    out
}

fn paint_dot_grid_matrix(painter: &egui::Painter, canvas_rect: Rect, palette: &M3ePalette) {
    let dot_col = unorm_tint(palette.on_surface_variant, 0.28);
    let total_w = (canvas_rect.width() - BENTO_GUTTER * f32::from(BENTO_COLS - 1)).max(120.0);
    let total_h = (canvas_rect.height() - BENTO_GUTTER * f32::from(BENTO_ROWS - 1)).max(120.0);
    let cell_w = total_w / f32::from(BENTO_COLS);
    let cell_h = total_h / f32::from(BENTO_ROWS);

    for row in 0..=BENTO_ROWS {
        let y = if row == BENTO_ROWS {
            canvas_rect.bottom()
        } else {
            canvas_rect.top() + f32::from(row) * (cell_h + BENTO_GUTTER) - BENTO_GUTTER * 0.5
        }
        .clamp(canvas_rect.top() + 2.0, canvas_rect.bottom() - 2.0);
        for col in 0..=BENTO_COLS {
            let x = if col == BENTO_COLS {
                canvas_rect.right()
            } else {
                canvas_rect.left() + f32::from(col) * (cell_w + BENTO_GUTTER) - BENTO_GUTTER * 0.5
            }
            .clamp(canvas_rect.left() + 2.0, canvas_rect.right() - 2.0);
            painter.circle_filled(pos2(x, y), 1.6, dot_col);
        }
    }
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
                        .color(palette.primary),
                );
                if !config.show_recent_widget {
                    let lbl = format!("+ {}", m3e_text(lang, M3eTextKey::RecentAndRecommended));
                    if m3e_pill_action_button(
                        ui,
                        &lbl,
                        false,
                        palette.primary,
                        palette.on_primary,
                        palette.primary_container,
                        palette.on_primary_container,
                        30.0,
                    )
                    .clicked()
                    {
                        config.show_recent_widget = true;
                        let _ = add_widget_from_catalog(&mut config.bento_widgets, WIDGET_QUICK_PICKS);
                        ensure_valid_widgets(config);
                        out.config_changed = true;
                    }
                }
                if !config.show_queue_widget {
                    let lbl = format!("+ {}", m3e_text(lang, M3eTextKey::WidgetUpNext));
                    if m3e_pill_action_button(
                        ui,
                        &lbl,
                        false,
                        palette.primary,
                        palette.on_primary,
                        palette.secondary_container,
                        palette.on_secondary_container,
                        30.0,
                    )
                    .clicked()
                    {
                        config.show_queue_widget = true;
                        let _ = add_widget_from_catalog(&mut config.bento_widgets, WIDGET_UP_NEXT);
                        ensure_valid_widgets(config);
                        out.config_changed = true;
                    }
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if m3e_pill_action_button(
                        ui,
                        m3e_text(lang, M3eTextKey::Done),
                        true,
                        palette.primary,
                        palette.on_primary,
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
                        reset_layout_to_preset(config, "center_stage");
                        config.card_radius_px = 28.0;
                        out.config_changed = true;
                    }
                });
            });
        });
}

fn render_living_album_disc(
    ui: &mut Ui,
    zone_rect: Rect,
    placement: &M3eWidgetPlacement,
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

    let inner_rect = zone_rect.shrink(8.0);
    let disc_dim = compute_disc_diameter(inner_rect.width(), inner_rect.height());
    let base_rect = Rect::from_center_size(zone_rect.center(), Vec2::splat(disc_dim));

    let disc_resp = if bento.edit_mode {
        ui.interact(base_rect, ui.id().with("living_disc_hover_edit"), Sense::hover())
    } else {
        ui.interact(base_rect, ui.id().with("living_disc_click"), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand)
    };
    if !bento.edit_mode && disc_resp.clicked() {
        out.player_actions.toggle_pause = true;
    }

    let hovered = !bento.edit_mode && disc_resp.hovered();
    let (poly, target_kind, art_moving) = bento.step_upright_art_morph(
        is_playing,
        track_id,
        hovered,
        config.motion_preset,
        dt,
    );
    if art_moving {
        out.needs_repaint = true;
    }
    if is_playing {
        out.playing_motion_active = true;
    }

    let hover_t = bento.hero_hover_t().clamp(0.0, 1.0);
    let hover_scale = 1.0 + 0.03 * bento.hero_hover_t().clamp(-0.05, 1.05);
    let disc_rect = Rect::from_center_size(zone_rect.center(), Vec2::splat(disc_dim * hover_scale));
    if !bento.edit_mode {
        input.volume_wheel.cover(ui, disc_rect, false);
    }

    if ui.is_rect_visible(disc_rect) {
        paint_shape_shadow(
            ui.painter(),
            disc_rect,
            &poly,
            vec2(0.0, 10.0),
            unorm_tint(Color32::BLACK, 0.26),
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
            let icon_sz = (disc_dim * 0.26).clamp(22.0, 56.0);
            paint_icon(
                ui.painter(),
                IconKey::MusicNote,
                disc_rect.center(),
                icon_sz,
                input.palette.on_primary_container,
            );
        }

        if hover_t > 0.04 {
            let badge_r = (disc_dim * 0.14).clamp(16.0, 28.0);
            ui.painter().circle_filled(
                disc_rect.center(),
                badge_r,
                unorm_tint(input.palette.scrim, 0.56 * hover_t),
            );
            paint_icon(
                ui.painter(),
                if is_playing {
                    IconKey::Pause
                } else {
                    IconKey::Play
                },
                disc_rect.center(),
                badge_r * 0.85,
                unorm_tint(Color32::WHITE, hover_t),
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

        let show_badge =
            placement.w >= 3 && placement.h >= 3 && inner_rect.width() >= 170.0;
        if show_badge {
            let (badge_text, badge_bg, badge_fg) = if is_playing {
                (
                    format!("{} · UPRIGHT", target_kind.badge_name()),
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
                (disc_rect.right() - pill_size.x * 0.36)
                    .min(zone_rect.right() - pill_size.x * 0.5 - 4.0)
                    .max(zone_rect.left() + pill_size.x * 0.5 + 4.0),
                (disc_rect.bottom() - pill_size.y * 0.45)
                    .min(zone_rect.bottom() - pill_size.y * 0.5 - 4.0)
                    .max(zone_rect.top() + pill_size.y * 0.5 + 4.0),
            );
            let pill_rect = Rect::from_center_size(pill_center, pill_size);
            ui.painter().rect_filled(
                pill_rect,
                CornerRadius::same((pill_size.y * 0.5).round() as u8),
                badge_bg,
            );
            ui.painter()
                .galley(pill_rect.center() - galley.size() * 0.5, galley, badge_fg);
        }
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

#[allow(clippy::too_many_arguments)]
fn render_player_card(
    ui: &mut Ui,
    card_rect: Rect,
    row_span: u8,
    config: &M3eConfig,
    bento: &mut BentoState,
    input: &mut BentoRenderInput<'_>,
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

    let bg_focus_resp = if !bento.edit_mode {
        Some(
            ui.interact(
                card_rect,
                ui.id().with("m3e_v8_player_bg_focus"),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand),
        )
    } else {
        None
    };
    let mut child_interacted = false;

    let compact = is_compact_player(row_span, card_rect.height());
    let inner = card_rect.shrink2(if compact {
        vec2(14.0, 10.0)
    } else {
        vec2(18.0, 14.0)
    });

    ui.scope_builder(
        UiBuilder::new().id_salt("m3e_v8_player_inner").max_rect(inner),
        |ui| {
            ui.set_clip_rect(inner.intersect(ui.clip_rect()));
            ui.spacing_mut().item_spacing.y = if compact { 2.0 } else { 4.0 };

            // 1. Header: Display track title + artist on left; compact codec-chip on top-right.
            let chip_label = codec_chip_label(track, input.audio, input.downloads);
            let show_chip = !compact || inner.width() >= 280.0;
            let header_h = if compact { 50.0 } else { 82.0 };
            let title_h = if compact { 26.0 } else { 52.0 };
            let title_size = if compact { 17.5 } else { 21.0 };

            ui.horizontal(|ui| {
                let chip_reserve = if show_chip {
                    (chip_label.len() as f32 * 7.0 + 28.0).clamp(88.0, 165.0)
                } else {
                    0.0
                };
                let text_w = (ui.available_width() - chip_reserve - 8.0).max(80.0);
                ui.allocate_ui_with_layout(
                    vec2(text_w, header_h),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_max_width(text_w);
                        ui.spacing_mut().item_spacing.y = 2.0;
                        if let Some(t) = track {
                            let (title_rect, _) =
                                ui.allocate_exact_size(vec2(text_w, title_h), Sense::hover());
                            ui.scope_builder(
                                UiBuilder::new()
                                    .id_salt("m3e_v8_player_title")
                                    .max_rect(title_rect),
                                |ui| {
                                    ui.set_clip_rect(title_rect.intersect(ui.clip_rect()));
                                    let lbl = egui::Label::new(
                                        RichText::new(&t.title)
                                            .font(font_display(ui.ctx(), title_size))
                                            .color(palette.on_surface),
                                    )
                                    .selectable(false);
                                    ui.add(if compact { lbl.truncate() } else { lbl.wrap() });
                                },
                            );
                            let artist_resp = ui
                                .add(
                                    egui::Label::new(
                                        RichText::new(&t.artist)
                                            .font(font_medium(
                                                ui.ctx(),
                                                if compact { 12.0 } else { 13.5 },
                                            ))
                                            .color(palette.on_surface_variant),
                                    )
                                    .truncate()
                                    .sense(Sense::click()),
                                )
                                .on_hover_cursor(CursorIcon::PointingHand);
                            if artist_resp.clicked() {
                                child_interacted = true;
                                out.player_actions.open_artist =
                                    Some((t.artist.clone(), t.permalink_url.clone()));
                            }
                        } else {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(m3e_text(input.lang, M3eTextKey::NoTrackPlaying))
                                        .font(font_display(ui.ctx(), title_size))
                                        .color(palette.on_surface_variant),
                                )
                                .truncate()
                                .selectable(false),
                            );
                        }
                    },
                );
                if show_chip {
                    ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                        m3e_codec_chip(ui, &chip_label, palette);
                    });
                }
            });

            ui.add_space(if compact { 2.0 } else { 4.0 });

            // 2. Wavy Seekbar + monospace tabular-nums timestamps.
            let dur_ms = input
                .audio
                .duration_ms
                .max(track.map_or(0, |t| t.duration_ms));
            let pos_ms = input
                .wheel_target_ms
                .unwrap_or(input.audio.position_ms)
                .min(dur_ms.max(input.audio.position_ms));
            let progress = if dur_ms > 0 {
                (pos_ms as f64 / dur_ms as f64) as f32
            } else {
                0.0
            };
            let duration_secs = (dur_ms as f64 / 1000.0) as f32;

            bento.seekbar.bubble_below = true;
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
            input.seek_wheel.hover(&seek_out.response);
            if seek_out.response.clicked()
                || seek_out.response.dragged()
                || seek_out.response.drag_stopped()
                || seek_out.seek_to.is_some()
            {
                child_interacted = true;
            }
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
                        .font(super::controls::font_mono_bold(ui.ctx(), 11.5))
                        .color(palette.on_surface_variant),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format_duration_ms(dur_ms))
                            .font(super::controls::font_mono_bold(ui.ctx(), 11.5))
                            .color(palette.on_surface_variant),
                    );
                });
            });

            ui.add_space(if compact { 2.0 } else { 6.0 });

            // 3. Controls row: Left [Like, Shuffle] | Center [Prev | Play/Pause | Next] | Right [Volume, Queue, Focus]
            let avail_w = ui.available_width();
            let inline_vol = !compact && avail_w >= 400.0;
            let side_btn_dim = if compact { 32.0 } else { 36.0 };
            let transport_h = if compact { 38.0 } else { 48.0 };
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;

                let (like_resp, like_rep) = m3e_squircle_icon_button(
                    ui,
                    is_liked,
                    vec2(side_btn_dim, side_btn_dim),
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
                            15.0,
                            fg,
                        );
                    },
                );
                out.needs_repaint |= like_rep;
                if like_resp.clicked() {
                    child_interacted = true;
                    if let Some(t) = track {
                        out.player_actions.toggle_like_track = Some(t.clone());
                    }
                }

                let (shuf_resp, shuf_rep) = m3e_squircle_icon_button(
                    ui,
                    shuffle_on,
                    vec2(side_btn_dim, side_btn_dim),
                    palette,
                    config.motion_preset,
                    &mut bento.shuffle_btn,
                    |painter, r, fg| {
                        paint_icon(painter, IconKey::Shuffle, r.center(), 15.0, fg);
                    },
                );
                out.needs_repaint |= shuf_rep;
                if shuf_resp.clicked() {
                    child_interacted = true;
                    out.player_actions.toggle_shuffle = true;
                }

                ui.add_space(4.0);

                let t_out = m3e_transport_button_group(
                    ui,
                    input.audio.is_playing,
                    transport_h,
                    palette,
                    config.motion_preset,
                    &mut bento.transport_group,
                );
                out.needs_repaint |= t_out.needs_repaint;
                if t_out.prev {
                    child_interacted = true;
                    out.player_actions.prev = true;
                }
                if t_out.toggle_pause {
                    child_interacted = true;
                    out.player_actions.toggle_pause = true;
                }
                if t_out.next {
                    child_interacted = true;
                    out.player_actions.next = true;
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;

                    let (focus_resp, focus_rep) = m3e_squircle_icon_button(
                        ui,
                        false,
                        vec2(side_btn_dim, side_btn_dim),
                        palette,
                        config.motion_preset,
                        &mut bento.focus_btn,
                        |painter, r, fg| {
                            paint_icon(painter, IconKey::ChevronUp, r.center(), 15.0, fg);
                        },
                    );
                    out.needs_repaint |= focus_rep;
                    if focus_resp
                        .on_hover_text(m3e_text(input.lang, M3eTextKey::FocusView))
                        .clicked()
                    {
                        child_interacted = true;
                        out.player_actions.toggle_now_playing = true;
                    }

                    let (q_resp, q_rep) = m3e_squircle_icon_button(
                        ui,
                        input.queue_drawer_open,
                        vec2(side_btn_dim, side_btn_dim),
                        palette,
                        config.motion_preset,
                        &mut bento.queue_btn,
                        |painter, r, fg| {
                            paint_icon(painter, IconKey::UpNext, r.center(), 15.0, fg);
                        },
                    );
                    out.needs_repaint |= q_rep;
                    if q_resp
                        .on_hover_text(m3e_text(input.lang, M3eTextKey::QueueDrawer))
                        .clicked()
                    {
                        child_interacted = true;
                        out.player_actions.toggle_queue_drawer = true;
                    }

                    if inline_vol {
                        if let Some(next_vol) = m3e_pill_volume_slider(
                            ui,
                            input.audio.volume,
                            palette,
                            (avail_w - 350.0).clamp(44.0, 84.0),
                            Some(&mut *input.volume_wheel),
                        ) {
                            child_interacted = true;
                            out.player_actions.set_volume = Some(next_vol);
                        }
                    }
                });
            });

            if !inline_vol {
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    let vol_bar_w = (avail_w - 84.0).clamp(44.0, 120.0);
                    if let Some(next_vol) = m3e_pill_volume_slider(
                        ui,
                        input.audio.volume,
                        palette,
                        vol_bar_w,
                        Some(&mut *input.volume_wheel),
                    ) {
                        child_interacted = true;
                        out.player_actions.set_volume = Some(next_vol);
                    }
                });
            }
        },
    );

    if !bento.edit_mode
        && bg_focus_resp.as_ref().is_some_and(Response::clicked)
        && !child_interacted
        && !out.player_actions.toggle_pause
        && !out.player_actions.prev
        && !out.player_actions.next
        && !out.player_actions.toggle_shuffle
        && !out.player_actions.toggle_queue_drawer
        && !out.player_actions.toggle_now_playing
        && out.player_actions.toggle_like_track.is_none()
        && out.player_actions.seek_commit_ms.is_none()
        && out.player_actions.seek_preview_ms.is_none()
        && out.player_actions.set_volume.is_none()
        && out.player_actions.open_artist.is_none()
    {
        out.player_actions.toggle_now_playing = true;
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
                QueueTab::UpNext => render_up_next_list(ui, input, card_r, out),
                QueueTab::Liked => render_liked_list(ui, input, card_r, out),
            }
        },
    );
}

fn render_up_next_list(
    ui: &mut Ui,
    input: &mut BentoRenderInput<'_>,
    card_r: CornerRadius,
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

    m3e_vertical_scroll(ui, "bento_up_next_scroll", false, |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        for (idx, track) in input.audio.queue.iter().enumerate() {
            let is_active = input.audio.queue_index == Some(idx);
            let row_w = (ui.available_width() - super::focus::QUEUE_SCROLLBAR_GUTTER_PX).max(40.0);
            let row_h = 54.0;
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
                .interact(click_rect, ui.id().with(("bento_queue_row", idx)), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            if row_resp.clicked() {
                if is_active {
                    out.player_actions.toggle_pause = true;
                } else {
                    out.view_actions.play_queue_index = Some(idx);
                }
            }
            let menu_id = ui.id().with(("bento_queue_ctx", idx, track.id));
            let menu_active = super::shell::render_m3e_track_context_menu(
                ui.ctx(),
                menu_id,
                &row_resp,
                None,
                track,
                palette,
                input.lang,
                input.liked_ids,
                input.downloads,
                &mut out.view_actions,
                &mut out.player_actions.open_external_url,
            );
            let remove_resp = remove_rect.map(|rr| {
                ui.interact(rr, ui.id().with(("bento_queue_rm", idx)), Sense::click())
                    .on_hover_cursor(CursorIcon::PointingHand)
            });
            if remove_resp.as_ref().is_some_and(Response::clicked) {
                out.view_actions.remove_queue_index = Some(idx);
            }

            let row_hovered = row_resp.hovered()
                || menu_active
                || remove_resp.as_ref().is_some_and(Response::hovered);
            paint_queue_track_row(
                ui,
                row_rect,
                track,
                is_active,
                row_hovered,
                card_r,
                remove_rect,
                remove_resp.as_ref(),
                input.artwork,
                palette,
                ("bento_queue_txt", idx),
            );
        }
        ui.add_space(12.0);
    });
}

fn render_liked_list(
    ui: &mut Ui,
    input: &mut BentoRenderInput<'_>,
    card_r: CornerRadius,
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

    m3e_vertical_scroll(ui, "bento_liked_scroll", false, |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        let liked_slice: Vec<Track> = input.liked_tracks.iter().take(120).cloned().collect();
        for (idx, track) in liked_slice.iter().enumerate() {
            let is_active = input.audio.active_track.as_ref().is_some_and(|t| t.id == track.id);
            let row_w = (ui.available_width() - super::focus::QUEUE_SCROLLBAR_GUTTER_PX).max(40.0);
            let (row_rect, row_resp) =
                ui.allocate_exact_size(vec2(row_w, 54.0), Sense::click());
            let row_resp = row_resp.on_hover_cursor(CursorIcon::PointingHand);
            if row_resp.clicked() {
                if is_active {
                    out.player_actions.toggle_pause = true;
                } else {
                    out.view_actions.set_queue_and_play = Some((liked_slice.clone(), idx));
                }
            }
            let menu_id = ui.id().with(("bento_liked_ctx", idx, track.id));
            let menu_active = super::shell::render_m3e_track_context_menu(
                ui.ctx(),
                menu_id,
                &row_resp,
                None,
                track,
                palette,
                input.lang,
                input.liked_ids,
                input.downloads,
                &mut out.view_actions,
                &mut out.player_actions.open_external_url,
            );
            paint_queue_track_row(
                ui,
                row_rect,
                track,
                is_active,
                row_resp.hovered() || menu_active,
                card_r,
                None,
                None,
                input.artwork,
                palette,
                ("bento_liked_txt", idx),
            );
        }
        ui.add_space(12.0);
    });
}

#[allow(clippy::too_many_arguments)]
fn paint_queue_track_row(
    ui: &mut Ui,
    row_rect: Rect,
    track: &Track,
    is_active: bool,
    hovered: bool,
    card_r: CornerRadius,
    remove_rect: Option<Rect>,
    remove_resp: Option<&Response>,
    artwork: &mut ArtworkCache,
    palette: &M3ePalette,
    id_salt: (&str, usize),
) {
    if !ui.is_rect_visible(row_rect) {
        return;
    }
    let outer_r = f32::from(card_r.nw);
    let rounding = concentric_corner_radius(outer_r, 14.0);
    let thumb_rounding = concentric_corner_radius(concentric_radius(outer_r, 14.0), 4.0);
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
    paint_track_thumb(
        ui,
        thumb_rect,
        thumb_rounding,
        track.artwork_url.as_deref(),
        artwork,
        palette,
    );

    let show_remove = hovered && remove_rect.is_some() && !is_active;
    let dur_right = row_rect.right() - 12.0;
    let right_slot_left = if show_remove {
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
            rr.left() - 6.0
        } else {
            dur_right - 28.0
        }
    } else {
        let dur_str = format_duration_ms(track.duration_ms);
        let dur_galley = ui
            .painter()
            .layout_no_wrap(dur_str, FontId::monospace(11.5), sub_fg);
        let dur_x = (dur_right - dur_galley.size().x).max(thumb_rect.right() + 40.0);
        ui.painter().galley(
            pos2(dur_x, row_rect.center().y - dur_galley.size().y * 0.5),
            dur_galley,
            sub_fg,
        );
        dur_x - 10.0
    };

    let text_left = thumb_rect.right() + 12.0;
    let text_right = right_slot_left.max(text_left + 16.0);
    let text_rect = Rect::from_min_max(
        pos2(text_left, row_rect.top() + 5.0),
        pos2(text_right, row_rect.bottom() - 5.0),
    );
    crate::ui::classic::queue::child_no_advance(
        ui,
        UiBuilder::new()
            .id_salt(id_salt)
            .max_rect(text_rect)
            .layout(Layout::top_down(Align::LEFT)),
        |ui| {
            ui.set_clip_rect(text_rect.intersect(ui.clip_rect()));
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.add(
                egui::Label::new(
                    RichText::new(&track.title)
                        .font(font_semibold(ui.ctx(), 13.0))
                        .color(title_fg),
                )
                .truncate()
                .selectable(false),
            );
            ui.add(
                egui::Label::new(
                    RichText::new(&track.artist)
                        .font(font_regular(ui.ctx(), 11.5))
                        .color(sub_fg),
                )
                .truncate()
                .selectable(false),
            );
        },
    );
}

fn paint_track_thumb(
    ui: &mut Ui,
    rect: Rect,
    rounding: CornerRadius,
    url: Option<&str>,
    artwork: &mut ArtworkCache,
    palette: &M3ePalette,
) {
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

fn render_dot_grid_edit_overlays(
    ui: &mut Ui,
    canvas_rect: Rect,
    card_r: CornerRadius,
    config: &mut M3eConfig,
    bento: &mut BentoState,
    palette: &M3ePalette,
    out: &mut BentoRenderOutput,
) {
    let total_w = (canvas_rect.width() - BENTO_GUTTER * f32::from(BENTO_COLS - 1)).max(120.0);
    let total_h = (canvas_rect.height() - BENTO_GUTTER * f32::from(BENTO_ROWS - 1)).max(120.0);
    let cell_w = total_w / f32::from(BENTO_COLS);
    let cell_h = total_h / f32::from(BENTO_ROWS);
    let stride_x = (cell_w + BENTO_GUTTER).max(1.0);
    let stride_y = (cell_h + BENTO_GUTTER).max(1.0);

    let radius = f32::from(card_r.nw);
    let mut hide_target: Option<String> = None;
    let widget_len = config.bento_widgets.len();

    for idx in 0..widget_len {
        let p = config.bento_widgets[idx].clone();
        if !p.visible {
            continue;
        }
        let rect = grid_cell_rect(canvas_rect, &p);
        let can_hide = p.id == WIDGET_QUICK_PICKS || p.id == WIDGET_UP_NEXT;

        let hide_rect = if can_hide {
            Some(Rect::from_center_size(
                pos2(rect.right() - 14.0, rect.top() + 14.0),
                vec2(18.0, 18.0),
            ))
        } else {
            None
        };
        let resize_rect = Rect::from_center_size(
            pos2(rect.right() - 14.0, rect.bottom() - 14.0),
            vec2(20.0, 20.0),
        );

        // Register body drag underneath corner resize & hide pins so handles always win pointer hit-testing.
        let body_resp = ui
            .interact(
                rect,
                ui.id().with(("m3e_dot_move", p.id.as_str())),
                Sense::drag(),
            )
            .on_hover_cursor(if matches!(bento.edit_drag, Some(EditDrag::Move { widget_idx, .. }) if widget_idx == idx) {
                CursorIcon::Grabbing
            } else {
                CursorIcon::Grab
            });
        let resize_resp = ui
            .interact(
                resize_rect,
                ui.id().with(("m3e_dot_resize", p.id.as_str())),
                Sense::drag(),
            )
            .on_hover_cursor(CursorIcon::ResizeNwSe);
        let hide_resp = hide_rect.map(|hr| {
            ui.interact(hr, ui.id().with(("m3e_dot_hide", p.id.as_str())), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand)
        });

        let active_outline = body_resp.hovered()
            || resize_resp.hovered()
            || matches!(&bento.edit_drag, Some(EditDrag::Move { widget_idx, .. } | EditDrag::Resize { widget_idx, .. }) if *widget_idx == idx);
        if active_outline {
            ui.painter().rect_stroke(
                rect,
                CornerRadius::same(radius.round() as u8),
                Stroke::new(1.0_f32, palette.primary),
                StrokeKind::Inside,
            );
        }

        // Tiny top-right circular `×` hide pin on optional cards.
        if let (Some(hr), Some(hr_resp)) = (hide_rect, hide_resp) {
            let bg = if hr_resp.hovered() {
                palette.error_container
            } else {
                unorm_tint(palette.surface_container_highest, 0.90)
            };
            let fg = if hr_resp.hovered() {
                palette.on_error_container
            } else {
                palette.on_surface_variant
            };
            ui.painter().circle_filled(hr.center(), 9.0, bg);
            paint_icon(ui.painter(), IconKey::Close, hr.center(), 9.0, fg);
            if hr_resp.clicked() {
                hide_target = Some(p.id.clone());
            }
        }

        // Tiny bottom-right circular diagonal resize grip (`⤢` drawn with clean vectors).
        {
            let bg = if resize_resp.hovered() || resize_resp.dragged() {
                palette.primary_container
            } else {
                unorm_tint(palette.surface_container_highest, 0.90)
            };
            let fg = if resize_resp.hovered() || resize_resp.dragged() {
                palette.on_primary_container
            } else {
                palette.on_surface_variant
            };
            ui.painter().circle_filled(resize_rect.center(), 10.0, bg);
            let c = resize_rect.center();
            let s = Stroke::new(1.4_f32, fg);
            ui.painter()
                .line_segment([pos2(c.x - 3.5, c.y + 3.5), pos2(c.x + 3.5, c.y - 3.5)], s);
            ui.painter()
                .line_segment([pos2(c.x + 0.5, c.y - 3.5), pos2(c.x + 3.5, c.y - 3.5)], s);
            ui.painter()
                .line_segment([pos2(c.x + 3.5, c.y - 3.5), pos2(c.x + 3.5, c.y - 0.5)], s);
        }

        // Corner drag-to-resize.
        if resize_resp.drag_started() {
            bento.edit_drag = Some(EditDrag::Resize {
                widget_idx: idx,
                preview: p.clone(),
                valid: true,
            });
        }
        if resize_resp.dragged() {
            if let Some(pos) = resize_resp.interact_pointer_pos() {
                let raw_w = ((pos.x - rect.left() + BENTO_GUTTER * 0.5) / stride_x)
                    .round()
                    .clamp(1.0, f32::from(BENTO_COLS)) as i32;
                let raw_h = ((pos.y - rect.top() + BENTO_GUTTER * 0.5) / stride_y)
                    .round()
                    .clamp(1.0, f32::from(BENTO_ROWS)) as i32;
                let cand = resize_widget_clamped(
                    &p,
                    raw_w - i32::from(p.w),
                    raw_h - i32::from(p.h),
                );
                let valid = !overlaps_other(&config.bento_widgets, idx, &cand);
                bento.edit_drag = Some(EditDrag::Resize {
                    widget_idx: idx,
                    preview: cand,
                    valid,
                });
            }
        } else if resize_resp.drag_stopped() {
            if let Some(EditDrag::Resize {
                widget_idx,
                preview,
                valid,
            }) = bento.edit_drag.take()
            {
                if widget_idx == idx
                    && valid
                    && try_resize_widget(&mut config.bento_widgets, idx, preview.w, preview.h)
                {
                    out.config_changed = true;
                }
            }
        }

        // Body drag-to-move.
        if body_resp.drag_started() {
            let pointer = body_resp
                .interact_pointer_pos()
                .unwrap_or_else(|| rect.center());
            let on_handle = hide_rect.is_some_and(|hr| hr.expand(4.0).contains(pointer))
                || resize_rect.expand(4.0).contains(pointer);
            if !on_handle {
                let grab_cells = vec2(
                    (pointer.x - rect.left()) / stride_x,
                    (pointer.y - rect.top()) / stride_y,
                );
                bento.edit_drag = Some(EditDrag::Move {
                    widget_idx: idx,
                    grab_offset_cells: grab_cells,
                    preview: p.clone(),
                    valid: true,
                });
            }
        }
        if body_resp.dragged() {
            if let Some(EditDrag::Move {
                widget_idx,
                grab_offset_cells,
                ..
            }) = bento.edit_drag.as_ref().cloned()
            {
                if widget_idx == idx {
                    if let Some(pointer) = body_resp.interact_pointer_pos() {
                        let target_col = ((pointer.x - canvas_rect.left()) / stride_x
                            - grab_offset_cells.x)
                            .round()
                            .clamp(0.0, f32::from(BENTO_COLS)) as i32;
                        let target_row = ((pointer.y - canvas_rect.top()) / stride_y
                            - grab_offset_cells.y)
                            .round()
                            .clamp(0.0, f32::from(BENTO_ROWS)) as i32;
                        let cand = move_widget_clamped(
                            &p,
                            target_col - i32::from(p.col),
                            target_row - i32::from(p.row),
                        );
                        let valid = !overlaps_other(&config.bento_widgets, idx, &cand);
                        bento.edit_drag = Some(EditDrag::Move {
                            widget_idx: idx,
                            grab_offset_cells,
                            preview: cand,
                            valid,
                        });
                    }
                }
            }
        } else if body_resp.drag_stopped() {
            if let Some(EditDrag::Move {
                widget_idx,
                preview,
                valid,
                ..
            }) = bento.edit_drag.take()
            {
                if widget_idx == idx
                    && valid
                    && try_move_widget(&mut config.bento_widgets, idx, preview.col, preview.row)
                {
                    out.config_changed = true;
                }
            }
        }
    }

    if let Some(ref drag) = bento.edit_drag {
        let (preview, valid) = match drag {
            EditDrag::Move { preview, valid, .. } | EditDrag::Resize { preview, valid, .. } => {
                (preview, *valid)
            }
        };
        let ghost_rect = grid_cell_rect(canvas_rect, preview);
        let fill = if valid {
            unorm_tint(palette.primary, 0.16)
        } else {
            unorm_tint(palette.error, 0.18)
        };
        let stroke_col = if valid { palette.primary } else { palette.error };
        let ghost_r = CornerRadius::same(radius.round() as u8);
        ui.painter().rect_filled(ghost_rect, ghost_r, fill);
        ui.painter().rect_stroke(
            ghost_rect,
            ghost_r,
            Stroke::new(1.5_f32, stroke_col),
            StrokeKind::Inside,
        );
    }

    if let Some(id) = hide_target {
        if let Some(w) = config.bento_widgets.iter_mut().find(|w| w.id == id) {
            w.visible = false;
        }
        if id == WIDGET_QUICK_PICKS {
            config.show_recent_widget = false;
        } else if id == WIDGET_UP_NEXT {
            config.show_queue_widget = false;
        }
        out.config_changed = true;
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
            visible: true,
        };
        let bounds = widget_bounds(WIDGET_HERO_ART);
        assert_eq!(bounds.min_w, 2);
        assert_eq!(bounds.min_h, 2);
        assert_eq!(widget_bounds(WIDGET_PLAYER_CONTROLS).min_w, 4);
        assert_eq!(widget_bounds(WIDGET_PLAYER_CONTROLS).min_h, 3);
        assert_eq!(widget_bounds(WIDGET_QUICK_PICKS).min_w, 3);
        assert_eq!(widget_bounds(WIDGET_QUICK_PICKS).min_h, 2);
        assert_eq!(widget_bounds(WIDGET_UP_NEXT).min_w, 3);
        assert_eq!(widget_bounds(WIDGET_UP_NEXT).min_h, 3);

        assert_eq!(move_widget_clamped(&p, 50, 0).col, BENTO_COLS - p.w);
        assert_eq!(move_widget_clamped(&p, 0, 50).row, BENTO_ROWS - p.h);
        assert_eq!(move_widget_clamped(&p, -20, -20).col, 0);
        assert_eq!(resize_widget_clamped(&p, -20, -20).w, bounds.min_w);
        assert_eq!(resize_widget_clamped(&p, 30, 30).h, BENTO_ROWS - p.row);
    }

    #[test]
    fn grid_12x8_move_and_resize_reject_collisions_and_enforce_min_spans() {
        let mut widgets = preset_widgets("center_stage");
        assert_eq!(widgets[0].id, WIDGET_HERO_ART);
        assert_eq!(
            (widgets[0].col, widgets[0].row, widgets[0].w, widgets[0].h),
            (0, 0, 6, 4)
        );
        assert_eq!(
            (widgets[1].col, widgets[1].row, widgets[1].w, widgets[1].h),
            (0, 4, 6, 4)
        );
        assert_eq!(
            (widgets[2].col, widgets[2].row, widgets[2].w, widgets[2].h),
            (6, 0, 6, 3)
        );
        assert_eq!(
            (widgets[3].col, widgets[3].row, widgets[3].w, widgets[3].h),
            (6, 3, 6, 5)
        );

        // Moving disc into recent's occupied slot (6, 0) must be rejected.
        assert!(!try_move_widget(&mut widgets, 0, 6, 0));
        assert_eq!(widgets[0].col, 0);

        // Resizing disc across recent's column (w = 8) must be rejected.
        assert!(!try_resize_widget(&mut widgets, 0, 8, 4));
        assert_eq!(widgets[0].w, 6);

        // Shrinking disc below 2x2 clamps to 2x2 without error.
        assert!(try_resize_widget(&mut widgets, 0, 1, 1));
        assert_eq!((widgets[0].w, widgets[0].h), (2, 2));

        // Now disc can move inside its free 6x4 region (col=2, row=1).
        assert!(try_move_widget(&mut widgets, 0, 2, 1));
        assert_eq!((widgets[0].col, widgets[0].row), (2, 1));
    }

    #[test]
    fn no_crop_disc_diameter_is_exact_min_clamped_and_player_adapts_at_row_span_3() {
        assert_eq!(compute_disc_diameter(300.0, 180.0), 180.0);
        assert_eq!(compute_disc_diameter(160.0, 400.0), 160.0);
        assert_eq!(compute_disc_diameter(40.0, 50.0), 72.0);
        assert!(is_compact_player(3, 260.0));
        assert!(!is_compact_player(4, 240.0));
        assert!(is_compact_player(4, 200.0));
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
        let mut seek_wheel = SeekWheel::default();
        let mut volume_wheel = VolumeWheel::default();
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
                                seek_wheel: &mut seek_wheel,
                                volume_wheel: &mut volume_wheel,
                                wheel_target_ms: None,
                                queue_drawer_open: false,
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
    fn playing_bento_canvas_keeps_art_upright_morphs_on_track_change_and_settles_on_pause() {
        assert_eq!(HERO_ART_ROTATION_DEG, 0.0);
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
        let mut seek_wheel = SeekWheel::default();
        let mut volume_wheel = VolumeWheel::default();
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);

        let mut time_secs = 0.0_f64;
        let mut last_motion = false;
        let mut last_shapes_out = egui::FullOutput::default();
        for _ in 0..90 {
            time_secs += 0.016;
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
                                seek_wheel: &mut seek_wheel,
                                volume_wheel: &mut volume_wheel,
                                wheel_target_ms: None,
                                queue_drawer_open: false,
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
        }
        assert!(last_motion);
        assert!(bento.hero_morph_spring.is_settled());
        assert_eq!(bento.hero_target_kind, Some(M3eShapeKind::Cookie9));
        assert!(collect_text(&last_shapes_out.shapes).contains("COOKIE 9 · UPRIGHT"));

        // Track change deterministically triggers morph to ClamShell and settles cleanly.
        if let Some(ref mut trk) = audio.active_track {
            trk.id = 88;
        }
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
                                seek_wheel: &mut seek_wheel,
                                volume_wheel: &mut volume_wheel,
                                wheel_target_ms: None,
                                queue_drawer_open: false,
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
        assert_eq!(bento.hero_target_kind, Some(M3eShapeKind::ClamShell));
        assert!(bento.hero_morph_spring.is_settled());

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
                                seek_wheel: &mut seek_wheel,
                                volume_wheel: &mut volume_wheel,
                                wheel_target_ms: None,
                                queue_drawer_open: false,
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
        assert_eq!(bento.hero_target_kind, Some(M3eShapeKind::Squircle));
    }

    #[test]
    fn vibe_player_card_always_registers_volume_wheel_at_default_and_compact_widths() {
        use std::collections::VecDeque;
        use crate::ui::volume_wheel::{DEFAULT_STEP, per_px};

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

        fn find_pct_pos(shapes: &[egui::epaint::ClippedShape]) -> Option<Pos2> {
            fn walk(shape: &egui::Shape) -> Option<Pos2> {
                match shape {
                    egui::Shape::Text(ts) if ts.galley.job.text == "75%" => {
                        Some(ts.pos + ts.galley.size() * 0.5)
                    }
                    egui::Shape::Vec(v) => v.iter().find_map(walk),
                    _ => None,
                }
            }
            shapes.iter().find_map(|cs| walk(&cs.shape))
        }

        // Case 1: default desktop width (1200x760, row_span 4).
        // Case 2: narrow/compact player card (720x520, row_span 3).
        for (size, row_span) in [(vec2(1200.0, 760.0), 4_u8), (vec2(720.0, 520.0), 3_u8)] {
            let mut cfg = M3eConfig::default();
            if row_span == 3 {
                if let Some(p) = cfg
                    .bento_widgets
                    .iter_mut()
                    .find(|w| w.id == WIDGET_PLAYER_CONTROLS)
                {
                    p.h = 3;
                }
            }
            let mut bento = BentoState::default();
            let mut seek_wheel = SeekWheel::default();
            let mut volume_wheel = VolumeWheel::default();
            let ctx = egui::Context::default();
            configure_vietnamese_fonts(&ctx);
            let screen = Rect::from_min_size(Pos2::ZERO, size);

            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(0.016),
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
                                seek_wheel: &mut seek_wheel,
                                volume_wheel: &mut volume_wheel,
                                wheel_target_ms: None,
                                queue_drawer_open: false,
                                palette: &palette,
                                lang: AppLanguage::Vi,
                                is_dark: true,
                                arrive_active: false,
                            },
                        );
                    });
                },
            );
            let vol_pos = find_pct_pos(&out.shapes)
                .unwrap_or_else(|| panic!("volume readout missing for {size:?} row_span={row_span}"));

            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(0.032),
                    events: vec![egui::Event::PointerMoved(vol_pos)],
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
                                seek_wheel: &mut seek_wheel,
                                volume_wheel: &mut volume_wheel,
                                wheel_target_ms: None,
                                queue_drawer_open: false,
                                palette: &palette,
                                lang: AppLanguage::Vi,
                                is_dark: true,
                                arrive_active: false,
                            },
                        );
                    });
                },
            );

            let mut events = vec![egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Line,
                delta: vec2(0.0, 1.0),
                modifiers: egui::Modifiers::NONE,
            }];
            let mut phases = VecDeque::from([egui::TouchPhase::Move]);
            let (delta, consumed) = volume_wheel.take(
                &mut events,
                &mut phases,
                1.0,
                Some(vol_pos),
                &[],
                per_px(DEFAULT_STEP),
            );
            assert!(
                consumed && (delta - 0.05).abs() < 1e-4,
                "VolumeWheel must register in player card at {size:?} row_span={row_span} (consumed={consumed}, delta={delta})"
            );
        }
    }

    #[test]
    fn vibe_player_card_click_opens_focus_controls_do_not_and_seekbar_tooltip_stays_below_artist() {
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
        ensure_valid_widgets(&mut cfg);
        let mut bento = BentoState::default();
        let mut seek_wheel = SeekWheel::default();
        let mut volume_wheel = VolumeWheel::default();
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 760.0));

        fn find_text_rect(shapes: &[egui::epaint::ClippedShape], needle: &str) -> Option<Rect> {
            fn walk(shape: &egui::Shape, needle: &str) -> Option<Rect> {
                match shape {
                    egui::Shape::Text(ts) if ts.galley.job.text == needle => {
                        Some(Rect::from_min_size(ts.pos, ts.galley.size()))
                    }
                    egui::Shape::Vec(v) => v.iter().find_map(|s| walk(s, needle)),
                    _ => None,
                }
            }
            shapes.iter().find_map(|cs| walk(&cs.shape, needle))
        }

        let player_placement = cfg
            .bento_widgets
            .iter()
            .find(|w| w.id == WIDGET_PLAYER_CONTROLS)
            .cloned()
            .expect("player placement");
        let mut run_once = |bento: &mut BentoState,
                            seek_wheel: &mut SeekWheel,
                            volume_wheel: &mut VolumeWheel,
                            t: f64,
                            events: Vec<egui::Event>| {
            let mut res = BentoRenderOutput::default();
            let full = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(t),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        res = render_bento_canvas(
                            ui,
                            &mut cfg,
                            bento,
                            BentoRenderInput {
                                audio: &audio,
                                dsp: &dsp,
                                liked_ids: &liked_ids,
                                liked_tracks: &[],
                                history: &[],
                                home_feed: &home_feed,
                                downloads: &downloads,
                                artwork: &mut artwork,
                                seek_wheel,
                                volume_wheel,
                                wheel_target_ms: None,
                                queue_drawer_open: false,
                                palette: &palette,
                                lang: AppLanguage::Vi,
                                is_dark: true,
                                arrive_active: false,
                            },
                        );
                    });
                },
            );
            (full, res)
        };

        let (warm, _) = run_once(&mut bento, &mut seek_wheel, &mut volume_wheel, 0.016, Vec::new());
        let title_rect =
            find_text_rect(&warm.shapes, "Bento Night").expect("title must render in player card");
        let artist_rect =
            find_text_rect(&warm.shapes, "Bong Artist").expect("artist must render in player card");
        let elapsed_rect =
            find_text_rect(&warm.shapes, "00:42").expect("elapsed timestamp must render");

        // 1) Clicking player card title opens Focus View.
        let mut focus_opened = false;
        for (i, pressed) in [true, false].into_iter().enumerate() {
            let (_, out) = run_once(
                &mut bento,
                &mut seek_wheel,
                &mut volume_wheel,
                0.032 + i as f64 * 0.016,
                vec![
                    egui::Event::PointerMoved(title_rect.center()),
                    egui::Event::PointerButton {
                        pos: title_rect.center(),
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            focus_opened |= out.player_actions.toggle_now_playing;
        }
        assert!(focus_opened, "clicking player card title/background must open Focus View");

        // 2) Clicking Play/Pause control does NOT open Focus View.
        let card_rect = grid_cell_rect(
            screen.shrink2(vec2(28.0, 18.0)),
            &player_placement,
        );
        fn find_primary_play_btn(shapes: &[egui::epaint::ClippedShape], bounds: Rect, primary: Color32) -> Option<Pos2> {
            fn walk(shape: &egui::Shape, bounds: Rect, primary: Color32) -> Option<Pos2> {
                match shape {
                    egui::Shape::Rect(rs)
                        if rs.fill == primary
                            && bounds.contains(rs.rect.center())
                            && rs.rect.height() >= 34.0
                            && rs.rect.width() >= 34.0 =>
                    {
                        Some(rs.rect.center())
                    }
                    egui::Shape::Vec(v) => v.iter().find_map(|s| walk(s, bounds, primary)),
                    _ => None,
                }
            }
            shapes.iter().find_map(|cs| walk(&cs.shape, bounds, primary))
        }
        let play_pos = find_primary_play_btn(&warm.shapes, card_rect, palette.primary)
            .expect("primary Play/Pause button must render in player card");
        let mut paused_hit = false;
        let mut focus_from_btn = false;
        for (i, pressed) in [true, false].into_iter().enumerate() {
            let (_, out) = run_once(
                &mut bento,
                &mut seek_wheel,
                &mut volume_wheel,
                0.08 + i as f64 * 0.016,
                vec![
                    egui::Event::PointerMoved(play_pos),
                    egui::Event::PointerButton {
                        pos: play_pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            paused_hit |= out.player_actions.toggle_pause;
            focus_from_btn |= out.player_actions.toggle_now_playing;
        }
        assert!(paused_hit, "transport play button must still be hit");
        assert!(!focus_from_btn, "clicking transport control must not open Focus View");

        // 3) Hovering seekbar renders MM:SS tooltip BELOW handle (never overlapping artist name).
        let seek_hover = pos2(card_rect.center().x, elapsed_rect.top() - 16.0);
        let mut full_hover = egui::FullOutput::default();
        for step in 0..12 {
            full_hover = run_once(
                &mut bento,
                &mut seek_wheel,
                &mut volume_wheel,
                0.15 + step as f64 * 0.016,
                vec![egui::Event::PointerMoved(seek_hover)],
            )
            .0;
        }
        let mut tip_rects = Vec::new();
        fn collect_mmss(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
            match shape {
                egui::Shape::Text(ts) => {
                    let txt = &ts.galley.job.text;
                    if txt.len() == 5
                        && txt.as_bytes()[2] == b':'
                        && txt != "00:42"
                        && txt != "03:00"
                    {
                        out.push((txt.clone(), Rect::from_min_size(ts.pos, ts.galley.size())));
                    }
                }
                egui::Shape::Vec(v) => {
                    for s in v {
                        collect_mmss(s, out);
                    }
                }
                _ => {}
            }
        }
        for cs in &full_hover.shapes {
            collect_mmss(&cs.shape, &mut tip_rects);
        }
        let (_, tip_rect) = tip_rects
            .first()
            .expect("seekbar hover tooltip pill must render");
        assert!(
            tip_rect.top() >= artist_rect.bottom() + 2.0,
            "seekbar tooltip ({tip_rect:?}) overlapped artist name ({artist_rect:?})"
        );
    }

    #[test]
    fn vibe_up_next_rows_have_hover_only_remove_straight_timestamps_and_zero_overlap() {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let palette = generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let mut audio = sample_audio(false, false);
        let tracks: Vec<Track> = (0..4)
            .map(|i| Track {
                id: 100 + i,
                title: format!("QueueTrack {i}"),
                artist: format!("QueueArtist {i}"),
                duration_ms: 180_000,
                artwork_url: None,
                waveform_url: None,
                permalink_url: format!("https://soundcloud.com/test/q-{i}"),
                transcodings: Vec::new(),
            })
            .collect();
        audio.active_track = Some(tracks[0].clone());
        audio.queue = tracks.into();
        audio.queue_index = Some(0);

        let dsp = AudioDspConfig::default();
        let liked_ids = HashSet::new();
        let home_feed = HomeFeedState::default();
        let downloads = DownloadsUiState::default();
        let mut cfg = M3eConfig::default();
        ensure_valid_widgets(&mut cfg);
        let mut bento = BentoState::default();
        let mut seek_wheel = SeekWheel::default();
        let mut volume_wheel = VolumeWheel::default();
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 760.0));

        let up_next_placement = cfg
            .bento_widgets
            .iter()
            .find(|w| w.id == WIDGET_UP_NEXT)
            .cloned()
            .expect("up_next placement");
        let mut run_frame = |bento: &mut BentoState,
                             seek_wheel: &mut SeekWheel,
                             volume_wheel: &mut VolumeWheel,
                             t: f64,
                             events: Vec<egui::Event>| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(t),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let _ = render_bento_canvas(
                            ui,
                            &mut cfg,
                            bento,
                            BentoRenderInput {
                                audio: &audio,
                                dsp: &dsp,
                                liked_ids: &liked_ids,
                                liked_tracks: &[],
                                history: &[],
                                home_feed: &home_feed,
                                downloads: &downloads,
                                artwork: &mut artwork,
                                seek_wheel,
                                volume_wheel,
                                wheel_target_ms: None,
                                queue_drawer_open: false,
                                palette: &palette,
                                lang: AppLanguage::Vi,
                                is_dark: true,
                                arrive_active: false,
                            },
                        );
                    });
                },
            )
        };

        let out_idle = run_frame(&mut bento, &mut seek_wheel, &mut volume_wheel, 0.016, Vec::new());

        fn collect_text_rects(shapes: &[egui::epaint::ClippedShape], needle: &str) -> Vec<Rect> {
            fn walk(shape: &egui::Shape, needle: &str, out: &mut Vec<Rect>) {
                match shape {
                    egui::Shape::Text(ts) if ts.galley.job.text == needle => {
                        out.push(Rect::from_min_size(ts.pos, ts.galley.size()));
                    }
                    egui::Shape::Vec(v) => {
                        for s in v {
                            walk(s, needle, out);
                        }
                    }
                    _ => {}
                }
            }
            let mut out = Vec::new();
            for cs in shapes {
                walk(&cs.shape, needle, &mut out);
            }
            out
        }

        // Non-hovered: 4 Queue rows + 1 Player card total duration ("03:00"). Filter inside Up Next card.
        let up_next_rect = grid_cell_rect(screen.shrink2(vec2(28.0, 18.0)), &up_next_placement);
        let durs: Vec<Rect> = collect_text_rects(&out_idle.shapes, "03:00")
            .into_iter()
            .filter(|r| up_next_rect.contains(r.center()))
            .collect();
        assert_eq!(durs.len(), 4, "all 4 rows must show timestamps when not hovered");
        for pair in durs.windows(2) {
            assert!(
                (pair[0].right() - pair[1].right()).abs() < 0.5,
                "active & non-active timestamps must share exact right X: {:?} vs {:?}",
                pair[0],
                pair[1]
            );
        }

        // Zero vertical overlap between consecutive title rects.
        let titles: Vec<Rect> = (0..4)
            .flat_map(|i| collect_text_rects(&out_idle.shapes, &format!("QueueTrack {i}")))
            .filter(|r| up_next_rect.contains(r.center()))
            .collect();
        assert_eq!(titles.len(), 4);
        for pair in titles.windows(2) {
            assert!(
                pair[0].bottom() < pair[1].top(),
                "consecutive queue rows overlapped vertically: {:?} vs {:?}",
                pair[0],
                pair[1]
            );
        }

        // Hover row 1 (non-active) -> its timestamp disappears (only 3 left) and × renders.
        let row1_pos = titles[1].center();
        let out_hov = run_frame(
            &mut bento,
            &mut seek_wheel,
            &mut volume_wheel,
            0.032,
            vec![egui::Event::PointerMoved(row1_pos)],
        );
        let durs_hov: Vec<Rect> = collect_text_rects(&out_hov.shapes, "03:00")
            .into_iter()
            .filter(|r| up_next_rect.contains(r.center()))
            .collect();
        assert_eq!(
            durs_hov.len(),
            3,
            "hovered non-active row must hide timestamp in favor of hover-only ×"
        );
    }
}
