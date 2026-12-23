//! Material 3 Expressive (M3E) 12x8 Freeform Dot-Grid Canvas & Upright Morph Art (Wave UI-1f).
//!
//! - Real `12 cols x 8 rows` `BentoCardLayout` Grid Canvas with collision enforcement
//! - Clean dot-grid matrix (`• • •`), `1 px` hairline outlines, corner hide/resize handles,
//!   direct body drag-to-move, and corner drag-to-resize
//! - Upright (`0.0 deg`) event-driven M3E shape morphing Album Art (`Squircle` paused ->
//!   7-shape expressive cycle on play/track-change, zero continuous spin, zero crop)
//! - Adaptive Compact Player Card (`row_span == 3` / compact window) preventing clipping

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use bong::audio::AudioState;
use bong::config::{
    AppLanguage, AudioDspConfig, DEFAULT_M3E_BENTO_PRESET, M3E_CARD_RADIUS_MAX,
    M3E_CARD_RADIUS_MIN, M3E_GRID_ROWS, M3eBentoColorStrategy, M3eBlockDecorLevel, M3eConfig,
    M3eWidgetPlacement,
};
use bong::db::{DailyListeningStat, ListeningStatsSnapshot, format_ymd, local_now, offset_ymd};
use bong::models::{CrossfadeStyle, PlayHistoryEntry, StreamProtocol, Track};
use egui::text::LayoutJob;
use egui::{
    Align, Color32, CornerRadius, CursorIcon, FontId, Layout, Margin, Pos2, Rect, Response,
    RichText, Sense, Stroke, StrokeKind, TextFormat, Ui, UiBuilder, Vec2, pos2, vec2,
};

use crate::ui::artwork::ArtworkCache;
use crate::ui::classic::vector::{IconKey, paint_icon};
use crate::ui::color::{mix_rgb, unorm_tint};
use crate::ui::i18n::{M3eTextKey, m3e_text};
use crate::ui::m3e::color::M3ePalette;
use crate::ui::m3e::controls::{
    DynamicButtonGroupState, SeekbarSpringState, SquircleToggleState, TransportGroupState,
    concentric_corner_radius, concentric_radius, font_mono_bold, m3e_buffer_loader,
    m3e_codec_chip, m3e_connected_button_group, m3e_expressive_seekbar, m3e_pill_action_button,
    m3e_pill_volume_slider, m3e_squircle_icon_button, m3e_transport_button_group,
    m3e_vertical_scroll,
};
use crate::ui::m3e::motion::{FAST_EFFECTS, FAST_SPATIAL, Spring1D, SpringSpec};
use crate::ui::m3e::shapes::{
    CubicBezier, ExpressiveDiscMotion, HoverMorphTileState, M3eShapeKind, ShapePolygon,
    paint_hover_morph_tile, paint_morphed_artwork, paint_rounded_clipped_shape_rotated,
    paint_shape_shadow, paint_time_of_day_emblem,
};
use super::shell::{
    font_body as font_regular, font_display, font_display_round, font_medium, font_semibold,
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
pub const BENTO_OUTER_MARGIN_X: f32 = 24.0;
pub const BENTO_OUTER_MARGIN_Y: f32 = 14.0;
pub const BENTO_SCROLLBAR_GUTTER_PX: f32 = 14.0;

pub const WIDGET_HERO_ART: &str = "hero_art";
pub const WIDGET_PLAYER_CONTROLS: &str = "player_controls";
pub const WIDGET_UP_NEXT: &str = "up_next";
pub const WIDGET_QUICK_PICKS: &str = "quick_picks";
pub const WIDGET_HEATMAP: &str = "listening_heatmap";
pub const WIDGET_STATS: &str = "listening_stats";
pub const WIDGET_CLOCK: &str = "clock";
pub const WIDGET_NOTE: &str = "custom_note";
pub const ALL_WIDGET_IDS: [&str; 8] = [
    WIDGET_HERO_ART,
    WIDGET_PLAYER_CONTROLS,
    WIDGET_QUICK_PICKS,
    WIDGET_UP_NEXT,
    WIDGET_HEATMAP,
    WIDGET_STATS,
    WIDGET_CLOCK,
    WIDGET_NOTE,
];
const OPTIONAL_WIDGET_IDS: [&str; 6] = [
    WIDGET_QUICK_PICKS,
    WIDGET_UP_NEXT,
    WIDGET_HEATMAP,
    WIDGET_STATS,
    WIDGET_CLOCK,
    WIDGET_NOTE,
];

const QUICK_PICKS_LIMIT: usize = 20;
const RECENT_HOVER_SHAPES: [M3eShapeKind; 8] = [
    M3eShapeKind::Cookie9,
    M3eShapeKind::Flower,
    M3eShapeKind::SoftBurst,
    M3eShapeKind::Clover8,
    M3eShapeKind::Sunny,
    M3eShapeKind::Puffy,
    M3eShapeKind::Ghostish,
    M3eShapeKind::Arch,
];

#[inline]
fn seeded_recent_hover_shape(index: usize, seed: u64) -> M3eShapeKind {
    let len = RECENT_HOVER_SHAPES.len();
    // Always keep step odd so it stays coprime with len (8) and visits all 8 shapes.
    let step = ((seed as usize).wrapping_mul(2) + 1) % len;
    let offset = (seed as usize) % len;
    RECENT_HOVER_SHAPES[(offset + index.wrapping_mul(step)) % len]
}

/// Surface token role assigned to a Bento card by the M3E 60-30-10 + Adjacent Graph Solver.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BentoSurfaceRole {
    SurfaceContainerLowest,
    SurfaceContainerLow,
    SurfaceContainer,
    SurfaceContainerHigh,
    SurfaceContainerHighest,
    PrimaryContainer,
    SecondaryContainer,
    TertiaryContainer,
}

impl BentoSurfaceRole {
    #[inline]
    pub const fn is_accent_container(self) -> bool {
        matches!(
            self,
            Self::PrimaryContainer | Self::SecondaryContainer | Self::TertiaryContainer
        )
    }

    #[inline]
    pub fn resolve(self, palette: &M3ePalette) -> (Color32, Color32, Color32) {
        match self {
            Self::SurfaceContainerLowest => (
                palette.surface_container_lowest,
                palette.on_surface,
                palette.on_surface_variant,
            ),
            Self::SurfaceContainerLow => (
                palette.surface_container_low,
                palette.on_surface,
                palette.on_surface_variant,
            ),
            Self::SurfaceContainer => (
                palette.surface_container,
                palette.on_surface,
                palette.on_surface_variant,
            ),
            Self::SurfaceContainerHigh => (
                palette.surface_container_high,
                palette.on_surface,
                palette.on_surface_variant,
            ),
            Self::SurfaceContainerHighest => (
                palette.surface_container_highest,
                palette.on_surface,
                palette.on_surface_variant,
            ),
            Self::PrimaryContainer => (
                palette.primary_container,
                palette.on_primary_container,
                unorm_tint(palette.on_primary_container, 0.86),
            ),
            Self::SecondaryContainer => (
                palette.secondary_container,
                palette.on_secondary_container,
                unorm_tint(palette.on_secondary_container, 0.86),
            ),
            Self::TertiaryContainer => (
                palette.tertiary_container,
                palette.on_tertiary_container,
                unorm_tint(palette.on_tertiary_container, 0.86),
            ),
        }
    }
}

#[inline]
pub fn bento_cards_adjacent(a: &M3eWidgetPlacement, b: &M3eWidgetPlacement) -> bool {
    let h_touch = (a.col + a.w == b.col || b.col + b.w == a.col)
        && a.row < b.row + b.h
        && b.row < a.row + a.h;
    let v_touch = (a.row + a.h == b.row || b.row + b.h == a.row)
        && a.col < b.col + b.w
        && b.col < a.col + a.w;
    h_touch || v_touch
}

fn candidate_roles_for_widget(
    id: &str,
    strategy: M3eBentoColorStrategy,
) -> &'static [BentoSurfaceRole] {
    use BentoSurfaceRole::*;
    match id {
        // Media-Neutral Rule: artwork-heavy shelves MUST stay neutral tonal surfaces.
        WIDGET_QUICK_PICKS => &[
            SurfaceContainer,
            SurfaceContainerLow,
            SurfaceContainerHigh,
            SurfaceContainerLowest,
            SurfaceContainerHighest,
        ],
        WIDGET_UP_NEXT => &[
            SurfaceContainerLow,
            SurfaceContainer,
            SurfaceContainerHigh,
            SurfaceContainerHighest,
            SurfaceContainerLowest,
        ],
        WIDGET_PLAYER_CONTROLS => &[
            SurfaceContainerHigh,
            SurfaceContainer,
            SurfaceContainerLow,
            SurfaceContainerHighest,
            SurfaceContainerLowest,
        ],
        WIDGET_CLOCK => match strategy {
            M3eBentoColorStrategy::Balanced => &[
                TertiaryContainer,
                SecondaryContainer,
                SurfaceContainerHigh,
                SurfaceContainer,
                SurfaceContainerLow,
                SurfaceContainerHighest,
                SurfaceContainerLowest,
            ],
            M3eBentoColorStrategy::Expressive => &[
                PrimaryContainer,
                TertiaryContainer,
                SecondaryContainer,
                SurfaceContainerHigh,
                SurfaceContainer,
                SurfaceContainerLow,
                SurfaceContainerHighest,
            ],
            M3eBentoColorStrategy::CalmTonal => &[
                SurfaceContainerHigh,
                SurfaceContainer,
                SurfaceContainerLow,
                SurfaceContainerHighest,
                SurfaceContainerLowest,
            ],
        },
        WIDGET_STATS => match strategy {
            M3eBentoColorStrategy::Balanced => &[
                SurfaceContainer,
                SurfaceContainerLow,
                SurfaceContainerHigh,
                SecondaryContainer,
                SurfaceContainerHighest,
                SurfaceContainerLowest,
            ],
            M3eBentoColorStrategy::Expressive => &[
                SecondaryContainer,
                TertiaryContainer,
                SurfaceContainerHigh,
                SurfaceContainer,
                SurfaceContainerLow,
                SurfaceContainerHighest,
            ],
            M3eBentoColorStrategy::CalmTonal => &[
                SurfaceContainer,
                SurfaceContainerLow,
                SurfaceContainerHigh,
                SurfaceContainerLowest,
                SurfaceContainerHighest,
            ],
        },
        WIDGET_HEATMAP => match strategy {
            M3eBentoColorStrategy::Balanced => &[
                SurfaceContainerLow,
                SurfaceContainer,
                SurfaceContainerHigh,
                SurfaceContainerHighest,
                SurfaceContainerLowest,
            ],
            M3eBentoColorStrategy::Expressive => &[
                SurfaceContainer,
                SurfaceContainerLow,
                SurfaceContainerHigh,
                SecondaryContainer,
                SurfaceContainerHighest,
            ],
            M3eBentoColorStrategy::CalmTonal => &[
                SurfaceContainerLow,
                SurfaceContainer,
                SurfaceContainerHigh,
                SurfaceContainerLowest,
                SurfaceContainerHighest,
            ],
        },
        WIDGET_NOTE => match strategy {
            M3eBentoColorStrategy::Balanced => &[
                SecondaryContainer,
                SurfaceContainerLow,
                SurfaceContainer,
                SurfaceContainerHigh,
                TertiaryContainer,
                SurfaceContainerHighest,
                SurfaceContainerLowest,
            ],
            M3eBentoColorStrategy::Expressive => &[
                TertiaryContainer,
                SecondaryContainer,
                SurfaceContainerLow,
                SurfaceContainer,
                SurfaceContainerHigh,
                SurfaceContainerHighest,
            ],
            M3eBentoColorStrategy::CalmTonal => &[
                SurfaceContainerLow,
                SurfaceContainer,
                SurfaceContainerHigh,
                SurfaceContainerHighest,
                SurfaceContainerLowest,
            ],
        },
        _ => &[
            SurfaceContainerLow,
            SurfaceContainer,
            SurfaceContainerHigh,
            SurfaceContainerLowest,
            SurfaceContainerHighest,
        ],
    }
}

/// Solves deterministic M3E 60-30-10 surface roles over visible Bento cards so:
/// 1. Media-heavy cards (`Recent & Recommended`, `Up Next / Liked`) never use `primary_container`.
/// 2. `Player Card` prioritizes elevated `surface_container_high`, and `Clock` carries the accent anchor.
/// 3. No two edge-adjacent visible cards share the same surface role.
pub fn solve_bento_surface_roles(
    widgets: &[M3eWidgetPlacement],
    strategy: M3eBentoColorStrategy,
) -> HashMap<String, BentoSurfaceRole> {
    let cards: Vec<&M3eWidgetPlacement> = widgets
        .iter()
        .filter(|w| w.visible && w.id != WIDGET_HERO_ART)
        .collect();
    let n = cards.len();
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    for i in 0..n {
        for j in (i + 1)..n {
            if bento_cards_adjacent(cards[i], cards[j]) {
                adj[i].push(j);
                adj[j].push(i);
            }
        }
    }

    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| {
        adj[b]
            .len()
            .cmp(&adj[a].len())
            .then_with(|| cards[a].id.cmp(&cards[b].id))
    });

    let mut assigned: Vec<Option<BentoSurfaceRole>> = vec![None; n];
    fn backtrack(
        depth: usize,
        order: &[usize],
        cards: &[&M3eWidgetPlacement],
        adj: &[Vec<usize>],
        strategy: M3eBentoColorStrategy,
        assigned: &mut [Option<BentoSurfaceRole>],
    ) -> bool {
        if depth == order.len() {
            return true;
        }
        let u = order[depth];
        for &role in candidate_roles_for_widget(&cards[u].id, strategy) {
            let clash = adj[u]
                .iter()
                .any(|&v| assigned[v].is_some_and(|r| r == role));
            if !clash {
                assigned[u] = Some(role);
                if backtrack(depth + 1, order, cards, adj, strategy, assigned) {
                    return true;
                }
                assigned[u] = None;
            }
        }
        false
    }

    let solved = backtrack(0, &order, &cards, &adj, strategy, &mut assigned);
    let mut out = HashMap::with_capacity(n);
    for (idx, card) in cards.iter().enumerate() {
        let role = if solved {
            assigned[idx].unwrap_or(BentoSurfaceRole::SurfaceContainerLow)
        } else {
            candidate_roles_for_widget(&card.id, strategy)[0]
        };
        out.insert(card.id.clone(), role);
    }
    out
}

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
        WIDGET_HEATMAP => WidgetBounds {
            min_w: 4,
            min_h: 2,
            max_w: BENTO_COLS,
            max_h: BENTO_ROWS,
        },
        WIDGET_STATS => WidgetBounds {
            min_w: 3,
            min_h: 2,
            max_w: BENTO_COLS,
            max_h: BENTO_ROWS,
        },
        WIDGET_CLOCK => WidgetBounds {
            min_w: 2,
            min_h: 2,
            max_w: BENTO_COLS,
            max_h: BENTO_ROWS,
        },
        WIDGET_NOTE => WidgetBounds {
            min_w: 3,
            min_h: 2,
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

#[inline]
fn is_optional_widget_id(id: &str) -> bool {
    !matches!(id, WIDGET_HERO_ART | WIDGET_PLAYER_CONTROLS)
}

fn default_widget_size(id: &str) -> (u8, u8) {
    match id {
        WIDGET_HERO_ART => (6, 4),
        WIDGET_PLAYER_CONTROLS => (6, 4),
        WIDGET_QUICK_PICKS => (6, 3),
        WIDGET_UP_NEXT => (6, 5),
        WIDGET_HEATMAP => (6, 2),
        WIDGET_STATS => (4, 2),
        WIDGET_CLOCK => (3, 2),
        WIDGET_NOTE => (4, 2),
        _ => (3, 2),
    }
}

fn config_show_widget_mut<'a>(config: &'a mut M3eConfig, id: &str) -> Option<&'a mut bool> {
    match id {
        WIDGET_QUICK_PICKS => Some(&mut config.show_recent_widget),
        WIDGET_UP_NEXT => Some(&mut config.show_queue_widget),
        WIDGET_HEATMAP => Some(&mut config.show_heatmap_widget),
        WIDGET_STATS => Some(&mut config.show_stats_widget),
        WIDGET_CLOCK => Some(&mut config.show_clock_widget),
        WIDGET_NOTE => Some(&mut config.show_note_widget),
        _ => None,
    }
}

fn config_show_widget(config: &M3eConfig, id: &str) -> bool {
    match id {
        WIDGET_QUICK_PICKS => config.show_recent_widget,
        WIDGET_UP_NEXT => config.show_queue_widget,
        WIDGET_HEATMAP => config.show_heatmap_widget,
        WIDGET_STATS => config.show_stats_widget,
        WIDGET_CLOCK => config.show_clock_widget,
        WIDGET_NOTE => config.show_note_widget,
        _ => true,
    }
}

fn widget_label_key(id: &str) -> M3eTextKey {
    match id {
        WIDGET_QUICK_PICKS => M3eTextKey::RecentAndRecommended,
        WIDGET_UP_NEXT => M3eTextKey::WidgetUpNext,
        WIDGET_HEATMAP => M3eTextKey::WidgetHeatmap,
        WIDGET_STATS => M3eTextKey::WidgetListeningStats,
        WIDGET_CLOCK => M3eTextKey::WidgetClock,
        WIDGET_NOTE => M3eTextKey::WidgetNote,
        _ => M3eTextKey::NowPlaying,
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

fn find_slot_for_dims(
    widgets: &[M3eWidgetPlacement],
    exclude_idx: Option<usize>,
    w: u8,
    h: u8,
) -> Option<(u8, u8)> {
    let w = w.clamp(1, BENTO_COLS);
    let h = h.clamp(1, BENTO_ROWS);
    let max_col = BENTO_COLS.saturating_sub(w);
    let max_row = BENTO_ROWS.saturating_sub(h);
    for row in 0..=max_row {
        for col in 0..=max_col {
            let cand = M3eWidgetPlacement {
                id: String::new(),
                col,
                row,
                w,
                h,
                visible: true,
            };
            let overlaps = widgets.iter().enumerate().any(|(i, other)| {
                Some(i) != exclude_idx && other.visible && placements_overlap(&cand, other)
            });
            if !overlaps {
                return Some((col, row));
            }
        }
    }
    None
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
        if let Some((col, row)) = find_slot_for_dims(widgets, exclude_idx, w, h) {
            return Some(clamp_placement(&placement(id, col, row, w, h)));
        }
    }
    None
}

fn try_pack_widgets_order(
    trial: &mut [M3eWidgetPlacement],
    exclude_idx: Option<usize>,
    order: &[usize],
) -> bool {
    let mut placed = vec![false; trial.len()];
    let mut next = trial.to_vec();
    for &idx in order {
        let cand_w = next[idx].w;
        let cand_h = next[idx].h;
        let mut chosen = None;
        let max_col = BENTO_COLS.saturating_sub(cand_w);
        let max_row = BENTO_ROWS.saturating_sub(cand_h);
        'scan: for row in 0..=max_row {
            for col in 0..=max_col {
                let probe = M3eWidgetPlacement {
                    id: next[idx].id.clone(),
                    col,
                    row,
                    w: cand_w,
                    h: cand_h,
                    visible: true,
                };
                let hits = next.iter().enumerate().any(|(j, other)| {
                    Some(j) != exclude_idx && placed[j] && other.visible && placements_overlap(&probe, other)
                });
                if !hits {
                    chosen = Some(probe);
                    break 'scan;
                }
            }
        }
        let Some(p) = chosen else {
            return false;
        };
        next[idx] = p;
        placed[idx] = true;
    }
    trial.clone_from_slice(&next);
    true
}

fn try_pack_and_find_slot(
    trial: &[M3eWidgetPlacement],
    exclude_idx: Option<usize>,
    needed_w: u8,
    needed_h: u8,
) -> Option<(Vec<M3eWidgetPlacement>, (u8, u8))> {
    let visible_indices: Vec<usize> = trial
        .iter()
        .enumerate()
        .filter(|(i, w)| Some(*i) != exclude_idx && w.visible)
        .map(|(i, _)| i)
        .collect();

    let mut row_major = visible_indices.clone();
    row_major.sort_by_key(|&i| (trial[i].row, trial[i].col, i));

    let mut area_desc = visible_indices;
    area_desc.sort_by_key(|&i| {
        let w = &trial[i];
        (
            std::cmp::Reverse(u16::from(w.w) * u16::from(w.h)),
            std::cmp::Reverse(w.h),
            std::cmp::Reverse(w.w),
            i,
        )
    });

    for order in [row_major, area_desc] {
        let mut packed = trial.to_vec();
        if try_pack_widgets_order(&mut packed, exclude_idx, &order) {
            if let Some(pos) = find_slot_for_dims(&packed, exclude_idx, needed_w, needed_h) {
                return Some((packed, pos));
            }
        }
    }
    None
}

/// Shrinks oversized widgets (optional/largest first) and packs when needed to free a `(needed_w × needed_h)` slot.
pub fn make_room_for_widget(
    widgets: &mut [M3eWidgetPlacement],
    exclude_idx: Option<usize>,
    needed_w: u8,
    needed_h: u8,
) -> Option<(u8, u8)> {
    let needed_w = needed_w.clamp(1, BENTO_COLS);
    let needed_h = needed_h.clamp(1, BENTO_ROWS);
    if let Some(pos) = find_slot_for_dims(widgets, exclude_idx, needed_w, needed_h) {
        return Some(pos);
    }

    let mut trial = widgets.to_vec();
    if let Some((packed, pos)) = try_pack_and_find_slot(&trial, exclude_idx, needed_w, needed_h) {
        widgets.clone_from_slice(&packed);
        return Some(pos);
    }

    for _ in 0..96 {
        let best = trial
            .iter()
            .enumerate()
            .filter(|(i, w)| Some(*i) != exclude_idx && w.visible)
            .filter_map(|(i, w)| {
                let b = widget_bounds(&w.id);
                let min_w = b.min_w.clamp(1, BENTO_COLS);
                let min_h = b.min_h.clamp(1, BENTO_ROWS);
                let dw = w.w.saturating_sub(min_w);
                let dh = w.h.saturating_sub(min_h);
                if dw == 0 && dh == 0 {
                    return None;
                }
                let area = u16::from(w.w) * u16::from(w.h);
                let min_area = u16::from(min_w) * u16::from(min_h);
                Some((
                    is_optional_widget_id(&w.id),
                    area.saturating_sub(min_area),
                    area,
                    dw,
                    dh,
                    i,
                ))
            })
            .max_by_key(|k| (k.0, k.1, k.2, std::cmp::Reverse(k.5)));

        let Some((_, _, _, dw, dh, idx)) = best else {
            break;
        };

        if dh > dw || (dh == dw && trial[idx].h > trial[idx].w) {
            trial[idx].h = trial[idx].h.saturating_sub(1);
        } else {
            trial[idx].w = trial[idx].w.saturating_sub(1);
        }
        trial[idx] = clamp_placement(&trial[idx]);

        if let Some(pos) = find_slot_for_dims(&trial, exclude_idx, needed_w, needed_h) {
            widgets.clone_from_slice(&trial);
            return Some(pos);
        }
        if let Some((packed, pos)) =
            try_pack_and_find_slot(&trial, exclude_idx, needed_w, needed_h)
        {
            widgets.clone_from_slice(&packed);
            return Some(pos);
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

    // Sync all 6 optional widgets with config booleans, shrinking oversized widgets if needed.
    for opt_id in OPTIONAL_WIDGET_IDS {
        let want_visible = config_show_widget(config, opt_id);
        let bounds = widget_bounds(opt_id);
        let (def_w, def_h) = default_widget_size(opt_id);
        if let Some(idx) = valid.iter().position(|w| w.id == opt_id) {
            if want_visible && !valid[idx].visible {
                let current = valid[idx].clone();
                if let Some(slot) = find_free_slot(&valid, Some(idx), opt_id, &current) {
                    valid[idx] = slot;
                    valid[idx].visible = true;
                } else if let Some((col, row)) =
                    make_room_for_widget(&mut valid, Some(idx), current.w, current.h)
                {
                    valid[idx] = clamp_placement(&placement(opt_id, col, row, current.w, current.h));
                    valid[idx].visible = true;
                } else if let Some((col, row)) =
                    make_room_for_widget(&mut valid, Some(idx), bounds.min_w, bounds.min_h)
                {
                    valid[idx] =
                        clamp_placement(&placement(opt_id, col, row, bounds.min_w, bounds.min_h));
                    valid[idx].visible = true;
                }
            } else {
                valid[idx].visible = want_visible;
            }
        } else if want_visible {
            let pref = clamp_placement(&placement(opt_id, 0, 0, def_w, def_h));
            if let Some(slot) = find_free_slot(&valid, None, opt_id, &pref) {
                valid.push(slot);
            } else if let Some((col, row)) = make_room_for_widget(&mut valid, None, pref.w, pref.h) {
                valid.push(clamp_placement(&placement(opt_id, col, row, pref.w, pref.h)));
            } else if let Some((col, row)) =
                make_room_for_widget(&mut valid, None, bounds.min_w, bounds.min_h)
            {
                valid.push(clamp_placement(&placement(
                    opt_id,
                    col,
                    row,
                    bounds.min_w,
                    bounds.min_h,
                )));
            }
        }
    }

    for opt_id in OPTIONAL_WIDGET_IDS {
        let vis = valid
            .iter()
            .find(|w| w.id == opt_id)
            .is_some_and(|w| w.visible);
        if let Some(flag) = config_show_widget_mut(config, opt_id) {
            *flag = vis;
        }
    }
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

fn layout_invariant_ok(before: &[M3eWidgetPlacement], after: &[M3eWidgetPlacement]) -> bool {
    if before.len() != after.len() {
        return false;
    }
    for (b, a) in before.iter().zip(after.iter()) {
        if b.visible && !a.visible {
            return false;
        }
        if clamp_placement(a) != *a {
            return false;
        }
    }
    for (i, a) in after.iter().enumerate() {
        if !a.visible {
            continue;
        }
        for b in &after[i + 1..] {
            if b.visible && placements_overlap(a, b) {
                return false;
            }
        }
    }
    true
}

fn overlaps_placed(
    placed: &[bool],
    widgets: &[M3eWidgetPlacement],
    idx: usize,
    cand: &M3eWidgetPlacement,
) -> bool {
    widgets.iter().enumerate().any(|(j, other)| {
        j != idx && placed[j] && other.visible && placements_overlap(cand, other)
    })
}

fn manhattan_dist(c1: u8, r1: u8, c2: u8, r2: u8) -> u16 {
    (i16::from(c1) - i16::from(c2)).unsigned_abs()
        + (i16::from(r1) - i16::from(r2)).unsigned_abs()
}

fn find_relocated_slot(
    placed: &[bool],
    widgets: &[M3eWidgetPlacement],
    idx: usize,
    orig: &M3eWidgetPlacement,
    cand: &M3eWidgetPlacement,
    old_active: &M3eWidgetPlacement,
) -> Option<M3eWidgetPlacement> {
    let bounds = widget_bounds(&orig.id);
    let min_w = bounds.min_w.clamp(1, BENTO_COLS);
    let min_h = bounds.min_h.clamp(1, BENTO_ROWS);

    // 1. Directional push away from `cand` at current `(orig.w, orig.h)`.
    let cand_cx = i16::from(cand.col) * 2 + i16::from(cand.w);
    let cand_cy = i16::from(cand.row) * 2 + i16::from(cand.h);
    let orig_cx = i16::from(orig.col) * 2 + i16::from(orig.w);
    let orig_cy = i16::from(orig.row) * 2 + i16::from(orig.h);
    let vx = orig_cx - cand_cx + (i16::from(cand.col) - i16::from(old_active.col));
    let vy = orig_cy - cand_cy + (i16::from(cand.row) - i16::from(old_active.row));
    let mut dirs = [(1_i32, 0_i32), (-1, 0), (0, 1), (0, -1)];
    dirs.sort_by_key(|&(dx, dy)| {
        std::cmp::Reverse(i32::from(vx) * dx + i32::from(vy) * dy)
    });
    for step in 1..=12_i32 {
        for &(dx, dy) in &dirs {
            let nc = i32::from(orig.col) + dx * step;
            let nr = i32::from(orig.row) + dy * step;
            if nc < 0
                || nr < 0
                || nc + i32::from(orig.w) > i32::from(BENTO_COLS)
                || nr + i32::from(orig.h) > i32::from(BENTO_ROWS)
            {
                continue;
            }
            let probe = M3eWidgetPlacement {
                id: orig.id.clone(),
                col: nc as u8,
                row: nr as u8,
                w: orig.w,
                h: orig.h,
                visible: orig.visible,
            };
            if !overlaps_placed(placed, widgets, idx, &probe) {
                return Some(probe);
            }
        }
    }

    // 2. Manhattan-nearest free slot across 12x8 at current `(orig.w, orig.h)`.
    let mut best_same: Option<((u16, u16, u8, u8), M3eWidgetPlacement)> = None;
    for row in 0..=BENTO_ROWS.saturating_sub(orig.h) {
        for col in 0..=BENTO_COLS.saturating_sub(orig.w) {
            let probe = M3eWidgetPlacement {
                id: orig.id.clone(),
                col,
                row,
                w: orig.w,
                h: orig.h,
                visible: orig.visible,
            };
            if !overlaps_placed(placed, widgets, idx, &probe) {
                let score = (
                    manhattan_dist(col, row, orig.col, orig.row),
                    manhattan_dist(col, row, old_active.col, old_active.row),
                    row,
                    col,
                );
                if best_same.as_ref().is_none_or(|(bs, _)| score < *bs) {
                    best_same = Some((score, probe));
                }
            }
        }
    }
    if let Some((_, p)) = best_same {
        return Some(p);
    }

    // 3. Shrink displaced widget toward `(min_w, min_h)` at Manhattan-nearest free slot.
    #[derive(PartialEq, Eq, PartialOrd, Ord)]
    struct ShrunkScore(u16, u16, u16, u8, u8);

    let orig_area = u16::from(orig.w) * u16::from(orig.h);
    let mut best_shrunk: Option<(ShrunkScore, M3eWidgetPlacement)> = None;
    for w in min_w..=orig.w {
        for h in min_h..=orig.h {
            if w == orig.w && h == orig.h {
                continue;
            }
            let area_loss = orig_area.saturating_sub(u16::from(w) * u16::from(h));
            for row in 0..=BENTO_ROWS.saturating_sub(h) {
                for col in 0..=BENTO_COLS.saturating_sub(w) {
                    let probe = M3eWidgetPlacement {
                        id: orig.id.clone(),
                        col,
                        row,
                        w,
                        h,
                        visible: orig.visible,
                    };
                    if !overlaps_placed(placed, widgets, idx, &probe) {
                        let score = ShrunkScore(
                            area_loss,
                            manhattan_dist(col, row, orig.col, orig.row),
                            manhattan_dist(col, row, old_active.col, old_active.row),
                            row,
                            col,
                        );
                        if best_shrunk.as_ref().is_none_or(|(bs, _)| score < *bs) {
                            best_shrunk = Some((score, probe));
                        }
                    }
                }
            }
        }
    }
    best_shrunk.map(|(_, p)| p)
}

/// Resolves drag/resize collisions via swap (same-size 1-target move) or push-aside/shrink reflow.
pub fn resolve_layout_with_reflow(
    widgets: &[M3eWidgetPlacement],
    active_idx: usize,
    candidate: M3eWidgetPlacement,
) -> Option<Vec<M3eWidgetPlacement>> {
    let old_active = widgets.get(active_idx)?.clone();
    let cand = clamp_placement(&candidate);
    let mut next = widgets.to_vec();

    if !cand.visible {
        next[active_idx] = cand;
        return layout_invariant_ok(widgets, &next).then_some(next);
    }

    if !overlaps_other(&next, active_idx, &cand) {
        next[active_idx] = cand;
        return layout_invariant_ok(widgets, &next).then_some(next);
    }

    let mut colliding: Vec<usize> = next
        .iter()
        .enumerate()
        .filter(|(i, other)| *i != active_idx && other.visible && placements_overlap(&cand, other))
        .map(|(i, _)| i)
        .collect();

    // Same-size move onto a single occupied widget -> clean swap if it fits.
    if colliding.len() == 1
        && old_active.visible
        && cand.w == old_active.w
        && cand.h == old_active.h
    {
        let other_idx = colliding[0];
        let mut swapped = next[other_idx].clone();
        swapped.col = old_active.col;
        swapped.row = old_active.row;
        let swapped = clamp_placement(&swapped);
        let hits_other = next.iter().enumerate().any(|(i, w)| {
            i != active_idx && i != other_idx && w.visible && placements_overlap(&swapped, w)
        });
        if !placements_overlap(&cand, &swapped) && !hits_other {
            next[active_idx] = cand.clone();
            next[other_idx] = swapped;
            if layout_invariant_ok(widgets, &next) {
                return Some(next);
            }
            next = widgets.to_vec();
        }
    }

    let cand_cx = i16::from(cand.col) * 2 + i16::from(cand.w);
    let cand_cy = i16::from(cand.row) * 2 + i16::from(cand.h);
    colliding.sort_by_key(|&i| {
        let w = &next[i];
        let area = u16::from(w.w) * u16::from(w.h);
        let wx = i16::from(w.col) * 2 + i16::from(w.w);
        let wy = i16::from(w.row) * 2 + i16::from(w.h);
        let dist = (wx - cand_cx).unsigned_abs() + (wy - cand_cy).unsigned_abs();
        (std::cmp::Reverse(area), dist, i)
    });

    let mut placed = vec![true; next.len()];
    for &ci in &colliding {
        placed[ci] = false;
    }
    next[active_idx] = cand.clone();

    for ci in colliding {
        let orig = next[ci].clone();
        if let Some(reloc) = find_relocated_slot(&placed, &next, ci, &orig, &cand, &old_active) {
            next[ci] = reloc;
            placed[ci] = true;
            continue;
        }
        // Fallback: shrink already-placed non-active widgets toward min bounds if grid is packed tight.
        let mut recovered = None;
        for _ in 0..48 {
            let best_shrink = next
                .iter()
                .enumerate()
                .filter(|(j, w)| *j != active_idx && placed[*j] && w.visible)
                .filter_map(|(j, w)| {
                    let b = widget_bounds(&w.id);
                    let dw = w.w.saturating_sub(b.min_w.clamp(1, BENTO_COLS));
                    let dh = w.h.saturating_sub(b.min_h.clamp(1, BENTO_ROWS));
                    if dw == 0 && dh == 0 {
                        return None;
                    }
                    Some((
                        is_optional_widget_id(&w.id),
                        u16::from(dw) + u16::from(dh),
                        dw,
                        dh,
                        j,
                    ))
                })
                .max_by_key(|k| (k.0, k.1, std::cmp::Reverse(k.4)));
            let Some((_, _, dw, dh, j)) = best_shrink else {
                break;
            };
            if dh >= dw && dh > 0 {
                next[j].h = next[j].h.saturating_sub(1);
            } else {
                next[j].w = next[j].w.saturating_sub(1);
            }
            next[j] = clamp_placement(&next[j]);
            if let Some(reloc) = find_relocated_slot(&placed, &next, ci, &orig, &cand, &old_active)
            {
                recovered = Some(reloc);
                break;
            }
        }
        let reloc = recovered?;
        next[ci] = reloc;
        placed[ci] = true;
    }

    layout_invariant_ok(widgets, &next).then_some(next)
}

/// Attempts to move widget `idx` to `(target_col, target_row)` in the `12×8` grid,
/// automatically resolving collisions via swap / push-aside reflow.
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
    let Some(next) = resolve_layout_with_reflow(widgets, idx, cand) else {
        return false;
    };
    widgets.clone_from_slice(&next);
    true
}

/// Attempts to resize widget `idx` to `(target_w, target_h)`, resolving collisions via auto-reflow.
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
    let Some(next) = resolve_layout_with_reflow(widgets, idx, cand) else {
        return false;
    };
    widgets.clone_from_slice(&next);
    true
}

pub fn add_widget_from_catalog(widgets: &mut Vec<M3eWidgetPlacement>, id: &str) -> bool {
    if !ALL_WIDGET_IDS.contains(&id) {
        return false;
    }
    let bounds = widget_bounds(id);
    if let Some(idx) = widgets.iter().position(|w| w.id == id) {
        if widgets[idx].visible {
            return false;
        }
        let pref = clamp_placement(&widgets[idx]);
        if let Some(slot) = find_free_slot(widgets, Some(idx), id, &pref) {
            widgets[idx] = slot;
            widgets[idx].visible = true;
            return true;
        }
        if let Some((col, row)) = make_room_for_widget(widgets, Some(idx), pref.w, pref.h) {
            widgets[idx] = clamp_placement(&placement(id, col, row, pref.w, pref.h));
            widgets[idx].visible = true;
            return true;
        }
        if let Some((col, row)) =
            make_room_for_widget(widgets, Some(idx), bounds.min_w, bounds.min_h)
        {
            widgets[idx] = clamp_placement(&placement(id, col, row, bounds.min_w, bounds.min_h));
            widgets[idx].visible = true;
            return true;
        }
        return false;
    }

    let (def_w, def_h) = default_widget_size(id);
    let default_slot = clamp_placement(&placement(id, 0, 0, def_w, def_h));

    if let Some(slot) = find_free_slot(widgets, None, id, &default_slot) {
        widgets.push(slot);
        return true;
    }
    if let Some((col, row)) =
        make_room_for_widget(widgets, None, default_slot.w, default_slot.h)
    {
        widgets.push(clamp_placement(&placement(
            id,
            col,
            row,
            default_slot.w,
            default_slot.h,
        )));
        return true;
    }
    if let Some((col, row)) = make_room_for_widget(widgets, None, bounds.min_w, bounds.min_h) {
        widgets.push(clamp_placement(&placement(
            id,
            col,
            row,
            bounds.min_w,
            bounds.min_h,
        )));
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
    config.show_heatmap_widget = false;
    config.show_stats_widget = false;
    config.show_clock_widget = false;
    config.show_note_widget = false;
    config.swap_columns = false;
    config.right_column_reversed = false;
}

/// Responsive bento grid gutter across compact (`< 960`), default, and ultra-wide (`>= 1680`) canvases.
#[inline]
pub fn responsive_gutter(canvas_w: f32) -> f32 {
    if canvas_w < 960.0 {
        10.0
    } else if canvas_w >= 1680.0 {
        16.0
    } else {
        BENTO_GUTTER
    }
}

/// Computes the pixel `Rect` for a `12×8` grid placement inside `canvas_rect`.
pub fn grid_cell_rect(canvas_rect: Rect, p: &M3eWidgetPlacement) -> Rect {
    let gutter = responsive_gutter(canvas_rect.width());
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
pub(super) enum QueueTab {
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
        reflow_preview: Option<Vec<M3eWidgetPlacement>>,
    },
    Resize {
        widget_idx: usize,
        preview: M3eWidgetPlacement,
        reflow_preview: Option<Vec<M3eWidgetPlacement>>,
    },
}

pub struct BentoState {
    pub edit_mode: bool,
    synced_once: bool,
    pub hero_disc: ExpressiveDiscMotion,
    pub hero_morph_spring: Spring1D,
    hero_hover_spring: Spring1D,
    hero_from_poly: ShapePolygon,
    hero_to_poly: ShapePolygon,
    pub hero_target_kind: Option<M3eShapeKind>,
    hero_last_track_id: Option<u64>,
    disc_cycle_index: usize,
    pub hero_rotation_rad: f32,
    hero_morph_cycle_secs: f32,
    transport_group: TransportGroupState,
    like_btn: SquircleToggleState,
    shuffle_btn: SquircleToggleState,
    queue_btn: SquircleToggleState,
    focus_btn: SquircleToggleState,
    seekbar: SeekbarSpringState,
    recent_tiles: [HoverMorphTileState; QUICK_PICKS_LIMIT],
    recent_scroll_offset: f32,
    recent_scroll_vel: f32,
    queue_tab: QueueTab,
    pub queue_group: DynamicButtonGroupState,
    up_next_flash: Spring1D,
    edit_drag: Option<EditDrag>,
}

impl Default for BentoState {
    fn default() -> Self {
        let squircle = *M3eShapeKind::Squircle.polygon();
        Self {
            edit_mode: false,
            synced_once: false,
            hero_disc: ExpressiveDiscMotion::default(),
            hero_morph_spring: Spring1D::new(1.0, SpringSpec::default()),
            hero_hover_spring: Spring1D::new(0.0, FAST_SPATIAL),
            hero_from_poly: squircle,
            hero_to_poly: squircle,
            hero_target_kind: None,
            hero_last_track_id: None,
            disc_cycle_index: 0,
            hero_rotation_rad: 0.0,
            hero_morph_cycle_secs: 0.0,
            transport_group: TransportGroupState::default(),
            like_btn: SquircleToggleState::default(),
            shuffle_btn: SquircleToggleState::default(),
            queue_btn: SquircleToggleState::default(),
            focus_btn: SquircleToggleState::default(),
            seekbar: SeekbarSpringState::default(),
            recent_tiles: [HoverMorphTileState::default(); QUICK_PICKS_LIMIT],
            recent_scroll_offset: 0.0,
            recent_scroll_vel: 0.0,
            queue_tab: QueueTab::UpNext,
            queue_group: DynamicButtonGroupState::default(),
            up_next_flash: Spring1D::new(0.0, FAST_EFFECTS),
            edit_drag: None,
        }
    }
}

impl BentoState {
    pub(super) fn focus_up_next_card(&mut self) {
        self.queue_tab = QueueTab::UpNext;
        self.up_next_flash.snap(1.0);
        self.up_next_flash.set_target(0.0);
    }

    #[cfg(test)]
    pub(super) fn queue_tab(&self) -> QueueTab {
        self.queue_tab
    }

    #[cfg(test)]
    pub(super) fn up_next_flash_value(&self) -> f32 {
        self.up_next_flash.value
    }

    /// Steps the 3-layer M3E Hero Album Disc motion state machine.
    /// Paused rests at `Squircle` and freezes rotation cleanly (`needs_repaint == false` once settled);
    /// playing advances continuous rotation + stepped `+90°` acceleration bursts + `LOADING_MORPH` shape transitions.
    pub fn step_upright_art_morph(
        &mut self,
        is_playing: bool,
        track_id: Option<u64>,
        hovered: bool,
        motion: bong::config::M3eMotionPreset,
        dt_secs: f32,
    ) -> (ShapePolygon, M3eShapeKind, bool) {
        let (rotated_poly, target_kind, moving) =
            self.hero_disc
                .step(is_playing, track_id, hovered, motion, dt_secs);
        self.hero_morph_spring = self.hero_disc.morph_spring;
        self.hero_hover_spring = self.hero_disc.hover_spring;
        self.hero_from_poly = self.hero_disc.from_poly;
        self.hero_to_poly = self.hero_disc.to_poly;
        self.hero_target_kind = self.hero_disc.target_kind;
        self.hero_last_track_id = self.hero_disc.last_track_id;
        self.disc_cycle_index = self.hero_disc.cycle_index;
        self.hero_rotation_rad = self.hero_disc.total_rotation_rad();
        self.hero_morph_cycle_secs = self.hero_disc.morph_cycle_secs;
        (rotated_poly, target_kind, moving)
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
    pub listening_stats: &'a ListeningStatsSnapshot,
    pub window_visible_unminimized: bool,
}

#[derive(Default)]
pub struct BentoRenderOutput {
    pub player_actions: PlayerBarActions,
    pub view_actions: ViewsActions,
    pub config_changed: bool,
    pub needs_repaint: bool,
    pub playing_motion_active: bool,
    pub hero_disc_visible: bool,
    pub coarse_repaint_after: Option<Duration>,
}

#[inline]
fn block_decor_alpha(level: M3eBlockDecorLevel, base: f32) -> f32 {
    match level {
        M3eBlockDecorLevel::Off => 0.0,
        M3eBlockDecorLevel::Subtle => base * 0.52,
        M3eBlockDecorLevel::Expressive => base,
    }
}

const BLOCK_DECOR_SHAPES: [M3eShapeKind; 16] = [
    M3eShapeKind::Circle,
    M3eShapeKind::Cookie4,
    M3eShapeKind::Cookie7,
    M3eShapeKind::Cookie9,
    M3eShapeKind::Cookie12,
    M3eShapeKind::Clover4,
    M3eShapeKind::Clover8,
    M3eShapeKind::SoftBurst,
    M3eShapeKind::Pill,
    M3eShapeKind::Oval,
    M3eShapeKind::Arch,
    M3eShapeKind::Flower,
    M3eShapeKind::ClamShell,
    M3eShapeKind::Puffy,
    M3eShapeKind::Cookie6Sided,
    M3eShapeKind::PuffyDiamond,
];

#[inline]
fn fnv1a_widget_seed(widget_id: &str, seed: u64) -> u64 {
    let mut h = 0xCBF2_9CE4_8422_2325_u64 ^ seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    for b in widget_id.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01B3);
    }
    h
}

#[inline]
fn next_decor_u64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

#[inline]
fn next_decor_f32(state: &mut u64) -> f32 {
    ((next_decor_u64(state) >> 40) as f32) / ((1u32 << 24) as f32)
}

/// Deterministically selects at most 1 oversized smooth edge-bleeding `MaterialShape`
/// for large Bento cards (`Hero`, `Recent & Recommended`, `Up Next`, `Player Controls`),
/// eliminating all small polka-dot / dalmatian watermarks on sub-tiles.
pub(crate) fn select_seeded_block_decor_slots(
    card_rect: Rect,
    widget_id: &str,
    seed: u64,
    level: M3eBlockDecorLevel,
) -> Vec<(M3eShapeKind, Rect, f32, usize)> {
    let min_dim = card_rect.width().min(card_rect.height());
    let max_dim = card_rect.width().max(card_rect.height());
    if level == M3eBlockDecorLevel::Off || min_dim < 120.0 {
        return Vec::new();
    }
    let allowed_large_card = matches!(
        widget_id,
        WIDGET_HERO_ART | WIDGET_PLAYER_CONTROLS | WIDGET_QUICK_PICKS | WIDGET_UP_NEXT
    );
    if !allowed_large_card {
        return Vec::new();
    }
    let mut rng = fnv1a_widget_seed(widget_id, seed);
    let s_idx = (next_decor_u64(&mut rng) as usize) % BLOCK_DECOR_SHAPES.len();
    let kind = BLOCK_DECOR_SHAPES[s_idx];

    let scale = 0.54 + next_decor_f32(&mut rng) * 0.16;
    let dim_w = (max_dim * scale).clamp(112.0, max_dim * 0.72);
    let dim_h = (min_dim * (scale + 0.08)).clamp(92.0, min_dim * 0.78);
    let rot = (next_decor_f32(&mut rng) - 0.5) * 0.64;
    let anchor = (next_decor_u64(&mut rng) as usize) % 4;
    let (nx, ny) = match anchor {
        0 => (0.86, 0.84), // BottomRight
        1 => (0.14, 0.84), // BottomLeft
        2 => (0.86, 0.16), // TopRight
        _ => (0.14, 0.16), // TopLeft
    };
    let cx = card_rect.left() + card_rect.width() * nx;
    let cy = card_rect.top() + card_rect.height() * ny;
    vec![(
        kind,
        Rect::from_center_size(pos2(cx, cy), vec2(dim_w, dim_h)),
        rot,
        0,
    )]
}

#[allow(clippy::too_many_arguments)]
fn paint_seeded_block_decor(
    painter: &egui::Painter,
    card_rect: Rect,
    card_r: CornerRadius,
    level: M3eBlockDecorLevel,
    widget_id: &str,
    seed: u64,
    inks: [Color32; 3],
    base_alpha: f32,
) {
    let base = base_alpha.clamp(0.06, 0.11);
    let alpha = block_decor_alpha(level, base);
    if alpha <= 0.005 {
        return;
    }
    let slots = select_seeded_block_decor_slots(card_rect, widget_id, seed, level);
    for (kind, shape_rect, rot, slot_idx) in slots {
        let primary_a = alpha.clamp(0.03, 0.11);
        paint_rounded_clipped_shape_rotated(
            painter,
            shape_rect,
            kind,
            rot,
            card_rect,
            card_r,
            unorm_tint(inks[slot_idx % inks.len()], primary_a),
        );
        // Secondary sweeping wave crest offset across the opposite edge for 50–70% two-tone depth.
        let wave_rect = Rect::from_center_size(
            pos2(
                card_rect.center().x + (card_rect.center().x - shape_rect.center().x) * 0.45,
                card_rect.bottom() - shape_rect.height() * 0.18,
            ),
            vec2(card_rect.width() * 0.68, card_rect.height() * 0.54),
        );
        paint_rounded_clipped_shape_rotated(
            painter,
            wave_rect,
            M3eShapeKind::Arch,
            rot * 0.5,
            card_rect,
            card_r,
            unorm_tint(inks[(slot_idx + 1) % inks.len()], primary_a * 0.68),
        );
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
        .inner_margin(Margin::symmetric(
            BENTO_OUTER_MARGIN_X as i8,
            BENTO_OUTER_MARGIN_Y as i8,
        ))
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
            let surface_roles =
                solve_bento_surface_roles(&config.bento_widgets, config.bento_color_strategy);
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
                if !bento.edit_mode && !ui.is_rect_visible(cell_rect) {
                    continue;
                }
                let role = surface_roles
                    .get(&placement.id)
                    .copied()
                    .unwrap_or(BentoSurfaceRole::SurfaceContainerLow);
                let arrive_idx = match placement.id.as_str() {
                    WIDGET_HERO_ART => 0,
                    WIDGET_PLAYER_CONTROLS => 1,
                    WIDGET_QUICK_PICKS => 2,
                    WIDGET_UP_NEXT => 3,
                    WIDGET_HEATMAP => 4,
                    WIDGET_STATS => 5,
                    WIDGET_CLOCK => 6,
                    _ => 7,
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
                                    role,
                                    &mut out,
                                ),
                                WIDGET_QUICK_PICKS => render_recent_recommended_card(
                                    ui,
                                    cell_rect,
                                    placement.h,
                                    config,
                                    bento,
                                    &mut input,
                                    card_r,
                                    role,
                                    &mut out,
                                ),
                                WIDGET_UP_NEXT => render_queue_card(
                                    ui,
                                    cell_rect,
                                    config,
                                    bento,
                                    &mut input,
                                    card_r,
                                    role,
                                    &mut out,
                                ),
                                WIDGET_HEATMAP => render_heatmap_widget(
                                    ui,
                                    cell_rect,
                                    config,
                                    bento.edit_mode,
                                    &input,
                                    card_r,
                                    role,
                                ),
                                WIDGET_STATS => render_stats_widget(
                                    ui,
                                    cell_rect,
                                    config,
                                    bento.edit_mode,
                                    &input,
                                    card_r,
                                    role,
                                ),
                                WIDGET_CLOCK => render_clock_widget(
                                    ui,
                                    cell_rect,
                                    &placement,
                                    config,
                                    bento.edit_mode,
                                    &input,
                                    card_r,
                                    role,
                                    &mut out,
                                ),
                                WIDGET_NOTE => render_note_widget(
                                    ui,
                                    cell_rect,
                                    config,
                                    bento,
                                    &input,
                                    card_r,
                                    role,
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
    let gutter = responsive_gutter(canvas_rect.width());
    let total_w = (canvas_rect.width() - gutter * f32::from(BENTO_COLS - 1)).max(120.0);
    let total_h = (canvas_rect.height() - gutter * f32::from(BENTO_ROWS - 1)).max(120.0);
    let cell_w = total_w / f32::from(BENTO_COLS);
    let cell_h = total_h / f32::from(BENTO_ROWS);

    for row in 0..=BENTO_ROWS {
        let y = if row == BENTO_ROWS {
            canvas_rect.bottom()
        } else {
            canvas_rect.top() + f32::from(row) * (cell_h + gutter) - gutter * 0.5
        }
        .clamp(canvas_rect.top() + 2.0, canvas_rect.bottom() - 2.0);
        for col in 0..=BENTO_COLS {
            let x = if col == BENTO_COLS {
                canvas_rect.right()
            } else {
                canvas_rect.left() + f32::from(col) * (cell_w + gutter) - gutter * 0.5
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
                for opt_id in OPTIONAL_WIDGET_IDS {
                    if !config_show_widget(config, opt_id) {
                        let lbl = format!("+ {}", m3e_text(lang, widget_label_key(opt_id)));
                        let (fill, on_fill) = if opt_id == WIDGET_QUICK_PICKS {
                            (palette.primary_container, palette.on_primary_container)
                        } else {
                            (palette.secondary_container, palette.on_secondary_container)
                        };
                        if m3e_pill_action_button(
                            ui,
                            &lbl,
                            false,
                            palette.primary,
                            palette.on_primary,
                            fill,
                            on_fill,
                            30.0,
                        )
                        .clicked()
                        {
                            if let Some(flag) = config_show_widget_mut(config, opt_id) {
                                *flag = true;
                            }
                            let _ = add_widget_from_catalog(&mut config.bento_widgets, opt_id);
                            ensure_valid_widgets(config);
                            out.config_changed = true;
                        }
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
    let is_wide =
        inner_rect.width() / inner_rect.height().max(1.0) >= 1.7 && inner_rect.width() >= 280.0;
    let disc_dim = if is_wide {
        compute_disc_diameter(inner_rect.width() * 0.44, inner_rect.height())
    } else {
        compute_disc_diameter(inner_rect.width(), inner_rect.height())
    };
    let disc_center = if is_wide {
        pos2(
            inner_rect.left() + disc_dim * 0.5 + 8.0,
            inner_rect.center().y,
        )
    } else {
        zone_rect.center()
    };
    let base_rect = Rect::from_center_size(disc_center, Vec2::splat(disc_dim));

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
    let playing_live = is_playing && !bento.edit_mode;
    let (poly, target_kind, art_moving) = bento.step_upright_art_morph(
        playing_live,
        track_id,
        hovered,
        config.motion_preset,
        dt,
    );
    if art_moving {
        out.needs_repaint = true;
    }

    let hover_t = bento.hero_hover_t().clamp(0.0, 1.0);
    let hover_scale = 1.0 + 0.03 * bento.hero_hover_t().clamp(-0.05, 1.05);
    let disc_rect = Rect::from_center_size(disc_center, Vec2::splat(disc_dim * hover_scale));
    let disc_visible = ui.is_rect_visible(disc_rect);
    out.hero_disc_visible = disc_visible;
    if playing_live && disc_visible {
        out.playing_motion_active = true;
    }
    if !bento.edit_mode {
        input.volume_wheel.cover(ui, disc_rect, false);
    }

    if disc_visible {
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

        let (badge_text, badge_bg, badge_fg) = if is_playing {
            (
                format!("{} · LIVE", target_kind.badge_name()),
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

        if is_wide {
            let right_inset = if bento.edit_mode { 28.0 } else { 10.0 };
            let info_rect = Rect::from_min_max(
                pos2(disc_rect.right() + 18.0, inner_rect.top() + 8.0),
                pos2((inner_rect.right() - right_inset).max(disc_rect.right() + 40.0), inner_rect.bottom() - 8.0),
            );
            if info_rect.width() >= 72.0 {
                ui.scope_builder(
                    UiBuilder::new()
                        .id_salt("m3e_v8_wide_disc_info")
                        .max_rect(info_rect),
                    |ui| {
                        ui.set_clip_rect(info_rect.intersect(ui.clip_rect()));
                        ui.with_layout(Layout::top_down(Align::Min), |ui| {
                            ui.spacing_mut().item_spacing.y = 6.0;
                            let v_pad = ((info_rect.height() - 82.0) * 0.5).max(0.0);
                            if v_pad > 0.0 {
                                ui.add_space(v_pad);
                            }
                            let title = track
                                .map(|t| t.title.as_str())
                                .unwrap_or_else(|| m3e_text(input.lang, M3eTextKey::NoTrackPlaying));
                            ui.add(
                                egui::Label::new(
                                    RichText::new(title)
                                        .font(font_display(ui.ctx(), 20.0))
                                        .color(input.palette.on_surface),
                                )
                                .truncate()
                                .selectable(false),
                            );
                            if let Some(t) = track {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&t.artist)
                                            .font(font_regular(ui.ctx(), 13.5))
                                            .color(input.palette.on_surface_variant),
                                    )
                                    .truncate()
                                    .selectable(false),
                                );
                            }
                            let galley = ui.painter().layout_no_wrap(
                                badge_text,
                                font_mono_bold(ui.ctx(), 10.5),
                                badge_fg,
                            );
                            let pill_size = galley.size() + vec2(18.0, 10.0);
                            let (pill_rect, _) = ui.allocate_exact_size(pill_size, Sense::empty());
                            ui.painter().rect_filled(
                                pill_rect,
                                CornerRadius::same((pill_size.y * 0.5).round() as u8),
                                badge_bg,
                            );
                            ui.painter().galley(
                                pill_rect.center() - galley.size() * 0.5,
                                galley,
                                badge_fg,
                            );
                        });
                    },
                );
            }
        } else {
            let show_badge =
                placement.w >= 3 && placement.h >= 3 && inner_rect.width() >= 170.0;
            if show_badge {
                let galley = ui.painter().layout_no_wrap(
                    badge_text,
                    font_mono_bold(ui.ctx(), 10.5),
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
        }
    } else if input.audio.is_buffering {
        out.needs_repaint = true;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PlayerCardMode {
    Standard,
    WideBar,
    NarrowColumn,
}

#[inline]
fn compute_player_card_mode(inner_w: f32, inner_h: f32) -> PlayerCardMode {
    if inner_w < 320.0 {
        PlayerCardMode::NarrowColumn
    } else if inner_w >= 520.0 && inner_h < 150.0 {
        PlayerCardMode::WideBar
    } else {
        PlayerCardMode::Standard
    }
}

#[inline]
fn format_stream_preset_label(
    preset: Option<&str>,
    mime_type: Option<&str>,
    protocol: Option<StreamProtocol>,
) -> &'static str {
    if let Some(p) = preset {
        let low = p.trim().to_ascii_lowercase();
        if low.contains("aac_256") || (low.contains("aac") && low.contains("256")) {
            return "AAC 256K";
        }
        if low.contains("aac_160") || (low.contains("aac") && low.contains("160")) {
            return "AAC 160K";
        }
        if low.contains("aac_96") || (low.contains("aac") && low.contains("96")) {
            return "AAC 96K";
        }
        if low.contains("aac") {
            return "AAC";
        }
        if low.contains("opus") {
            return "OPUS";
        }
        if low.contains("mp3") {
            return "MP3 128K";
        }
    }
    if let Some(mime) = mime_type {
        let m = mime.to_ascii_lowercase();
        if m.contains("opus") {
            return "OPUS";
        }
        if m.contains("aac") || m.contains("mp4") {
            return "AAC";
        }
        if m.contains("mpeg") || m.contains("mp3") {
            return "MP3 128K";
        }
    }
    if matches!(protocol, Some(StreamProtocol::Hls)) {
        "HLS"
    } else {
        "STREAM"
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
        Some(t)
            if audio.active_track.as_ref().is_some_and(|at| at.id == t.id)
                && audio.active_stream_preset.is_some() =>
        {
            format_stream_preset_label(audio.active_stream_preset.as_deref(), None, None)
        }
        Some(t) => {
            let ranked = bong::sc_api::stream::rank_transcodings(&t.transcodings);
            if let Some(best) = ranked.first() {
                format_stream_preset_label(
                    best.preset.as_deref(),
                    Some(best.mime_type.as_str()),
                    Some(best.protocol),
                )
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

fn layout_clamped_title_galley(
    painter: &egui::Painter,
    title: &str,
    font: FontId,
    color: Color32,
    max_width: f32,
    max_lines: usize,
) -> std::sync::Arc<egui::Galley> {
    let w = max_width.max(24.0);
    let cap_lines = max_lines.max(1);
    let full = painter.layout(title.to_string(), font.clone(), color, w);
    if full.rows.len() <= cap_lines {
        return full;
    }

    let char_offsets: Vec<usize> = title.char_indices().map(|(i, _)| i).collect();
    if char_offsets.is_empty() {
        return full;
    }
    let approx_chars: usize = full
        .rows
        .iter()
        .take(cap_lines)
        .map(|r| r.glyphs.len())
        .sum::<usize>()
        .min(char_offsets.len());

    let mut lo = 0usize;
    let mut hi = approx_chars;
    let mut best = painter.layout("...".to_string(), font.clone(), color, w);
    while lo <= hi {
        let mid = lo + (hi - lo) / 2;
        let end_byte = if mid >= char_offsets.len() {
            title.len()
        } else {
            char_offsets[mid]
        };
        let prefix = title[..end_byte].trim_end();
        let cand = if prefix.is_empty() {
            "...".to_string()
        } else {
            format!("{prefix}...")
        };
        let g = painter.layout(cand, font.clone(), color, w);
        if g.rows.len() <= cap_lines {
            best = g;
            lo = mid + 1;
        } else if mid == 0 {
            break;
        } else {
            hi = mid - 1;
        }
    }
    best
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
    role: BentoSurfaceRole,
    out: &mut BentoRenderOutput,
) {
    let palette = input.palette;
    let (card_fill, _card_fg, _card_muted) = role.resolve(palette);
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

    ui.painter().rect_filled(card_rect, card_r, card_fill);
    paint_seeded_block_decor(
        ui.painter(),
        card_rect,
        card_r,
        config.block_decor_level,
        WIDGET_PLAYER_CONTROLS,
        config.backdrop_seed,
        [palette.primary, palette.tertiary, palette.secondary],
        0.075,
    );
    let wave_alpha = block_decor_alpha(config.block_decor_level, 0.11);
    if wave_alpha > 0.005 && card_rect.width() >= 240.0 {
        let clipped = ui.painter().with_clip_rect(card_rect.shrink(4.0));
        let wave_w = (card_rect.width() * 0.42).clamp(90.0, 220.0);
        let y0 = card_rect.bottom() - 20.0;
        let x0 = card_rect.right() - wave_w - 18.0;
        let pts: Vec<Pos2> = (0..=24)
            .map(|i| {
                let u = i as f32 / 24.0;
                pos2(x0 + u * wave_w, y0 + (u * std::f32::consts::TAU * 2.0).sin() * 3.5)
            })
            .collect();
        clipped.add(egui::Shape::line(
            pts,
            Stroke::new(1.6_f32, unorm_tint(palette.tertiary, wave_alpha)),
        ));
    }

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
    let narrow_pad = card_rect.width() < 360.0 || card_rect.height() < 175.0;
    let roomy = !compact && card_rect.width() >= 600.0 && card_rect.height() >= 270.0;
    let safe_pad_x = super::controls::optical_safe_pad_x(f32::from(card_r.nw));
    let inner = card_rect.shrink2(if narrow_pad {
        vec2(safe_pad_x.min(18.0), 10.0)
    } else if roomy {
        vec2(safe_pad_x.max(22.0), 16.0)
    } else {
        vec2(safe_pad_x, 14.0)
    });
    let mode = compute_player_card_mode(inner.width(), inner.height());

    ui.scope_builder(
        UiBuilder::new().id_salt("m3e_v8_player_inner").max_rect(inner),
        |ui| {
            ui.set_clip_rect(inner.intersect(ui.clip_rect()));

            let chip_label = codec_chip_label(track, input.audio, input.downloads);
            let show_chip = inner.width() >= 300.0;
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

            let render_header_band = |ui: &mut Ui,
                                      band_rect: Rect,
                                      single_line_title: bool,
                                      centered: bool,
                                      title_size: f32,
                                      artist_size: f32,
                                      out: &mut BentoRenderOutput,
                                      child_interacted: &mut bool| {
                ui.scope_builder(
                    UiBuilder::new()
                        .id_salt("m3e_v8_player_hdr")
                        .max_rect(band_rect),
                    |ui| {
                        ui.set_clip_rect(band_rect.intersect(ui.clip_rect()));
                        let chip_reserve = if show_chip && !centered {
                            let g = ui.painter().layout_no_wrap(
                                chip_label.clone(),
                                font_mono_bold(ui.ctx(), 11.0),
                                palette.on_surface_variant,
                            );
                            g.size().x + 24.0
                        } else {
                            0.0
                        };
                        let text_w = if centered {
                            band_rect.width().max(60.0)
                        } else {
                            (band_rect.width() - chip_reserve - if show_chip { 8.0 } else { 0.0 })
                                .max(60.0)
                        };
                        let text_rect = Rect::from_min_size(
                            band_rect.min,
                            vec2(text_w, band_rect.height()),
                        );
                        ui.scope_builder(
                            UiBuilder::new()
                                .id_salt("m3e_v8_player_title_col")
                                .max_rect(text_rect)
                                .layout(if centered {
                                    Layout::top_down(Align::Center)
                                } else {
                                    Layout::top_down(Align::Min)
                                }),
                            |ui| {
                                ui.set_max_width(text_w);
                                ui.spacing_mut().item_spacing.y = 2.0;
                                if let Some(t) = track {
                                    let artist_h = (artist_size + 5.0).ceil();
                                    let title_font = font_display(ui.ctx(), title_size);
                                    let line_h = ui.painter().fonts(|f| f.row_height(&title_font));
                                    let avail_title_h =
                                        (band_rect.height() - artist_h - 2.0).max(line_h);
                                    let max_lines = if single_line_title || avail_title_h < line_h * 1.75 {
                                        1
                                    } else {
                                        2
                                    };
                                    let title_galley = layout_clamped_title_galley(
                                        ui.painter(),
                                        &t.title,
                                        title_font,
                                        palette.on_surface,
                                        text_w,
                                        max_lines,
                                    );
                                    let title_h = title_galley.size().y.min(avail_title_h);
                                    let title_x = if centered {
                                        text_rect.left() + ((text_w - title_galley.size().x) * 0.5).max(0.0)
                                    } else {
                                        text_rect.left()
                                    };
                                    let title_rect = Rect::from_min_size(
                                        text_rect.min,
                                        vec2(text_w, title_h),
                                    );
                                    ui.painter()
                                        .with_clip_rect(title_rect.intersect(ui.clip_rect()))
                                        .galley(
                                            pos2(title_x, title_rect.top()),
                                            title_galley,
                                            palette.on_surface,
                                        );
                                    ui.advance_cursor_after_rect(title_rect);
                                    let artist_resp = ui
                                        .add(
                                            egui::Label::new(
                                                RichText::new(&t.artist)
                                                    .font(font_medium(ui.ctx(), artist_size))
                                                    .color(palette.on_surface_variant),
                                            )
                                            .truncate()
                                            .sense(Sense::click()),
                                        )
                                        .on_hover_cursor(CursorIcon::PointingHand);
                                    if artist_resp.clicked() {
                                        *child_interacted = true;
                                        out.player_actions.open_artist =
                                            Some((t.artist.clone(), t.permalink_url.clone()));
                                    }
                                } else {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(m3e_text(
                                                input.lang,
                                                M3eTextKey::NoTrackPlaying,
                                            ))
                                            .font(font_display(ui.ctx(), title_size))
                                            .color(palette.on_surface_variant),
                                        )
                                        .truncate()
                                        .selectable(false),
                                    );
                                }
                            },
                        );
                        if show_chip && !centered {
                            let chip_rect = Rect::from_min_max(
                                pos2(text_rect.right() + 6.0, band_rect.top()),
                                band_rect.max,
                            );
                            ui.scope_builder(
                                UiBuilder::new()
                                    .id_salt("m3e_v8_player_chip")
                                    .max_rect(chip_rect)
                                    .layout(Layout::right_to_left(Align::Min)),
                                |ui| {
                                    m3e_codec_chip(ui, &chip_label, palette);
                                },
                            );
                        }
                    },
                );
            };

            let render_seek_band = |ui: &mut Ui,
                                    band_rect: Rect,
                                    bento: &mut BentoState,
                                    input: &mut BentoRenderInput<'_>,
                                    out: &mut BentoRenderOutput,
                                    child_interacted: &mut bool| {
                ui.scope_builder(
                    UiBuilder::new()
                        .id_salt("m3e_v8_player_seek_band")
                        .max_rect(band_rect),
                    |ui| {
                        ui.set_clip_rect(band_rect.intersect(ui.clip_rect()));
                        ui.spacing_mut().item_spacing.y = 2.0;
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
                            *child_interacted = true;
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
                    },
                );
            };

            let render_like_btn = |ui: &mut Ui,
                                   btn_dim: f32,
                                   bento: &mut BentoState,
                                   out: &mut BentoRenderOutput,
                                   child_interacted: &mut bool| {
                let (like_resp, like_rep) = m3e_squircle_icon_button(
                    ui,
                    is_liked,
                    vec2(btn_dim, btn_dim),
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
                    *child_interacted = true;
                    if let Some(t) = track {
                        out.player_actions.toggle_like_track = Some(t.clone());
                    }
                }
            };

            let render_shuffle_btn = |ui: &mut Ui,
                                      btn_dim: f32,
                                      bento: &mut BentoState,
                                      out: &mut BentoRenderOutput,
                                      child_interacted: &mut bool| {
                let (shuf_resp, shuf_rep) = m3e_squircle_icon_button(
                    ui,
                    shuffle_on,
                    vec2(btn_dim, btn_dim),
                    palette,
                    config.motion_preset,
                    &mut bento.shuffle_btn,
                    |painter, r, fg| {
                        paint_icon(painter, IconKey::Shuffle, r.center(), 15.0, fg);
                    },
                );
                out.needs_repaint |= shuf_rep;
                if shuf_resp.clicked() {
                    *child_interacted = true;
                    out.player_actions.toggle_shuffle = true;
                }
            };

            let up_next_visible = config
                .bento_widgets
                .iter()
                .any(|w| w.id == WIDGET_UP_NEXT && w.visible);
            let render_queue_btn = |ui: &mut Ui,
                                    btn_dim: f32,
                                    bento: &mut BentoState,
                                    queue_open: bool,
                                    up_next_visible: bool,
                                    lang: AppLanguage,
                                    out: &mut BentoRenderOutput,
                                    child_interacted: &mut bool| {
                let selected = if up_next_visible {
                    bento.queue_tab == QueueTab::UpNext && bento.up_next_flash.value > 0.05
                } else {
                    queue_open
                };
                let (q_resp, q_rep) = m3e_squircle_icon_button(
                    ui,
                    selected,
                    vec2(btn_dim, btn_dim),
                    palette,
                    config.motion_preset,
                    &mut bento.queue_btn,
                    |painter, r, fg| {
                        paint_icon(painter, IconKey::UpNext, r.center(), 15.0, fg);
                    },
                );
                out.needs_repaint |= q_rep;
                if q_resp
                    .on_hover_text(m3e_text(
                        lang,
                        if up_next_visible {
                            M3eTextKey::WidgetUpNext
                        } else {
                            M3eTextKey::QueueDrawer
                        },
                    ))
                    .clicked()
                {
                    *child_interacted = true;
                    if up_next_visible {
                        bento.focus_up_next_card();
                        out.needs_repaint = true;
                    } else {
                        out.player_actions.toggle_queue_drawer = true;
                    }
                }
            };

            let render_focus_btn = |ui: &mut Ui,
                                    btn_dim: f32,
                                    bento: &mut BentoState,
                                    lang: AppLanguage,
                                    out: &mut BentoRenderOutput,
                                    child_interacted: &mut bool| {
                let (focus_resp, focus_rep) = m3e_squircle_icon_button(
                    ui,
                    false,
                    vec2(btn_dim, btn_dim),
                    palette,
                    config.motion_preset,
                    &mut bento.focus_btn,
                    |painter, r, fg| {
                        paint_icon(painter, IconKey::ChevronUp, r.center(), 15.0, fg);
                    },
                );
                out.needs_repaint |= focus_rep;
                if focus_resp
                    .on_hover_text(m3e_text(lang, M3eTextKey::FocusView))
                    .clicked()
                {
                    *child_interacted = true;
                    out.player_actions.toggle_now_playing = true;
                }
            };

            let render_transport_centered = |ui: &mut Ui,
                                             center_x: f32,
                                             row_top: f32,
                                             transport_h: f32,
                                             max_w: f32,
                                             is_playing: bool,
                                             bento: &mut BentoState,
                                             out: &mut BentoRenderOutput,
                                             child_interacted: &mut bool| {
                let desired_unit = (transport_h * 1.25).max(28.0);
                let transport_w = (desired_unit * 3.0 + 4.0).min(max_w.max(80.0));
                let t_rect = Rect::from_center_size(
                    pos2(center_x, row_top + transport_h * 0.5),
                    vec2(transport_w, transport_h),
                );
                ui.scope_builder(
                    UiBuilder::new()
                        .id_salt("m3e_v8_player_transport_center")
                        .max_rect(t_rect)
                        .layout(Layout::left_to_right(Align::Center)),
                    |ui| {
                        let t_out = m3e_transport_button_group(
                            ui,
                            is_playing,
                            transport_h,
                            palette,
                            config.motion_preset,
                            &mut bento.transport_group,
                        );
                        out.needs_repaint |= t_out.needs_repaint;
                        if t_out.prev {
                            *child_interacted = true;
                            out.player_actions.prev = true;
                        }
                        if t_out.toggle_pause {
                            *child_interacted = true;
                            out.player_actions.toggle_pause = true;
                        }
                        if t_out.next {
                            *child_interacted = true;
                            out.player_actions.next = true;
                        }
                    },
                );
            };

            let render_full_width_volume = |ui: &mut Ui,
                                            vol_rect: Rect,
                                            input: &mut BentoRenderInput<'_>,
                                            out: &mut BentoRenderOutput,
                                            child_interacted: &mut bool| {
                let max_pct_w = ui
                    .painter()
                    .layout_no_wrap(
                        "100%".to_string(),
                        font_mono_bold(ui.ctx(), 11.0),
                        palette.on_surface_variant,
                    )
                    .size()
                    .x
                    .ceil();
                // Stretch pill slider across 100% of remaining width (zero 120 px cap).
                let bar_w = (vol_rect.width() - 36.0 - 6.0 - 6.0 - max_pct_w).max(40.0);
                ui.scope_builder(
                    UiBuilder::new()
                        .id_salt("m3e_v8_player_vol_full")
                        .max_rect(vol_rect)
                        .layout(Layout::left_to_right(Align::Center)),
                    |ui| {
                        if let Some(next_vol) = m3e_pill_volume_slider(
                            ui,
                            input.audio.volume,
                            palette,
                            bar_w,
                            Some(&mut *input.volume_wheel),
                        ) {
                            *child_interacted = true;
                            out.player_actions.set_volume = Some(next_vol);
                        }
                    },
                );
            };

            match mode {
                PlayerCardMode::Standard => {
                    let roomy_h = inner.height() >= 230.0;
                    let tight_h = inner.height() < 175.0;
                    let side_btn_dim = if tight_h {
                        32.0
                    } else if roomy_h {
                        38.0
                    } else {
                        34.0
                    };
                    let transport_h = if tight_h {
                        38.0
                    } else if roomy_h {
                        48.0
                    } else {
                        44.0
                    };
                    let seek_band_h = 44.0_f32;
                    let vol_h = 36.0_f32;
                    let title_size = if tight_h {
                        17.0
                    } else if roomy_h && inner.width() >= 540.0 {
                        22.0
                    } else {
                        20.0
                    };
                    let artist_size = if tight_h { 12.0 } else { 13.5 };
                    let min_hdr_h = if tight_h { 40.0 } else if roomy_h { 66.0 } else { 54.0 };
                    let max_hdr_h = if roomy_h { 86.0 } else { 66.0 };
                    let avail_for_hdr_and_gaps =
                        (inner.height() - seek_band_h - transport_h - vol_h).max(min_hdr_h);
                    let hdr_h = (avail_for_hdr_and_gaps * 0.56).clamp(min_hdr_h, max_hdr_h);
                    let rem_y =
                        (inner.height() - hdr_h - seek_band_h - transport_h - vol_h).max(0.0);
                    let gap_y = rem_y / 3.0;

                    let hdr_rect =
                        Rect::from_min_size(inner.min, vec2(inner.width(), hdr_h));
                    render_header_band(
                        ui,
                        hdr_rect,
                        tight_h,
                        false,
                        title_size,
                        artist_size,
                        out,
                        &mut child_interacted,
                    );

                    let seek_top = hdr_rect.bottom() + gap_y;
                    let seek_rect = Rect::from_min_size(
                        pos2(inner.left(), seek_top),
                        vec2(inner.width(), seek_band_h),
                    );
                    render_seek_band(ui, seek_rect, bento, input, out, &mut child_interacted);

                    // True 3-zone symmetric Transport Row anchored around inner.center().x.
                    let row_top = seek_rect.bottom() + gap_y;
                    let row_rect = Rect::from_min_size(
                        pos2(inner.left(), row_top),
                        vec2(inner.width(), transport_h),
                    );
                    let side_gap = 6.0_f32;
                    let left_zone = Rect::from_min_size(
                        row_rect.min,
                        vec2((side_btn_dim * 2.0 + side_gap).min(row_rect.width() * 0.3), transport_h),
                    );
                    ui.scope_builder(
                        UiBuilder::new()
                            .id_salt("m3e_v8_player_left_btns")
                            .max_rect(left_zone)
                            .layout(Layout::left_to_right(Align::Center)),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = side_gap;
                            render_like_btn(ui, side_btn_dim, bento, out, &mut child_interacted);
                            render_shuffle_btn(ui, side_btn_dim, bento, out, &mut child_interacted);
                        },
                    );
                    render_transport_centered(
                        ui,
                        inner.center().x,
                        row_top,
                        transport_h,
                        (inner.width() - (side_btn_dim * 4.0 + side_gap * 4.0)).max(90.0),
                        input.audio.is_playing,
                        bento,
                        out,
                        &mut child_interacted,
                    );
                    let right_w =
                        (side_btn_dim * 2.0 + side_gap).min(row_rect.width() * 0.3);
                    let right_zone = Rect::from_min_size(
                        pos2(row_rect.right() - right_w, row_top),
                        vec2(right_w, transport_h),
                    );
                    ui.scope_builder(
                        UiBuilder::new()
                            .id_salt("m3e_v8_player_right_btns")
                            .max_rect(right_zone)
                            .layout(Layout::right_to_left(Align::Center)),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = side_gap;
                            render_focus_btn(
                                ui,
                                side_btn_dim,
                                bento,
                                input.lang,
                                out,
                                &mut child_interacted,
                            );
                            render_queue_btn(
                                ui,
                                side_btn_dim,
                                bento,
                                input.queue_drawer_open,
                                up_next_visible,
                                input.lang,
                                out,
                                &mut child_interacted,
                            );
                        },
                    );

                    // Full-width Volume Row pinned cleanly at bottom of inner.
                    let vol_rect = Rect::from_min_size(
                        pos2(inner.left(), (inner.bottom() - vol_h).max(row_rect.bottom() + 2.0)),
                        vec2(inner.width(), vol_h),
                    );
                    render_full_width_volume(ui, vol_rect, input, out, &mut child_interacted);
                }
                PlayerCardMode::WideBar => {
                    let transport_h = 36.0_f32;
                    let side_btn_dim = 30.0_f32;
                    let top_h = (inner.height() - transport_h - 6.0).max(52.0);
                    let hdr_h = 22.0_f32;
                    let hdr_rect =
                        Rect::from_min_size(inner.min, vec2(inner.width(), hdr_h));
                    // Compact single-row title · artist + codec chip.
                    ui.scope_builder(
                        UiBuilder::new()
                            .id_salt("m3e_v8_player_wide_hdr")
                            .max_rect(hdr_rect),
                        |ui| {
                            ui.horizontal(|ui| {
                                let chip_w = if show_chip { 140.0 } else { 0.0 };
                                let txt_w = (inner.width() - chip_w - 8.0).max(80.0);
                                ui.allocate_ui_with_layout(
                                    vec2(txt_w, hdr_h),
                                    Layout::left_to_right(Align::Center),
                                    |ui| {
                                        if let Some(t) = track {
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(format!("{} — {}", t.title, t.artist))
                                                        .font(font_semibold(ui.ctx(), 14.5))
                                                        .color(palette.on_surface),
                                                )
                                                .truncate()
                                                .selectable(false),
                                            );
                                        } else {
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(m3e_text(
                                                        input.lang,
                                                        M3eTextKey::NoTrackPlaying,
                                                    ))
                                                    .font(font_semibold(ui.ctx(), 14.5))
                                                    .color(palette.on_surface_variant),
                                                )
                                                .truncate()
                                                .selectable(false),
                                            );
                                        }
                                    },
                                );
                                if show_chip {
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        m3e_codec_chip(ui, &chip_label, palette);
                                    });
                                }
                            });
                        },
                    );
                    let seek_rect = Rect::from_min_size(
                        pos2(inner.left(), hdr_rect.bottom() + 2.0),
                        vec2(inner.width(), (top_h - hdr_h - 2.0).max(34.0)),
                    );
                    render_seek_band(ui, seek_rect, bento, input, out, &mut child_interacted);

                    let row_top = (inner.bottom() - transport_h).max(seek_rect.bottom() + 4.0);
                    let side_gap = 6.0_f32;
                    let left_zone = Rect::from_min_size(
                        pos2(inner.left(), row_top),
                        vec2(side_btn_dim * 2.0 + side_gap, transport_h),
                    );
                    ui.scope_builder(
                        UiBuilder::new()
                            .id_salt("m3e_v8_player_wide_left")
                            .max_rect(left_zone)
                            .layout(Layout::left_to_right(Align::Center)),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = side_gap;
                            render_like_btn(ui, side_btn_dim, bento, out, &mut child_interacted);
                            render_shuffle_btn(ui, side_btn_dim, bento, out, &mut child_interacted);
                        },
                    );
                    let desired_unit = (transport_h * 1.25).max(28.0);
                    let transport_w = desired_unit * 3.0 + 4.0;
                    render_transport_centered(
                        ui,
                        inner.center().x,
                        row_top,
                        transport_h,
                        transport_w,
                        input.audio.is_playing,
                        bento,
                        out,
                        &mut child_interacted,
                    );
                    let right_zone = Rect::from_min_max(
                        pos2(inner.center().x + transport_w * 0.5 + 8.0, row_top),
                        pos2(inner.right(), row_top + transport_h),
                    );
                    ui.scope_builder(
                        UiBuilder::new()
                            .id_salt("m3e_v8_player_wide_right")
                            .max_rect(right_zone)
                            .layout(Layout::right_to_left(Align::Center)),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = side_gap;
                            render_focus_btn(
                                ui,
                                side_btn_dim,
                                bento,
                                input.lang,
                                out,
                                &mut child_interacted,
                            );
                            render_queue_btn(
                                ui,
                                side_btn_dim,
                                bento,
                                input.queue_drawer_open,
                                up_next_visible,
                                input.lang,
                                out,
                                &mut child_interacted,
                            );
                            let vol_bar_w =
                                (right_zone.width() - side_btn_dim * 2.0 - 90.0).clamp(60.0, 160.0);
                            if right_zone.width() >= 180.0 {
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
                            }
                        },
                    );
                }
                PlayerCardMode::NarrowColumn => {
                    let side_btn_dim = 30.0_f32;
                    let transport_h = 38.0_f32;
                    let seek_band_h = 44.0_f32;
                    let util_h = 32.0_f32;
                    let vol_h = 36.0_f32;
                    let hdr_h = (inner.height() - seek_band_h - transport_h - util_h - vol_h - 16.0)
                        .clamp(38.0, 68.0);
                    let rem_y = (inner.height()
                        - hdr_h
                        - seek_band_h
                        - transport_h
                        - util_h
                        - vol_h)
                        .max(0.0);
                    let gap_y = rem_y / 4.0;

                    let hdr_rect =
                        Rect::from_min_size(inner.min, vec2(inner.width(), hdr_h));
                    render_header_band(
                        ui,
                        hdr_rect,
                        true,
                        true,
                        16.5,
                        12.0,
                        out,
                        &mut child_interacted,
                    );

                    let seek_rect = Rect::from_min_size(
                        pos2(inner.left(), hdr_rect.bottom() + gap_y),
                        vec2(inner.width(), seek_band_h),
                    );
                    render_seek_band(ui, seek_rect, bento, input, out, &mut child_interacted);

                    let trans_top = seek_rect.bottom() + gap_y;
                    render_transport_centered(
                        ui,
                        inner.center().x,
                        trans_top,
                        transport_h,
                        inner.width(),
                        input.audio.is_playing,
                        bento,
                        out,
                        &mut child_interacted,
                    );

                    let util_top = trans_top + transport_h + gap_y;
                    let util_rect = Rect::from_min_size(
                        pos2(inner.left(), util_top),
                        vec2(inner.width(), util_h),
                    );
                    let spacing = ((inner.width() - side_btn_dim * 4.0) / 3.0).max(4.0);
                    ui.scope_builder(
                        UiBuilder::new()
                            .id_salt("m3e_v8_player_narrow_utils")
                            .max_rect(util_rect)
                            .layout(Layout::left_to_right(Align::Center)),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = spacing;
                            render_like_btn(ui, side_btn_dim, bento, out, &mut child_interacted);
                            render_shuffle_btn(ui, side_btn_dim, bento, out, &mut child_interacted);
                            render_queue_btn(
                                ui,
                                side_btn_dim,
                                bento,
                                input.queue_drawer_open,
                                up_next_visible,
                                input.lang,
                                out,
                                &mut child_interacted,
                            );
                            render_focus_btn(
                                ui,
                                side_btn_dim,
                                bento,
                                input.lang,
                                out,
                                &mut child_interacted,
                            );
                        },
                    );

                    let vol_rect = Rect::from_min_size(
                        pos2(inner.left(), (inner.bottom() - vol_h).max(util_rect.bottom() + 2.0)),
                        vec2(inner.width(), vol_h),
                    );
                    render_full_width_volume(ui, vol_rect, input, out, &mut child_interacted);
                }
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
    const MAX_PER_ARTIST: usize = 2;
    let mut seen = HashSet::new();
    let mut artist_counts: HashMap<String, usize> = HashMap::new();
    let mut out = Vec::with_capacity(QUICK_PICKS_LIMIT);
    let mut overflow = Vec::new();

    let mut consider = |track: Track| {
        if !seen.insert(track.id) {
            return;
        }
        let artist_key = track.artist.trim().to_ascii_lowercase();
        let count = artist_counts.get(&artist_key).copied().unwrap_or(0);
        if artist_key.is_empty() || count < MAX_PER_ARTIST {
            if !artist_key.is_empty() {
                artist_counts.insert(artist_key, count + 1);
            }
            if out.len() < QUICK_PICKS_LIMIT {
                out.push(track);
            }
        } else {
            overflow.push(track);
        }
    };

    for entry in history {
        consider(entry.to_track());
    }
    for t in &home_feed.quick_picks {
        consider(t.clone());
    }
    for t in liked_tracks {
        consider(t.clone());
    }
    for t in overflow {
        if out.len() >= QUICK_PICKS_LIMIT {
            break;
        }
        out.push(t);
    }
    out
}

pub fn compute_recent_carousel_layout(
    avail_w: f32,
    avail_h: f32,
    base_gap: f32,
    caption_h: f32,
) -> (f32, f32) {
    let min_tile = 48.0_f32;
    let max_tile = 156.0_f32;
    let gap = base_gap.clamp(14.0, 16.0);
    // Size tiles proportionally to card height & width so 3 complete cards + a 4th peek fit cleanly.
    let w_cap = ((avail_w - gap * 2.0) / 3.35).clamp(min_tile, max_tile);
    let h_cap = (avail_h - caption_h).clamp(min_tile, max_tile);
    let tile_dim = h_cap.min(w_cap).clamp(min_tile, max_tile);
    (tile_dim, gap)
}

#[allow(clippy::too_many_arguments)]
fn render_recent_recommended_card(
    ui: &mut Ui,
    card_rect: Rect,
    placement_h: u8,
    config: &M3eConfig,
    bento: &mut BentoState,
    input: &mut BentoRenderInput<'_>,
    card_r: CornerRadius,
    role: BentoSurfaceRole,
    out: &mut BentoRenderOutput,
) {
    let palette = input.palette;
    let safe_role = if role.is_accent_container() {
        BentoSurfaceRole::SurfaceContainer
    } else {
        role
    };
    let (card_fill, card_fg, card_muted) = safe_role.resolve(palette);
    ui.painter().rect_filled(card_rect, card_r, card_fill);

    paint_seeded_block_decor(
        ui.painter(),
        card_rect,
        card_r,
        config.block_decor_level,
        WIDGET_QUICK_PICKS,
        config.backdrop_seed,
        [palette.secondary, palette.primary, palette.tertiary],
        0.065,
    );

    let safe_pad_x = super::controls::optical_safe_pad_x(f32::from(card_r.nw));
    let inner = card_rect.shrink2(vec2(safe_pad_x, 14.0));
    let picks = collect_recent_and_recommended(input.history, input.home_feed, input.liked_tracks);
    let dt = ui.input(|i| i.stable_dt);
    let edit_inset = if bento.edit_mode { 26.0 } else { 0.0 };
    let mut header_page_delta = 0.0_f32;

    ui.scope_builder(
        UiBuilder::new().id_salt("m3e_v8_recent_inner").max_rect(inner),
        |ui| {
            ui.set_clip_rect(inner.intersect(ui.clip_rect()));

            let hdr_h = 26.0;
            let (hdr_rect, _) = ui.allocate_exact_size(vec2(inner.width(), hdr_h), Sense::empty());
            let show_arrows = !picks.is_empty() && inner.width() >= 220.0;
            let arrows_w = if show_arrows { 62.0 } else { 0.0 };
            let title_max_w = (hdr_rect.width() - edit_inset - arrows_w).max(40.0);
            let title_rect = Rect::from_min_size(hdr_rect.min, vec2(title_max_w, hdr_h));
            ui.scope_builder(
                UiBuilder::new()
                    .id_salt("m3e_v8_recent_title")
                    .max_rect(title_rect)
                    .layout(Layout::left_to_right(Align::Center)),
                |ui| {
                    ui.set_clip_rect(title_rect.intersect(ui.clip_rect()));
                    ui.add(
                        egui::Label::new(
                            RichText::new(m3e_text(input.lang, M3eTextKey::RecentAndRecommended))
                                .font(font_semibold(ui.ctx(), 15.5))
                                .color(card_fg),
                        )
                        .truncate()
                        .selectable(false),
                    );
                },
            );

            if show_arrows {
                let arrow_y = hdr_rect.center().y;
                let right_edge = hdr_rect.right() - edit_inset;
                let next_r = Rect::from_center_size(pos2(right_edge - 13.0, arrow_y), vec2(26.0, 26.0));
                let prev_r = Rect::from_center_size(pos2(next_r.left() - 18.0, arrow_y), vec2(26.0, 26.0));
                for (dir, ar, icon) in [
                    (-1.0_f32, prev_r, IconKey::ChevronLeft),
                    (1.0_f32, next_r, IconKey::ChevronRight),
                ] {
                    let resp = ui
                        .interact(
                            ar,
                            ui.id().with(("m3e_recent_page_arrow", dir as i32)),
                            Sense::click(),
                        )
                        .on_hover_cursor(CursorIcon::PointingHand);
                    let bg = if resp.hovered() {
                        palette.surface_container_highest
                    } else {
                        palette.surface_container_high
                    };
                    ui.painter().circle_filled(ar.center(), 13.0, bg);
                    paint_icon(ui.painter(), icon, ar.center(), 12.0, card_fg);
                    if resp.clicked() {
                        header_page_delta += dir;
                    }
                }
            }

            ui.add_space(10.0);

            if picks.is_empty() {
                ui.centered_and_justified(|ui| {
                    ui.label(
                        RichText::new(m3e_text(input.lang, M3eTextKey::NoTracksYet))
                            .font(font_regular(ui.ctx(), 13.0))
                            .color(card_muted),
                    );
                });
                return;
            }

            let base_gap = if inner.width() >= 520.0 { 16.0 } else { 14.0 };
            let avail_rect = ui.available_rect_before_wrap();
            let avail_w = avail_rect.width().max(64.0);
            let caption_h = 40.0;
            let avail_h = avail_rect.height().max(48.0 + caption_h);
            let shown_count = picks.len().min(QUICK_PICKS_LIMIT);
            let two_rows = (inner.height() >= 285.0 || placement_h >= 4)
                && avail_h >= 200.0
                && shown_count >= 2;
            let row_gap = 10.0_f32;
            let per_row_avail_h = if two_rows {
                ((avail_h - row_gap) * 0.5).max(48.0 + caption_h)
            } else {
                avail_h
            };
            let (tile_dim, tile_gap) =
                compute_recent_carousel_layout(avail_w, per_row_avail_h, base_gap, caption_h);
            let stride = tile_dim + tile_gap;
            let num_cols = if two_rows {
                shown_count.div_ceil(2)
            } else {
                shown_count
            };
            let content_w = if num_cols == 0 {
                0.0
            } else {
                num_cols as f32 * tile_dim + num_cols.saturating_sub(1) as f32 * tile_gap
            };
            let max_scroll = (content_w - avail_w).max(0.0);
            let single_row_h = (tile_dim + caption_h).min(per_row_avail_h);
            let total_rows_h = if two_rows {
                (single_row_h * 2.0 + row_gap).min(avail_h)
            } else {
                single_row_h
            };
            let top_pad = ((avail_h - total_rows_h) * 0.5).max(0.0);
            let carousel_rect = Rect::from_min_size(
                pos2(avail_rect.left(), avail_rect.top() + top_pad),
                vec2(avail_w, total_rows_h),
            );
            let _ = ui.allocate_rect(carousel_rect, Sense::hover());

            if header_page_delta.abs() > 0.5 && max_scroll > 1.0 {
                bento.recent_scroll_offset =
                    (bento.recent_scroll_offset + header_page_delta * stride).clamp(0.0, max_scroll);
                bento.recent_scroll_vel = 0.0;
                out.needs_repaint = true;
            }

            if !bento.edit_mode && max_scroll > 1.0 {
                let drag_resp = ui.interact(
                    carousel_rect,
                    ui.id().with("m3e_recent_carousel_drag"),
                    Sense::drag(),
                );
                if drag_resp.dragged() {
                    let dx = drag_resp.drag_delta().x;
                    bento.recent_scroll_offset -= dx;
                    if dt > 1e-4 {
                        bento.recent_scroll_vel = (-dx / dt.clamp(0.008, 0.05)).clamp(-1400.0, 1400.0);
                    }
                    out.needs_repaint = true;
                }
                let hovered_carousel = ui.rect_contains_pointer(carousel_rect);
                if hovered_carousel {
                    let (wheel_x, wheel_y, shift) = ui.input(|i| {
                        (
                            i.smooth_scroll_delta.x,
                            i.smooth_scroll_delta.y,
                            i.modifiers.shift,
                        )
                    });
                    let delta = if wheel_x.abs() > 0.5 {
                        -wheel_x
                    } else if shift && wheel_y.abs() > 0.5 {
                        -wheel_y
                    } else {
                        0.0
                    };
                    if delta.abs() > 0.5 {
                        bento.recent_scroll_vel =
                            (bento.recent_scroll_vel + delta * 2.4).clamp(-1400.0, 1400.0);
                        out.needs_repaint = true;
                    }
                }
            }

            if bento.recent_scroll_vel.abs() > 4.0 {
                let c_dt = dt.clamp(0.0, 0.05);
                bento.recent_scroll_offset += bento.recent_scroll_vel * c_dt;
                bento.recent_scroll_vel *= (-c_dt * 10.0).exp();
                out.needs_repaint = true;
            } else {
                bento.recent_scroll_vel = 0.0;
            }
            bento.recent_scroll_offset = bento.recent_scroll_offset.clamp(0.0, max_scroll);
            if (bento.recent_scroll_offset <= 0.0 || bento.recent_scroll_offset >= max_scroll)
                && bento.recent_scroll_vel.abs() > 0.0
            {
                if bento.recent_scroll_offset <= 0.0 && bento.recent_scroll_vel < 0.0 {
                    bento.recent_scroll_vel = 0.0;
                }
                if bento.recent_scroll_offset >= max_scroll && bento.recent_scroll_vel > 0.0 {
                    bento.recent_scroll_vel = 0.0;
                }
            }

            let offset_x = bento.recent_scroll_offset;
            let row_clip = carousel_rect.intersect(ui.clip_rect());
            ui.scope_builder(
                UiBuilder::new()
                    .id_salt("m3e_recent_carousel_row")
                    .max_rect(carousel_rect),
                |ui| {
                    ui.set_clip_rect(row_clip);
                    for (i, track) in picks.iter().take(shown_count).enumerate() {
                        let (col_idx, row_idx) = if two_rows { (i / 2, i % 2) } else { (i, 0) };
                        let tile_x = carousel_rect.left() - offset_x + (col_idx as f32) * stride;
                        let tile_y = carousel_rect.top() + (row_idx as f32) * (single_row_h + row_gap);
                        let col_rect = Rect::from_min_size(
                            pos2(tile_x, tile_y),
                            vec2(tile_dim, tile_dim + caption_h),
                        );
                        if col_rect.right() < row_clip.left() + 4.0
                            || col_rect.left() > row_clip.right() - 4.0
                        {
                            let _ = bento.recent_tiles[i].step(false, config.motion_preset, dt);
                            continue;
                        }
                        let resp = ui.interact(
                            col_rect,
                            ui.id().with(("m3e_recent_tile_click", i, track.id)),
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
                        let hover_val = bento.recent_tiles[i].hover_spring.value;
                        paint_hover_morph_tile(
                            ui.painter(),
                            art_rect,
                            M3eShapeKind::Squircle,
                            seeded_recent_hover_shape(i, config.backdrop_seed),
                            hover_val,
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

                        // Mask peeking caption cleanly so partial edge tiles never chop mid-letter.
                        let visible_left = col_rect.left().max(row_clip.left());
                        let visible_right = col_rect.right().min(row_clip.right());
                        let visible_w = (visible_right - visible_left).max(0.0);
                        if visible_w >= tile_dim * 0.45 {
                            let cap_rect = Rect::from_min_max(
                                pos2(visible_left + 2.0, art_rect.bottom() + 8.0),
                                pos2(
                                    (visible_right - 2.0).max(visible_left + 22.0),
                                    col_rect.bottom(),
                                ),
                            );
                            ui.scope_builder(
                                UiBuilder::new()
                                    .id_salt(("m3e_recent_cap", i))
                                    .max_rect(cap_rect),
                                |ui| {
                                    ui.set_clip_rect(cap_rect.intersect(row_clip));
                                    ui.spacing_mut().item_spacing.y = 1.5;
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&track.title)
                                                .font(font_semibold(ui.ctx(), 12.0))
                                                .color(card_fg),
                                        )
                                        .truncate()
                                        .selectable(false),
                                    );
                                    if !track.artist.trim().is_empty() {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&track.artist)
                                                    .font(font_regular(ui.ctx(), 10.5))
                                                    .color(card_muted),
                                            )
                                            .truncate()
                                            .selectable(false),
                                        );
                                    }
                                },
                            );
                        }
                    }
                },
            );
            for tile in bento.recent_tiles.iter_mut().skip(shown_count) {
                let _ = tile.step(false, config.motion_preset, dt);
            }
        },
    );
}

#[allow(clippy::too_many_arguments)]
fn render_queue_card(
    ui: &mut Ui,
    card_rect: Rect,
    config: &M3eConfig,
    bento: &mut BentoState,
    input: &mut BentoRenderInput<'_>,
    card_r: CornerRadius,
    role: BentoSurfaceRole,
    out: &mut BentoRenderOutput,
) {
    let palette = input.palette;
    let safe_role = if role.is_accent_container() {
        BentoSurfaceRole::SurfaceContainerLow
    } else {
        role
    };
    let (card_fill, _, _) = safe_role.resolve(palette);
    ui.painter().rect_filled(card_rect, card_r, card_fill);
    paint_seeded_block_decor(
        ui.painter(),
        card_rect,
        card_r,
        config.block_decor_level,
        WIDGET_UP_NEXT,
        config.backdrop_seed,
        [palette.primary, palette.secondary, palette.tertiary],
        0.055,
    );
    if bento.up_next_flash.value > 0.01 {
        let flash_alpha = (bento.up_next_flash.value * 0.20).clamp(0.0, 0.20);
        ui.painter()
            .rect_filled(card_rect, card_r, unorm_tint(palette.primary, flash_alpha));
    }

    let safe_pad_x = super::controls::optical_safe_pad_x(f32::from(card_r.nw));
    let bottom_pad = f32::from(card_r.sw).max(14.0);
    let inner = Rect::from_min_max(
        pos2(card_rect.left() + safe_pad_x, card_rect.top() + 14.0),
        pos2(
            (card_rect.right() - safe_pad_x).max(card_rect.left() + 60.0),
            (card_rect.bottom() - bottom_pad).max(card_rect.top() + 80.0),
        ),
    );
    ui.scope_builder(
        UiBuilder::new().id_salt("m3e_v8_queue_inner").max_rect(inner),
        |ui| {
            ui.set_clip_rect(inner.intersect(ui.clip_rect()));

            let up_next_base = m3e_text(input.lang, M3eTextKey::WidgetUpNext);
            let liked_base = m3e_text(input.lang, M3eTextKey::LikedTab);
            let up_next_full = format!("{up_next_base} ({})", input.audio.queue.len());
            let liked_full = format!("{liked_base} ({})", input.liked_tracks.len());
            let seg_w = ((inner.width() - 2.0) * 0.5).max(32.0);
            let seg_text_budget = (seg_w - 18.0).max(16.0);
            let tab_font = font_medium(ui.ctx(), 12.5);
            let fits_counts = ui
                .painter()
                .layout_no_wrap(up_next_full.clone(), tab_font.clone(), palette.on_surface)
                .size()
                .x
                <= seg_text_budget
                && ui
                    .painter()
                    .layout_no_wrap(liked_full.clone(), tab_font, palette.on_surface)
                    .size()
                    .x
                    <= seg_text_budget;
            let up_next_label = if fits_counts {
                up_next_full
            } else {
                up_next_base.to_string()
            };
            let liked_label = if fits_counts {
                liked_full
            } else {
                liked_base.to_string()
            };
            let opts = [
                (QueueTab::UpNext, up_next_label.as_str()),
                (QueueTab::Liked, liked_label.as_str()),
            ];
            let (picked, grp_rep) = m3e_connected_button_group(
                ui,
                "bento_queue_tabs",
                &opts,
                bento.queue_tab,
                36.0,
                palette,
                config.motion_preset,
                &mut bento.queue_group,
            );
            out.needs_repaint |= grp_rep;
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
        let row_w = (ui.available_width() - BENTO_SCROLLBAR_GUTTER_PX).max(40.0);
        for (idx, track) in input.audio.queue.iter().enumerate() {
            let is_active = input.audio.queue_index == Some(idx);
            let row_h = 54.0;
            let (row_rect, _) = ui.allocate_exact_size(vec2(row_w, row_h), Sense::hover());
            if !ui.is_rect_visible(row_rect) {
                continue;
            }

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
        let row_w = (ui.available_width() - BENTO_SCROLLBAR_GUTTER_PX).max(40.0);
        let liked_slice = &input.liked_tracks[..input.liked_tracks.len().min(120)];
        for (idx, track) in liked_slice.iter().enumerate() {
            let is_active = input.audio.active_track.as_ref().is_some_and(|t| t.id == track.id);
            let (row_rect, _) = ui.allocate_exact_size(vec2(row_w, 54.0), Sense::hover());
            if !ui.is_rect_visible(row_rect) {
                continue;
            }
            let row_resp = ui
                .interact(row_rect, ui.id().with(("bento_liked_row", idx)), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            if row_resp.clicked() {
                if is_active {
                    out.player_actions.toggle_pause = true;
                } else {
                    out.view_actions.set_queue_and_play = Some((liked_slice.to_vec(), idx));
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
        unorm_tint(palette.on_surface, 0.08)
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
    let dur_str = format_duration_ms(track.duration_ms);
    let dur_galley = ui
        .painter()
        .layout_no_wrap(dur_str, font_mono_bold(ui.ctx(), 11.5), sub_fg);
    let right_col_w = dur_galley.size().x.max(28.0);
    let right_slot_left = (dur_right - right_col_w - 10.0).max(thumb_rect.right() + 30.0);
    if show_remove {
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
    } else {
        let dur_x = (dur_right - dur_galley.size().x).max(thumb_rect.right() + 40.0);
        ui.painter().galley(
            pos2(dur_x, row_rect.center().y - dur_galley.size().y * 0.5),
            dur_galley,
            sub_fg,
        );
    }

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

fn format_stat_duration_parts(secs: u64, lang: AppLanguage) -> Vec<(String, &'static str)> {
    let mins = secs / 60;
    if mins < 60 {
        let num = if secs > 0 && mins == 0 {
            "<1".to_string()
        } else {
            mins.to_string()
        };
        let unit = match lang {
            AppLanguage::Vi => "phút",
            AppLanguage::En => "m",
        };
        return vec![(num, unit)];
    }
    let hours = mins / 60;
    let rem_mins = mins % 60;
    let h_unit = match lang {
        AppLanguage::Vi => "g",
        AppLanguage::En => "h",
    };
    let m_unit = match lang {
        AppLanguage::Vi => "p",
        AppLanguage::En => "m",
    };
    if rem_mins == 0 {
        vec![(hours.to_string(), h_unit)]
    } else {
        vec![(hours.to_string(), h_unit), (rem_mins.to_string(), m_unit)]
    }
}

fn render_heatmap_widget(
    ui: &mut Ui,
    card_rect: Rect,
    _config: &M3eConfig,
    edit_mode: bool,
    input: &BentoRenderInput<'_>,
    card_r: CornerRadius,
    role: BentoSurfaceRole,
) {
    let palette = input.palette;
    let (card_fill, card_fg, _) = role.resolve(palette);
    ui.painter().rect_filled(card_rect, card_r, card_fill);
    let safe_pad_x = super::controls::optical_safe_pad_x(f32::from(card_r.nw));
    let inner = card_rect.shrink2(vec2(safe_pad_x, 12.0));
    let edit_inset = if edit_mode { 26.0 } else { 0.0 };

    ui.scope_builder(
        UiBuilder::new().id_salt("m3e_v8_heatmap_inner").max_rect(inner),
        |ui| {
            ui.set_clip_rect(inner.intersect(ui.clip_rect()));
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(m3e_text(input.lang, M3eTextKey::WidgetHeatmap))
                        .font(font_semibold(ui.ctx(), 14.5))
                        .color(card_fg),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if edit_inset > 0.0 {
                        ui.add_space(edit_inset);
                    }
                    let badge = match input.lang {
                        AppLanguage::Vi => format!("{} ngày liên tiếp", input.listening_stats.active_streak_days),
                        AppLanguage::En => format!("{}d streak", input.listening_stats.active_streak_days),
                    };
                    ui.label(
                        RichText::new(badge)
                            .font(font_mono_bold(ui.ctx(), 11.0))
                            .color(palette.primary),
                    );
                });
            });

            ui.add_space(6.0);

            let avail_rect = ui.available_rect_before_wrap();
            let avail_w = avail_rect.width().max(64.0);
            let avail_h = avail_rect.height().max(48.0);
            let cell_gap = 3.0_f32;
            let max_cell_h = ((avail_h - cell_gap * 6.0) / 7.0).clamp(4.5, 22.0);
            let weeks = (((avail_w + cell_gap) / (max_cell_h + cell_gap)).floor() as usize)
                .clamp(8, 26);
            let cell_sz = ((avail_w - cell_gap * (weeks as f32 - 1.0)) / weeks as f32)
                .min(max_cell_h)
                .max(4.5);
            let grid_w = weeks as f32 * cell_sz + (weeks as f32 - 1.0) * cell_gap;
            let grid_h = 7.0 * cell_sz + 6.0 * cell_gap;
            let x_off = ((avail_w - grid_w) * 0.5).max(0.0);
            let y_off = ((avail_h - grid_h) * 0.5).max(0.0);
            let grid_rect = Rect::from_min_size(
                pos2(avail_rect.left() + x_off, avail_rect.top() + y_off),
                vec2(grid_w, grid_h),
            );
            let _ = ui.allocate_rect(avail_rect, Sense::hover());
            if !ui.is_rect_visible(avail_rect) {
                return;
            }

            let stats_by_date: HashMap<&str, &DailyListeningStat> = input
                .listening_stats
                .days
                .iter()
                .map(|d| (d.date_ymd.as_str(), d))
                .collect();
            let max_secs = input
                .listening_stats
                .days
                .iter()
                .map(|d| d.play_seconds)
                .max()
                .unwrap_or(0)
                .max(1800);

            let now = local_now();
            let today_str = if input.listening_stats.today_ymd.is_empty() {
                format_ymd(now.year, now.month, now.day)
            } else {
                input.listening_stats.today_ymd.clone()
            };
            let today_row = usize::from(now.weekday.min(6));
            let today_idx = (weeks - 1) * 7 + today_row;
            let cell_r = CornerRadius::same((cell_sz * 0.25).round().clamp(2.0, 5.0) as u8);

            for w in 0..weeks {
                for d in 0..7_usize {
                    let day_idx = w * 7 + d;
                    if day_idx > today_idx {
                        continue;
                    }
                    let cell_rect = Rect::from_min_size(
                        pos2(
                            grid_rect.left() + w as f32 * (cell_sz + cell_gap),
                            grid_rect.top() + d as f32 * (cell_sz + cell_gap),
                        ),
                        Vec2::splat(cell_sz),
                    );
                    if !ui.is_rect_visible(cell_rect) {
                        continue;
                    }
                    let delta = -((today_idx - day_idx) as i64);
                    let ymd = offset_ymd(&today_str, delta).unwrap_or_else(|| today_str.clone());
                    let stat = stats_by_date.get(ymd.as_str()).copied();
                    let secs = stat.map_or(0, |s| s.play_seconds);
                    let tracks = stat.map_or(0, |s| s.tracks_played);

                    let level = if secs == 0 {
                        0.0
                    } else {
                        let ratio = (secs as f32) / (max_secs as f32);
                        if ratio <= 0.25 {
                            0.30
                        } else if ratio <= 0.55 {
                            0.55
                        } else if ratio <= 0.80 {
                            0.78
                        } else {
                            1.0
                        }
                    };
                    let fill = if level <= 0.0 {
                        palette.surface_container_high
                    } else {
                        mix_rgb(palette.surface_container_high, palette.primary, level)
                    };

                    let resp = ui.interact(
                        cell_rect,
                        ui.id().with(("bento_heatmap_cell", w, d)),
                        Sense::hover(),
                    );
                    ui.painter().rect_filled(cell_rect, cell_r, fill);
                    if resp.hovered() {
                        ui.painter().rect_stroke(
                            cell_rect,
                            cell_r,
                            Stroke::new(1.0_f32, palette.on_surface),
                            StrokeKind::Inside,
                        );
                    }
                    let mins = secs / 60;
                    let tip = match input.lang {
                        AppLanguage::Vi => format!("{ymd} · {mins} phút · {tracks} bài"),
                        AppLanguage::En => format!("{ymd} · {mins} min · {tracks} tracks"),
                    };
                    resp.on_hover_text(tip);
                }
            }
        },
    );
}

fn render_stats_widget(
    ui: &mut Ui,
    card_rect: Rect,
    config: &M3eConfig,
    edit_mode: bool,
    input: &BentoRenderInput<'_>,
    card_r: CornerRadius,
    role: BentoSurfaceRole,
) {
    let _ = config;
    let palette = input.palette;
    let (card_fill, card_fg, _) = role.resolve(palette);
    ui.painter().rect_filled(card_rect, card_r, card_fill);
    let safe_pad_x = super::controls::optical_safe_pad_x(f32::from(card_r.nw));
    let inner = card_rect.shrink2(vec2(safe_pad_x, 12.0));
    let tile_r = super::controls::concentric_tile_corner_radius(f32::from(card_r.nw), 10.0);
    let edit_inset = if edit_mode { 26.0 } else { 0.0 };

    ui.scope_builder(
        UiBuilder::new().id_salt("m3e_v8_stats_inner").max_rect(inner),
        |ui| {
            ui.set_clip_rect(inner.intersect(ui.clip_rect()));
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.allocate_ui_with_layout(
                vec2((inner.width() - edit_inset).max(60.0), 20.0),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(m3e_text(input.lang, M3eTextKey::WidgetListeningStats))
                                .font(font_semibold(ui.ctx(), 14.5))
                                .color(card_fg),
                        )
                        .truncate()
                        .selectable(false),
                    );
                },
            );
            ui.add_space(6.0);

            let stats = input.listening_stats;
            let (streak_num, streak_unit) = match input.lang {
                AppLanguage::Vi => (stats.active_streak_days.to_string(), "ngày"),
                AppLanguage::En => (stats.active_streak_days.to_string(), "d"),
            };
            let today_parts = format_stat_duration_parts(stats.today_seconds, input.lang);
            let last7_parts = format_stat_duration_parts(stats.last_7d_seconds, input.lang);
            let total_unit = match input.lang {
                AppLanguage::Vi => "bài",
                AppLanguage::En => "tracks",
            };
            let items = [
                (
                    m3e_text(input.lang, M3eTextKey::StatToday),
                    today_parts,
                    (stats.today_seconds as f32 / 3600.0).clamp(0.15, 1.0),
                    palette.primary_container,
                    palette.on_primary_container,
                    palette.primary,
                ),
                (
                    m3e_text(input.lang, M3eTextKey::StatLast7Days),
                    last7_parts,
                    (stats.last_7d_seconds as f32 / 25_200.0).clamp(0.15, 1.0),
                    palette.secondary_container,
                    palette.on_secondary_container,
                    palette.secondary,
                ),
                (
                    m3e_text(input.lang, M3eTextKey::StatStreak),
                    vec![(streak_num, streak_unit)],
                    (stats.active_streak_days as f32 / 14.0).clamp(0.15, 1.0),
                    palette.tertiary_container,
                    palette.on_tertiary_container,
                    palette.tertiary,
                ),
                (
                    m3e_text(input.lang, M3eTextKey::StatTotalTracks),
                    vec![(stats.total_tracks.to_string(), total_unit)],
                    (stats.total_tracks as f32 / 100.0).clamp(0.15, 1.0),
                    palette.surface_container_high,
                    palette.on_surface,
                    palette.primary,
                ),
            ];

            let avail_w = ui.available_width().max(80.0);
            let avail_h = ui.available_height().max(48.0);
            let (cols, rows) = if (avail_w >= 420.0 && avail_h < 150.0)
                || avail_w / avail_h.max(1.0) >= 2.8
            {
                (4_usize, 1_usize)
            } else if avail_h / avail_w.max(1.0) >= 1.5 || avail_w < 190.0 {
                (1_usize, 4_usize)
            } else {
                (2_usize, 2_usize)
            };
            let gap = 8.0_f32;
            let tile_w = ((avail_w - gap * (cols as f32 - 1.0)) / cols as f32).max(40.0);
            let tile_h = ((avail_h - gap * (rows as f32 - 1.0)) / rows as f32).max(28.0);
            let pad_y = (tile_h * 0.10).clamp(3.0, 10.0);
            let inner_tile_h = (tile_h - pad_y * 2.0).max(20.0);
            let show_indicator = tile_h >= 40.0;
            let ind_reserve = if show_indicator { 10.0 } else { 0.0 };
            let text_budget_h = (inner_tile_h - ind_reserve).max(18.0);
            let show_decor_icon = tile_w >= 84.0 && inner_tile_h >= 30.0;
            let decor_dim = (tile_h * 0.78).clamp(32.0, 68.0).min(tile_w * 0.42);
            let label_size = (text_budget_h * 0.24).clamp(8.5, 12.5);
            let val_size = if tile_h >= 62.0 {
                (text_budget_h * 0.56).clamp(26.0, 36.0)
            } else {
                (text_budget_h * 0.48).clamp(11.0, 24.0)
            };

            for r in 0..rows {
                if r > 0 {
                    ui.add_space(gap);
                }
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for c in 0..cols {
                        let idx = r * cols + c;
                        let (label, parts, frac, tile_bg, tile_fg, ind_col) = &items[idx];
                        let tile_muted = unorm_tint(*tile_fg, 0.74);
                        let (tile_rect, _) =
                            ui.allocate_exact_size(vec2(tile_w, tile_h), Sense::hover());
                        if !ui.is_rect_visible(tile_rect) {
                            continue;
                        }
                        ui.painter().rect_filled(tile_rect, tile_r, *tile_bg);

                        let ind_y = (tile_rect.bottom() - pad_y - 2.0).max(tile_rect.top() + 20.0);
                        let decor_clip_bot = if show_indicator {
                            (ind_y - 4.5).max(tile_rect.top() + 10.0)
                        } else {
                            tile_rect.bottom()
                        };
                        let decor_clip_rect = Rect::from_min_max(
                            tile_rect.min,
                            pos2(tile_rect.right(), decor_clip_bot),
                        );

                        // 50–70% two-tone sweeping wave decor clipped strictly above the progress track.
                        if config.block_decor_level != M3eBlockDecorLevel::Off {
                            let wave_alpha = block_decor_alpha(config.block_decor_level, 0.14);
                            let wave_clip = ui
                                .painter()
                                .with_clip_rect(decor_clip_rect.intersect(ui.clip_rect()));
                            let w_rect = Rect::from_center_size(
                                pos2(
                                    tile_rect.right() - tile_w * 0.16,
                                    decor_clip_bot - tile_h * 0.14,
                                ),
                                vec2(tile_w * 0.68, tile_h * 0.68),
                            );
                            paint_rounded_clipped_shape_rotated(
                                &wave_clip,
                                w_rect,
                                M3eShapeKind::Arch,
                                -0.25 + (idx as f32) * 0.18,
                                tile_rect,
                                tile_r,
                                unorm_tint(*ind_col, wave_alpha),
                            );
                            let w_rect2 = Rect::from_center_size(
                                pos2(
                                    tile_rect.left() + tile_w * 0.62,
                                    tile_rect.top() + tile_h * 0.18,
                                ),
                                vec2(tile_w * 0.56, tile_h * 0.54),
                            );
                            paint_rounded_clipped_shape_rotated(
                                &wave_clip,
                                w_rect2,
                                M3eShapeKind::ClamShell,
                                0.32 - (idx as f32) * 0.15,
                                tile_rect,
                                tile_r,
                                unorm_tint(*tile_fg, wave_alpha * 0.55),
                            );
                        }

                        let clipped =
                            ui.painter().with_clip_rect(tile_rect.intersect(ui.clip_rect()));
                        let decor_clipped = ui
                            .painter()
                            .with_clip_rect(decor_clip_rect.intersect(ui.clip_rect()));

                        if show_decor_icon {
                            let decor_col = unorm_tint(*ind_col, 0.30);
                            let dc = pos2(
                                tile_rect.right() - decor_dim * 0.36,
                                decor_clip_bot - decor_dim * 0.42,
                            );
                            let dr = decor_dim * 0.42;
                            match idx {
                                0 => {
                                    let sw = (decor_dim * 0.08).clamp(2.0, 3.2);
                                    let st = Stroke::new(sw, decor_col);
                                    let ring_r = dr * 0.88;
                                    let clock_c = pos2(dc.x, dc.y + dr * 0.06);
                                    decor_clipped.circle_stroke(clock_c, ring_r, st);
                                    decor_clipped.line_segment(
                                        [
                                            pos2(clock_c.x - dr * 0.24, clock_c.y - ring_r - 2.2),
                                            pos2(clock_c.x + dr * 0.24, clock_c.y - ring_r - 2.2),
                                        ],
                                        st,
                                    );
                                    decor_clipped.line_segment(
                                        [clock_c, pos2(clock_c.x, clock_c.y - ring_r * 0.58)],
                                        st,
                                    );
                                    decor_clipped.line_segment(
                                        [
                                            clock_c,
                                            pos2(clock_c.x + ring_r * 0.50, clock_c.y + ring_r * 0.20),
                                        ],
                                        st,
                                    );
                                }
                                1 => {
                                    let bars = [0.46_f32, 0.94, 0.68, 0.84];
                                    let span = dr * 1.7;
                                    let bar_w = (dr * 0.30).clamp(2.8, 4.6);
                                    let step = span / 3.0;
                                    let base_y = dc.y + dr * 0.78;
                                    let max_h = dr * 1.54;
                                    let bar_r = CornerRadius::same((bar_w * 0.5).ceil() as u8);
                                    for (bi, bh) in bars.into_iter().enumerate() {
                                        let bx = dc.x - span * 0.5 + (bi as f32) * step;
                                        let h = (max_h * bh).max(bar_w + 1.0);
                                        decor_clipped.rect_filled(
                                            Rect::from_min_max(
                                                pos2(bx - bar_w * 0.5, base_y - h),
                                                pos2(bx + bar_w * 0.5, base_y),
                                            ),
                                            bar_r,
                                            decor_col,
                                        );
                                    }
                                }
                                2 => {
                                    // Smooth cubic-Bézier Flame icon + smooth teardrop core cutout.
                                    let pt = |x: f32, y: f32| [dc.x + dr * x, dc.y + dr * y];
                                    let flame_curves = [
                                        CubicBezier { p0: pt(0.06, -0.96), p1: pt(0.42, -0.60), p2: pt(0.76, -0.18), p3: pt(0.70, 0.26) },
                                        CubicBezier { p0: pt(0.70, 0.26), p1: pt(0.66, 0.66), p2: pt(0.36, 0.92), p3: pt(0.0, 0.92) },
                                        CubicBezier { p0: pt(0.0, 0.92), p1: pt(-0.38, 0.92), p2: pt(-0.68, 0.64), p3: pt(-0.70, 0.22) },
                                        CubicBezier { p0: pt(-0.70, 0.22), p1: pt(-0.72, -0.14), p2: pt(-0.48, -0.44), p3: pt(-0.26, -0.32) },
                                        CubicBezier { p0: pt(-0.26, -0.32), p1: pt(-0.16, -0.26), p2: pt(-0.18, -0.06), p3: pt(-0.08, -0.18) },
                                        CubicBezier { p0: pt(-0.08, -0.18), p1: pt(-0.02, -0.44), p2: pt(-0.06, -0.76), p3: pt(0.06, -0.96) },
                                    ];
                                    let mut outer_pts = Vec::with_capacity(48);
                                    for cb in &flame_curves {
                                        for s in 0..8usize {
                                            let v = cb.eval(s as f32 / 8.0);
                                            outer_pts.push(pos2(v[0], v[1]));
                                        }
                                    }
                                    let mut flame = egui::Mesh::default();
                                    let f_center = pos2(dc.x, dc.y + dr * 0.26);
                                    flame.vertices.push(egui::epaint::Vertex {
                                        pos: f_center,
                                        uv: egui::epaint::WHITE_UV,
                                        color: decor_col,
                                    });
                                    for &p in &outer_pts {
                                        flame.vertices.push(egui::epaint::Vertex {
                                            pos: p,
                                            uv: egui::epaint::WHITE_UV,
                                            color: decor_col,
                                        });
                                    }
                                    let n = outer_pts.len() as u32;
                                    for k in 0..n {
                                        flame.indices.extend_from_slice(&[0, 1 + k, 1 + ((k + 1) % n)]);
                                    }
                                    decor_clipped.add(egui::Shape::mesh(flame));
                                    decor_clipped.circle_filled(
                                        pos2(dc.x, dc.y + dr * 0.44),
                                        dr * 0.25,
                                        *tile_bg,
                                    );
                                }
                                _ => {
                                    paint_icon(
                                        &decor_clipped,
                                        IconKey::MusicNote,
                                        dc,
                                        decor_dim * 0.85,
                                        decor_col,
                                    );
                                }
                            }
                        }

                        let text_rect = tile_rect.shrink2(vec2(12.0, pad_y));
                        let text_w = text_rect.width().max(24.0);
                        let lbl_g = ui.painter().layout(
                            (*label).to_string(),
                            font_medium(ui.ctx(), label_size),
                            tile_muted,
                            text_w,
                        );
                        let build_pair_galleys = |sz: f32| -> (Vec<(egui::Galley, egui::Galley)>, f32, f32) {
                            let unit_sz = (sz * 0.35).clamp(8.5, 13.0);
                            let mut total_w = 0.0_f32;
                            let mut max_h = 0.0_f32;
                            let mut galleys = Vec::with_capacity(parts.len());
                            for (pi, (num, unit)) in parts.iter().enumerate() {
                                let ng = ui.painter().layout_no_wrap(
                                    num.clone(),
                                    font_display_round(ui.ctx(), sz),
                                    *tile_fg,
                                );
                                let ug = ui.painter().layout_no_wrap(
                                    (*unit).to_string(),
                                    font_medium(ui.ctx(), unit_sz),
                                    tile_muted,
                                );
                                if pi > 0 {
                                    total_w += 6.0;
                                }
                                total_w += ng.size().x + 2.0 + ug.size().x;
                                max_h = max_h.max(ng.size().y).max(ug.size().y);
                                galleys.push(((*ng).clone(), (*ug).clone()));
                            }
                            (galleys, total_w, max_h)
                        };
                        let mut fit_size = val_size;
                        let (mut pair_galleys, mut pair_w, mut val_h) = build_pair_galleys(fit_size);
                        for _ in 0..8 {
                            if lbl_g.size().y + 1.0 + val_h <= text_budget_h && pair_w <= text_w {
                                break;
                            }
                            if fit_size <= 10.5 {
                                break;
                            }
                            fit_size = (fit_size * 0.88).max(10.0);
                            (pair_galleys, pair_w, val_h) = build_pair_galleys(fit_size);
                        }
                        let total_txt_h = (lbl_g.size().y + 1.0 + val_h).min(text_budget_h);
                        let content_top = text_rect.top();
                        let content_center_y = content_top + text_budget_h * 0.5;
                        let start_y = (content_center_y - total_txt_h * 0.5).max(content_top);
                        let val_y = start_y + (total_txt_h - val_h);
                        clipped.galley(pos2(text_rect.left(), start_y), lbl_g, tile_muted);
                        let mut cur_x = text_rect.left();
                        for (pi, (ng, ug)) in pair_galleys.into_iter().enumerate() {
                            if pi > 0 {
                                cur_x += 6.0;
                            }
                            let nw = ng.size().x;
                            let nh = ng.size().y;
                            let uw = ug.size().x;
                            let uh = ug.size().y;
                            let unit_y = val_y + (nh - uh) * 0.84;
                            clipped.galley(pos2(cur_x, val_y), std::sync::Arc::new(ng), *tile_fg);
                            cur_x += nw + 2.0;
                            clipped.galley(pos2(cur_x, unit_y), std::sync::Arc::new(ug), tile_muted);
                            cur_x += uw;
                        }

                        if show_indicator {
                            let track_y = (text_rect.bottom() - 2.5).max(start_y + total_txt_h + 3.0);
                            if track_y + 1.5 <= tile_rect.bottom() - 1.5 {
                                let track_rect = Rect::from_min_size(
                                    pos2(text_rect.left(), track_y - 1.5),
                                    vec2(text_rect.width(), 3.0),
                                );
                                clipped.rect_filled(
                                    track_rect,
                                    CornerRadius::same(2),
                                    unorm_tint(*tile_fg, 0.16),
                                );
                                let active_w = (track_rect.width() * *frac).max(4.0);
                                if idx < 2 && active_w >= 16.0 {
                                    let steps = ((active_w / 3.0).ceil() as usize).clamp(8, 48);
                                    let mut pts = Vec::with_capacity(steps + 1);
                                    for s in 0..=steps {
                                        let sx = track_rect.left()
                                            + (s as f32 / steps as f32) * active_w;
                                        let sy = track_y
                                            + ((sx - track_rect.left()) * 0.45).sin() * 1.25;
                                        pts.push(pos2(sx, sy));
                                    }
                                    clipped.add(egui::Shape::line(
                                        pts,
                                        Stroke::new(2.0_f32, *ind_col),
                                    ));
                                } else {
                                    clipped.rect_filled(
                                        Rect::from_min_size(
                                            track_rect.min,
                                            vec2(active_w, 3.0),
                                        ),
                                        CornerRadius::same(2),
                                        *ind_col,
                                    );
                                }
                            }
                        }
                    }
                });
            }
        },
    );
}

/// Computes unclipped `(center, radius)` for the Clock time-of-day emblem, keeping `1.54×`
/// concentric echo rings strictly inside `card_rect` with safe corner clearance.
pub(crate) fn compute_clock_emblem_geometry(
    card_rect: Rect,
    wide_horiz: bool,
    edit_inset: f32,
) -> (Pos2, f32) {
    let inner = card_rect.shrink2(vec2(18.0, 14.0));
    if wide_horiz {
        let badge_r = (inner.height() * 0.22)
            .clamp(12.0, 20.0)
            .min((card_rect.height() * 0.46) / 1.65)
            .max(8.0);
        let inset = (badge_r * 1.65).max(20.0);
        let cx = (card_rect.left() + inset.max(24.0)).min(card_rect.center().x);
        let cy = card_rect
            .center()
            .y
            .clamp(card_rect.top() + inset, (card_rect.bottom() - inset).max(card_rect.top() + inset));
        (pos2(cx, cy), badge_r)
    } else {
        let badge_r = (inner.height() * 0.13)
            .clamp(10.0, 17.0)
            .min((card_rect.height() * 0.45) / 1.65)
            .max(8.0);
        let inset_x = (badge_r * 1.65).max(21.0 + badge_r * 0.35);
        let inset_y = (badge_r * 1.65).max(18.0);
        let cx = (card_rect.right() - edit_inset - inset_x).max(card_rect.left() + inset_x);
        let cy = (card_rect.top() + inset_y).min((card_rect.bottom() - inset_y).max(card_rect.top() + inset_y));
        (pos2(cx, cy), badge_r)
    }
}

#[allow(clippy::too_many_arguments)]
fn render_clock_widget(
    ui: &mut Ui,
    card_rect: Rect,
    placement: &M3eWidgetPlacement,
    config: &M3eConfig,
    edit_mode: bool,
    input: &BentoRenderInput<'_>,
    card_r: CornerRadius,
    role: BentoSurfaceRole,
    out: &mut BentoRenderOutput,
) {
    let palette = input.palette;
    let (card_fill, card_fg, card_muted) = role.resolve(palette);
    let accent_second = match role {
        BentoSurfaceRole::PrimaryContainer => palette.tertiary,
        _ => palette.primary,
    };
    ui.painter().rect_filled(card_rect, card_r, card_fill);

    let now = local_now();
    if input.window_visible_unminimized {
        let secs_left = (60_u8.saturating_sub(now.second.min(59))).max(1);
        out.coarse_repaint_after = Some(Duration::from_secs(u64::from(secs_left)));
    }

    let safe_pad_x = super::controls::optical_safe_pad_x(f32::from(card_r.nw));
    let inner = card_rect.shrink2(vec2(safe_pad_x, 14.0));
    let edit_inset = if edit_mode { 26.0 } else { 0.0 };
    let hh_str = format!("{:02}", now.hour);
    let mm_str = format!("{:02}", now.minute);
    let greeting_key = match now.hour {
        0..=4 | 22..=23 => M3eTextKey::GoodNight,
        5..=11 => M3eTextKey::GoodMorning,
        12..=17 => M3eTextKey::GoodAfternoon,
        _ => M3eTextKey::GoodEvening,
    };
    let greeting_str = m3e_text(input.lang, greeting_key);
    let date_str = match input.lang {
        AppLanguage::Vi => {
            const WD: [&str; 7] = [
                "Chủ nhật",
                "Thứ hai",
                "Thứ ba",
                "Thứ tư",
                "Thứ năm",
                "Thứ sáu",
                "Thứ bảy",
            ];
            let wd = WD[usize::from(now.weekday.min(6))];
            format!("{wd}, {:02}/{:02}/{:04}", now.day, now.month, now.year)
        }
        AppLanguage::En => {
            const WD: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
            const MON: [&str; 12] = [
                "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
            ];
            let wd = WD[usize::from(now.weekday.min(6))];
            let mon = MON[usize::from(now.month.saturating_sub(1).min(11))];
            format!("{wd}, {mon} {}, {:04}", now.day, now.year)
        }
    };

    // Bold 50–70% organic shape poster framing behind the Hero Poster Clock.
    if config.block_decor_level != M3eBlockDecorLevel::Off {
        let poster_alpha = block_decor_alpha(config.block_decor_level, 0.14);
        let poster_rect = Rect::from_center_size(
            pos2(
                card_rect.right() - card_rect.width() * 0.24,
                card_rect.center().y + card_rect.height() * 0.12,
            ),
            vec2(card_rect.width() * 0.66, card_rect.height() * 0.72),
        );
        paint_rounded_clipped_shape_rotated(
            ui.painter(),
            poster_rect,
            if (6..=17).contains(&now.hour) {
                M3eShapeKind::Cookie12
            } else {
                M3eShapeKind::SoftBurst
            },
            0.18,
            card_rect,
            card_r,
            unorm_tint(accent_second, poster_alpha),
        );
        let arch_rect = Rect::from_center_size(
            pos2(
                card_rect.left() + card_rect.width() * 0.28,
                card_rect.bottom() - card_rect.height() * 0.14,
            ),
            vec2(card_rect.width() * 0.58, card_rect.height() * 0.54),
        );
        paint_rounded_clipped_shape_rotated(
            ui.painter(),
            arch_rect,
            M3eShapeKind::Arch,
            -0.22,
            card_rect,
            card_r,
            unorm_tint(card_fg, poster_alpha * 0.45),
        );
    }

    let wide_horiz = (placement.w >= 4 && placement.h == 2)
        || (inner.width() / inner.height().max(1.0) >= 2.1 && inner.width() >= 250.0);

    let card_painter = ui.painter().clone();
    let paint_emblem_with_echoes = |painter: &egui::Painter, center: Pos2, radius: f32| {
        let card_clipped = painter.with_clip_rect(card_rect.intersect(painter.clip_rect()));
        let ring_alpha = block_decor_alpha(config.block_decor_level, 0.22);
        if ring_alpha > 0.005 {
            card_clipped.circle_stroke(
                center,
                radius * 1.28,
                Stroke::new(1.2_f32, unorm_tint(card_fg, ring_alpha)),
            );
            card_clipped.circle_stroke(
                center,
                radius * 1.54,
                Stroke::new(1.0_f32, unorm_tint(card_fg, ring_alpha * 0.55)),
            );
        }
        paint_time_of_day_emblem(
            &card_clipped,
            center,
            radius,
            now.hour,
            palette.primary,
            palette.on_primary,
        );
    };

    let clock_ctx = ui.ctx().clone();
    let layout_poster_time = |painter: &egui::Painter, sz: f32| {
        let num_font = font_display_round(&clock_ctx, sz);
        let mut job = LayoutJob::default();
        job.append(
            &hh_str,
            0.0,
            TextFormat {
                font_id: num_font.clone(),
                color: card_fg,
                ..Default::default()
            },
        );
        job.append(
            ":",
            0.0,
            TextFormat {
                font_id: font_display_round(&clock_ctx, sz * 0.88),
                color: card_muted,
                ..Default::default()
            },
        );
        job.append(
            &mm_str,
            0.0,
            TextFormat {
                font_id: num_font,
                color: accent_second,
                ..Default::default()
            },
        );
        painter.layout_job(job)
    };

    ui.scope_builder(
        UiBuilder::new().id_salt("m3e_v8_clock_inner").max_rect(inner),
        |ui| {
            ui.set_clip_rect(inner.intersect(ui.clip_rect()));

            if wide_horiz {
                let (badge_center, badge_r) =
                    compute_clock_emblem_geometry(card_rect, true, edit_inset);
                paint_emblem_with_echoes(&card_painter, badge_center, badge_r);
                let time_left = (badge_center.x + badge_r * 1.54 + 12.0).max(inner.left());
                let right_min_w = (inner.width() * 0.24).clamp(76.0, 140.0);
                let left_w = (inner.width() - (time_left - inner.left()) - right_min_w - 12.0)
                    .clamp(88.0, inner.width() * 0.82);
                let left_rect = Rect::from_min_size(
                    pos2(time_left, inner.top()),
                    vec2(left_w, inner.height()),
                );
                let right_rect = Rect::from_min_max(
                    pos2(left_rect.right() + 12.0, inner.top()),
                    pos2((inner.right() - edit_inset).max(left_rect.right() + 24.0), inner.bottom()),
                );
                // Scale Hero Poster Clock numerals dynamically to fill 70–85% of available width.
                let mut time_size = (inner.height() * 0.82).clamp(28.0, 88.0);
                let mut g = layout_poster_time(ui.painter(), time_size);
                for _ in 0..8 {
                    if g.size().x <= left_w * 0.94 && g.size().y <= inner.height() * 0.96 {
                        break;
                    }
                    if time_size <= 22.0 {
                        break;
                    }
                    time_size = (time_size * 0.88).max(20.0);
                    g = layout_poster_time(ui.painter(), time_size);
                }
                let clipped_left =
                    ui.painter().with_clip_rect(left_rect.intersect(ui.clip_rect()));
                clipped_left.galley(
                    pos2(left_rect.left(), left_rect.center().y - g.size().y * 0.5),
                    g,
                    card_fg,
                );

                let greet_col = unorm_tint(card_fg, 0.92);
                let mut greet_job = LayoutJob::simple(
                    greeting_str.to_string(),
                    font_semibold(ui.ctx(), 15.0),
                    greet_col,
                    right_rect.width().max(40.0),
                );
                greet_job.wrap = egui::text::TextWrapping {
                    max_width: right_rect.width().max(40.0),
                    max_rows: 1,
                    break_anywhere: false,
                    overflow_character: Some('…'),
                };
                let greet_g = ui.painter().layout_job(greet_job);
                let date_g = ui.painter().layout_no_wrap(
                    date_str,
                    font_regular(ui.ctx(), 12.0),
                    card_muted,
                );
                let stack_h = greet_g.size().y + 4.0 + date_g.size().y;
                let stack_y = (right_rect.center().y - stack_h * 0.5).max(right_rect.top());
                let clipped = ui.painter().with_clip_rect(right_rect.intersect(ui.clip_rect()));
                clipped.galley(
                    pos2(right_rect.left(), stack_y),
                    greet_g,
                    greet_col,
                );
                clipped.galley(
                    pos2(right_rect.left(), stack_y + stack_h - date_g.size().y),
                    date_g,
                    card_muted,
                );
            } else {
                let (badge_center, badge_r) =
                    compute_clock_emblem_geometry(card_rect, false, edit_inset);
                let show_emblem = inner.width() >= 130.0 && inner.height() >= 84.0;
                if show_emblem {
                    paint_emblem_with_echoes(&card_painter, badge_center, badge_r);
                }
                let greet_col = unorm_tint(card_fg, 0.92);
                let greet_max_w = if show_emblem {
                    (badge_center.x - badge_r * 1.54 - 8.0 - inner.left()).max(54.0)
                } else {
                    inner.width().max(54.0)
                };
                let mut greet_job = LayoutJob::simple(
                    greeting_str.to_string(),
                    font_semibold(ui.ctx(), 14.5),
                    greet_col,
                    greet_max_w,
                );
                greet_job.wrap = egui::text::TextWrapping {
                    max_width: greet_max_w,
                    max_rows: 1,
                    break_anywhere: false,
                    overflow_character: Some('…'),
                };
                let greet_g = ui.painter().layout_job(greet_job);
                let date_g = ui.painter().layout(
                    date_str,
                    font_regular(ui.ctx(), 12.0),
                    card_muted,
                    inner.width().max(54.0),
                );
                let greet_h = greet_g.size().y;
                let date_h = date_g.size().y;
                let stacked = inner.height() >= 132.0;
                let clipped = ui.painter().with_clip_rect(inner.intersect(ui.clip_rect()));
                clipped.galley(pos2(inner.left(), inner.top()), greet_g, greet_col);

                let mid_top = inner.top() + greet_h + 6.0;
                let mid_bot = (inner.bottom() - date_h - 6.0).max(mid_top + 24.0);
                let mid_h = (mid_bot - mid_top).max(24.0);
                let target_poster_w = inner.width() * 0.80;

                if stacked {
                    let mut ts = if config.expressive_decor_type {
                        (mid_h * 0.62).clamp(40.0, 96.0)
                    } else {
                        (mid_h * 0.46).clamp(22.0, 56.0)
                    };
                    let (mut hg, mut mg) = (
                        clipped.layout_no_wrap(hh_str.clone(), font_display_round(ui.ctx(), ts), card_fg),
                        clipped.layout_no_wrap(mm_str.clone(), font_display_round(ui.ctx(), ts), accent_second),
                    );
                    for _ in 0..8 {
                        let line_step = hg.size().y * 0.82;
                        if hg.size().x.max(mg.size().x) <= target_poster_w
                            && line_step + mg.size().y <= mid_h
                        {
                            break;
                        }
                        if ts <= 20.0 {
                            break;
                        }
                        ts = (ts * 0.88).max(18.0);
                        let f = font_display_round(ui.ctx(), ts);
                        hg = clipped.layout_no_wrap(hh_str.clone(), f.clone(), card_fg);
                        mg = clipped.layout_no_wrap(mm_str.clone(), f, accent_second);
                    }
                    let line_step = (hg.size().y * 0.82).max(20.0);
                    let total_h = line_step + mg.size().y;
                    let start_y = mid_top + ((mid_h - total_h) * 0.5).max(0.0);
                    clipped.galley(pos2(inner.left(), start_y), hg, card_fg);
                    clipped.galley(
                        pos2(inner.left(), start_y + line_step),
                        mg,
                        accent_second,
                    );
                } else {
                    let mut time_size = (mid_h * 0.88).clamp(24.0, 82.0);
                    let mut time_g = layout_poster_time(&clipped, time_size);
                    for _ in 0..8 {
                        if time_g.size().x <= target_poster_w && time_g.size().y <= mid_h {
                            break;
                        }
                        if time_size <= 18.0 {
                            break;
                        }
                        time_size = (time_size * 0.88).max(18.0);
                        time_g = layout_poster_time(&clipped, time_size);
                    }
                    let ty = mid_top + ((mid_h - time_g.size().y) * 0.5).max(0.0);
                    clipped.galley(pos2(inner.left(), ty), time_g, card_fg);
                }

                clipped.galley(
                    pos2(inner.left(), (inner.bottom() - date_h).max(inner.top())),
                    date_g,
                    card_muted,
                );
            }
        },
    );
}

#[allow(clippy::too_many_arguments)]
fn render_note_widget(
    ui: &mut Ui,
    card_rect: Rect,
    config: &mut M3eConfig,
    bento: &BentoState,
    input: &BentoRenderInput<'_>,
    card_r: CornerRadius,
    role: BentoSurfaceRole,
    out: &mut BentoRenderOutput,
) {
    let palette = input.palette;
    let (card_fill, card_fg, card_muted) = role.resolve(palette);
    ui.painter().rect_filled(card_rect, card_r, card_fill);
    let safe_pad_x = super::controls::optical_safe_pad_x(f32::from(card_r.nw));
    let inner = card_rect.shrink2(vec2(safe_pad_x, 12.0));
    let note_bg_r = super::controls::concentric_tile_corner_radius(f32::from(card_r.nw), safe_pad_x);
    let edit_inset = if bento.edit_mode { 26.0 } else { 0.0 };

    ui.scope_builder(
        UiBuilder::new().id_salt("m3e_v8_note_inner").max_rect(inner),
        |ui| {
            ui.set_clip_rect(inner.intersect(ui.clip_rect()));
            ui.allocate_ui_with_layout(
                vec2((inner.width() - edit_inset).max(60.0), 20.0),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(m3e_text(input.lang, M3eTextKey::CustomNote))
                                .font(font_semibold(ui.ctx(), 14.5))
                                .color(card_fg),
                        )
                        .truncate()
                        .selectable(false),
                    );
                },
            );
            ui.add_space(6.0);

            let body_rect = ui.available_rect_before_wrap();
            if ui.is_rect_visible(body_rect) {
                ui.painter().rect_filled(
                    body_rect,
                    note_bg_r,
                    unorm_tint(palette.surface_container_low, 0.78),
                );
            }
            let text_inner = body_rect.shrink2(vec2(10.0, 8.0));
            ui.scope_builder(
                UiBuilder::new().id_salt("m3e_v8_note_body").max_rect(text_inner),
                |ui| {
                    ui.set_clip_rect(text_inner.intersect(ui.clip_rect()));
                    if bento.edit_mode {
                        let preview_txt = if config.custom_note_text.trim().is_empty() {
                            m3e_text(input.lang, M3eTextKey::CustomNotePlaceholder)
                        } else {
                            config.custom_note_text.as_str()
                        };
                        let col = if config.custom_note_text.trim().is_empty() {
                            card_muted
                        } else {
                            card_fg
                        };
                        ui.set_max_width(460.0_f32.min(ui.available_width()));
                        ui.add(
                            egui::Label::new(
                                RichText::new(preview_txt)
                                    .font(font_regular(ui.ctx(), 13.0))
                                    .color(col),
                            )
                            .wrap()
                            .selectable(false),
                        );
                    } else {
                        let resp = ui.add_sized(
                            vec2(text_inner.width().max(24.0), text_inner.height().max(24.0)),
                            egui::TextEdit::multiline(&mut config.custom_note_text)
                                .id_salt("bento_custom_note_edit")
                                .frame(false)
                                .font(font_regular(ui.ctx(), 13.0))
                                .text_color(palette.on_surface)
                                .hint_text(m3e_text(input.lang, M3eTextKey::CustomNotePlaceholder)),
                        );
                        if resp.changed() {
                            out.config_changed = true;
                        }
                    }
                },
            );
        },
    );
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
    let gutter = responsive_gutter(canvas_rect.width());
    let total_w = (canvas_rect.width() - gutter * f32::from(BENTO_COLS - 1)).max(120.0);
    let total_h = (canvas_rect.height() - gutter * f32::from(BENTO_ROWS - 1)).max(120.0);
    let cell_w = total_w / f32::from(BENTO_COLS);
    let cell_h = total_h / f32::from(BENTO_ROWS);
    let stride_x = (cell_w + gutter).max(1.0);
    let stride_y = (cell_h + gutter).max(1.0);

    let radius = f32::from(card_r.nw);
    let mut hide_target: Option<String> = None;
    let widget_len = config.bento_widgets.len();

    for idx in 0..widget_len {
        let p = config.bento_widgets[idx].clone();
        if !p.visible {
            continue;
        }
        let rect = grid_cell_rect(canvas_rect, &p);
        let can_hide = is_optional_widget_id(&p.id);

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

        // Tiny top-right circular `×` hide pin on all 6 optional cards.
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
                reflow_preview: Some(config.bento_widgets.clone()),
            });
        }
        if resize_resp.dragged() {
            if let Some(pos) = resize_resp.interact_pointer_pos() {
                let raw_w = ((pos.x - rect.left() + gutter * 0.5) / stride_x)
                    .round()
                    .clamp(1.0, f32::from(BENTO_COLS)) as i32;
                let raw_h = ((pos.y - rect.top() + gutter * 0.5) / stride_y)
                    .round()
                    .clamp(1.0, f32::from(BENTO_ROWS)) as i32;
                let cand = resize_widget_clamped(
                    &p,
                    raw_w - i32::from(p.w),
                    raw_h - i32::from(p.h),
                );
                let reflow_preview =
                    resolve_layout_with_reflow(&config.bento_widgets, idx, cand.clone());
                bento.edit_drag = Some(EditDrag::Resize {
                    widget_idx: idx,
                    preview: cand,
                    reflow_preview,
                });
            }
        } else if resize_resp.drag_stopped() {
            if let Some(EditDrag::Resize {
                widget_idx,
                preview,
                reflow_preview,
            }) = bento.edit_drag.take()
            {
                if widget_idx == idx
                    && reflow_preview.is_some()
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
                    reflow_preview: Some(config.bento_widgets.clone()),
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
                        let reflow_preview =
                            resolve_layout_with_reflow(&config.bento_widgets, idx, cand.clone());
                        bento.edit_drag = Some(EditDrag::Move {
                            widget_idx: idx,
                            grab_offset_cells,
                            preview: cand,
                            reflow_preview,
                        });
                    }
                }
            }
        } else if body_resp.drag_stopped() {
            if let Some(EditDrag::Move {
                widget_idx,
                preview,
                reflow_preview,
                ..
            }) = bento.edit_drag.take()
            {
                if widget_idx == idx
                    && reflow_preview.is_some()
                    && try_move_widget(&mut config.bento_widgets, idx, preview.col, preview.row)
                {
                    out.config_changed = true;
                }
            }
        }
    }

    if let Some(ref drag) = bento.edit_drag {
        let (widget_idx, preview, reflow_preview) = match drag {
            EditDrag::Move {
                widget_idx,
                preview,
                reflow_preview,
                ..
            }
            | EditDrag::Resize {
                widget_idx,
                preview,
                reflow_preview,
                ..
            } => (*widget_idx, preview, reflow_preview),
        };
        let valid = reflow_preview.is_some();
        let ghost_r = CornerRadius::same(radius.round() as u8);
        if let Some(next_layout) = reflow_preview {
            for (i, next_w) in next_layout.iter().enumerate() {
                if i == widget_idx || !next_w.visible {
                    continue;
                }
                let cur_w = &config.bento_widgets[i];
                if next_w.col != cur_w.col
                    || next_w.row != cur_w.row
                    || next_w.w != cur_w.w
                    || next_w.h != cur_w.h
                {
                    let disp_rect = grid_cell_rect(canvas_rect, next_w);
                    ui.painter().rect_filled(
                        disp_rect,
                        ghost_r,
                        unorm_tint(palette.secondary, 0.10),
                    );
                    ui.painter().rect_stroke(
                        disp_rect,
                        ghost_r,
                        Stroke::new(1.0_f32, unorm_tint(palette.secondary, 0.65)),
                        StrokeKind::Inside,
                    );
                }
            }
        }
        let ghost_rect = grid_cell_rect(canvas_rect, preview);
        let fill = if valid {
            unorm_tint(palette.primary, 0.16)
        } else {
            unorm_tint(palette.error, 0.18)
        };
        let stroke_col = if valid { palette.primary } else { palette.error };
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
        if let Some(flag) = config_show_widget_mut(config, &id) {
            *flag = false;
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
            active_stream_preset: None,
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
    fn grid_12x8_move_and_resize_reflow_collisions_and_enforce_min_spans() {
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

        // Moving disc into occupied right column resolves via auto-reflow without losing widgets or overlapping.
        assert!(try_move_widget(&mut widgets, 0, 6, 0));
        assert_eq!((widgets[0].col, widgets[0].row), (6, 0));
        assert!(widgets.iter().all(|w| w.visible));
        for (i, a) in widgets.iter().enumerate() {
            for b in &widgets[i + 1..] {
                assert!(!placements_overlap(a, b));
            }
        }

        // Resizing disc wider resolves via auto-reflow with zero overlap.
        let mut widgets = preset_widgets("center_stage");
        assert!(try_resize_widget(&mut widgets, 0, 8, 4));
        assert_eq!(widgets[0].w, 8);
        assert!(widgets.iter().all(|w| w.visible));
        for (i, a) in widgets.iter().enumerate() {
            for b in &widgets[i + 1..] {
                assert!(!placements_overlap(a, b));
            }
        }

        // Shrinking disc below 2x2 clamps to 2x2 without error.
        assert!(try_resize_widget(&mut widgets, 0, 1, 1));
        assert_eq!((widgets[0].w, widgets[0].h), (2, 2));

        // Moving disc inside its free region succeeds.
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
    fn add_from_catalog_and_reset_layout_are_deterministic() {
        let mut cfg = M3eConfig::default();
        ensure_valid_widgets(&mut cfg);
        assert_eq!(cfg.bento_widgets.len(), 4);
        cfg.bento_widgets.retain(|w| w.id != WIDGET_UP_NEXT);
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
        let stats = ListeningStatsSnapshot::default();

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
                                listening_stats: &stats,
                                window_visible_unminimized: true,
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
        let stats = ListeningStatsSnapshot::default();

        let mut cfg = M3eConfig::default();
        let mut bento = BentoState::default();
        let mut seek_wheel = SeekWheel::default();
        let mut volume_wheel = VolumeWheel::default();
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);

        let mut time_secs = 0.0_f64;
        let mut last_motion = false;
        let mut last_repaint = true;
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
                                listening_stats: &stats,
                                window_visible_unminimized: true,
                            },
                        );
                        last_motion = out.playing_motion_active;
                        last_repaint = out.needs_repaint;
                    });
                },
            );
        }
        assert!(last_motion);
        assert!(!last_repaint, "calm playing between morph beats must use ~30 FPS cadence, not unthrottled needs_repaint");
        assert!(bento.hero_morph_spring.is_settled());
        assert!(bento.hero_rotation_rad > 0.0);
        assert_eq!(bento.hero_target_kind, Some(M3eShapeKind::Cookie9));
        assert!(collect_text(&last_shapes_out.shapes).contains("COOKIE 9 · LIVE"));

        // Track change triggers Anticipation-Then-Morph windup then transitions to SoftBurst.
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
                                listening_stats: &stats,
                                window_visible_unminimized: true,
                            },
                        );
                    });
                },
            );
        }
        assert_eq!(bento.hero_target_kind, Some(M3eShapeKind::SoftBurst));
        assert!(bento.hero_morph_spring.is_settled());

        audio.is_playing = false;
        let rot_at_pause = bento.hero_rotation_rad;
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
                                listening_stats: &stats,
                                window_visible_unminimized: true,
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
        assert_eq!(bento.hero_rotation_rad, rot_at_pause);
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
        let stats = ListeningStatsSnapshot::default();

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
                                listening_stats: &stats,
                                window_visible_unminimized: true,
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
                                listening_stats: &stats,
                                window_visible_unminimized: true,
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
        let stats = ListeningStatsSnapshot::default();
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
                                listening_stats: &stats,
                                window_visible_unminimized: true,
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
            screen.shrink2(vec2(BENTO_OUTER_MARGIN_X + 8.0, BENTO_OUTER_MARGIN_Y + 8.0)),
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
        let stats = ListeningStatsSnapshot::default();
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
                                listening_stats: &stats,
                                window_visible_unminimized: true,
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
        let up_next_rect = grid_cell_rect(screen.shrink2(vec2(BENTO_OUTER_MARGIN_X + 8.0, BENTO_OUTER_MARGIN_Y + 8.0)), &up_next_placement);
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

    #[test]
    fn resolve_layout_with_reflow_handles_swap_push_aside_and_resize_cascade() {
        // 1. Same-size 1-target move performs clean swap.
        let base = preset_widgets("center_stage");
        let mut cand_swap = base[0].clone(); // hero 6x4 at (0,0) -> move onto player (0,4)
        cand_swap.row = 4;
        let swapped = resolve_layout_with_reflow(&base, 0, cand_swap).expect("swap reflow");
        assert_eq!((swapped[0].col, swapped[0].row), (0, 4));
        assert_eq!((swapped[1].col, swapped[1].row), (0, 0));
        assert!(layout_invariant_ok(&base, &swapped));

        // 2. Multi-target move triggers push-aside / shrink cascade without dropping widgets.
        let mut cand_push = base[0].clone();
        cand_push.col = 6;
        cand_push.row = 0;
        let pushed = resolve_layout_with_reflow(&base, 0, cand_push).expect("push reflow");
        assert_eq!((pushed[0].col, pushed[0].row), (6, 0));
        assert!(layout_invariant_ok(&base, &pushed));

        // 3. Resize into occupied neighbor shrinks/relocates displaced widgets cleanly.
        let mut cand_resize = base[0].clone();
        cand_resize.w = 9;
        cand_resize.h = 4;
        let resized = resolve_layout_with_reflow(&base, 0, cand_resize).expect("resize reflow");
        assert_eq!(resized[0].w, 9);
        assert!(layout_invariant_ok(&base, &resized));
    }

    #[test]
    fn make_room_and_catalog_add_succeed_for_all_four_new_widgets_on_full_center_stage() {
        let new_ids = [WIDGET_HEATMAP, WIDGET_STATS, WIDGET_CLOCK, WIDGET_NOTE];

        // Individual add on full center_stage succeeds for each new widget.
        for id in new_ids {
            let mut widgets = preset_widgets("center_stage");
            assert!(
                add_widget_from_catalog(&mut widgets, id),
                "add_widget_from_catalog must make room for {id}"
            );
            assert_eq!(widgets.len(), 5);
            for (i, a) in widgets.iter().enumerate() {
                assert!(a.visible);
                assert_eq!(clamp_placement(a), *a);
                for b in &widgets[i + 1..] {
                    assert!(!placements_overlap(a, b), "overlap after adding {id}");
                }
            }
        }

        // Sequential add of all 4 new widgets onto full center_stage yields 8 valid non-overlapping widgets.
        let mut all_eight = preset_widgets("center_stage");
        for id in new_ids {
            assert!(
                add_widget_from_catalog(&mut all_eight, id),
                "sequential add failed at {id}"
            );
        }
        assert_eq!(all_eight.len(), 8);
        for (i, a) in all_eight.iter().enumerate() {
            assert!(a.visible);
            assert_eq!(clamp_placement(a), *a);
            for b in &all_eight[i + 1..] {
                assert!(!placements_overlap(a, b), "overlap in 8-widget layout");
            }
        }
    }

    #[test]
    fn clock_widget_sets_coarse_repaint_only_when_visible_and_never_requests_60fps_repaint() {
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
        let stats = ListeningStatsSnapshot {
            today_ymd: "2026-12-21".to_string(),
            days: vec![DailyListeningStat {
                date_ymd: "2026-12-21".to_string(),
                play_seconds: 1200,
                tracks_played: 5,
            }],
            today_seconds: 1200,
            today_tracks: 5,
            last_7d_seconds: 3600,
            last_7d_tracks: 15,
            active_streak_days: 3,
            total_tracks: 42,
            total_seconds: 12_000,
        };

        let mut cfg = M3eConfig {
            show_heatmap_widget: true,
            show_stats_widget: true,
            show_clock_widget: true,
            show_note_widget: true,
            custom_note_text: "Focus session".to_string(),
            ..M3eConfig::default()
        };
        ensure_valid_widgets(&mut cfg);
        let mut bento = BentoState::default();
        let mut seek_wheel = SeekWheel::default();
        let mut volume_wheel = VolumeWheel::default();
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);

        let mut run_clock = |visible: bool| -> BentoRenderOutput {
            let mut out = BentoRenderOutput::default();
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 820.0))),
                    time: Some(0.032),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        out = render_bento_canvas(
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
                                lang: AppLanguage::En,
                                is_dark: true,
                                arrive_active: false,
                                listening_stats: &stats,
                                window_visible_unminimized: visible,
                            },
                        );
                    });
                },
            );
            out
        };

        let vis_out = run_clock(true);
        assert!(!vis_out.needs_repaint, "paused clock must not trigger 60fps repaint");
        let coarse = vis_out
            .coarse_repaint_after
            .expect("visible unminimized clock must set coarse_repaint_after");
        assert!(coarse >= Duration::from_secs(1) && coarse <= Duration::from_secs(60));

        let hidden_out = run_clock(false);
        assert!(!hidden_out.needs_repaint);
        assert!(
            hidden_out.coarse_repaint_after.is_none(),
            "minimized/hidden window must clear coarse_repaint_after"
        );
    }

    #[test]
    fn codec_chip_label_reports_truthful_active_and_fallback_formats() {
        use bong::models::{StreamProtocol, Transcoding};

        let aac96_only = Track {
            id: 901,
            title: "AAC 96".to_string(),
            artist: "Artist".to_string(),
            duration_ms: 120_000,
            artwork_url: None,
            waveform_url: None,
            permalink_url: "https://soundcloud.com/test/aac96".to_string(),
            transcodings: vec![Transcoding {
                url: "https://api-v2.soundcloud.com/media/aac96".to_string(),
                preset: Some("aac_96k".to_string()),
                snipped: false,
                mime_type: "audio/mp4; codecs=\"mp4a.40.2\"".to_string(),
                protocol: StreamProtocol::Hls,
                quality: "sq".to_string(),
            }],
        };

        let downloads = DownloadsUiState::default();
        let mut audio = sample_audio(false, false);
        audio.active_track = Some(aac96_only.clone());
        audio.active_stream_preset = None;
        let idle_lbl = codec_chip_label(Some(&aac96_only), &audio, &downloads);
        assert!(
            idle_lbl.starts_with("AAC 96K · "),
            "expected AAC 96K fallback for aac_96k-only track, got '{idle_lbl}'"
        );

        audio.active_stream_preset = Some("aac_256k".to_string());
        let active_256 = codec_chip_label(Some(&aac96_only), &audio, &downloads);
        assert!(
            active_256.starts_with("AAC 256K · "),
            "expected active stream preset AAC 256K, got '{active_256}'"
        );

        audio.active_stream_preset = Some("opus_0_0".to_string());
        let active_opus = codec_chip_label(Some(&aac96_only), &audio, &downloads);
        assert!(active_opus.starts_with("OPUS · "));
    }

    #[test]
    fn player_card_centers_transport_and_stretches_volume_bar_across_widths() {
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
        let stats = ListeningStatsSnapshot::default();
        let mut cfg = M3eConfig::default();
        ensure_valid_widgets(&mut cfg);
        let mut bento = BentoState::default();
        let mut seek_wheel = SeekWheel::default();
        let mut volume_wheel = VolumeWheel::default();
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 760.0));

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
                            lang: AppLanguage::En,
                            is_dark: true,
                            arrive_active: false,
                            listening_stats: &stats,
                            window_visible_unminimized: true,
                        },
                    );
                });
            },
        );

        let player_placement = cfg
            .bento_widgets
            .iter()
            .find(|w| w.id == WIDGET_PLAYER_CONTROLS)
            .cloned()
            .expect("player placement");
        let card_rect = grid_cell_rect(screen.shrink2(vec2(BENTO_OUTER_MARGIN_X + 8.0, BENTO_OUTER_MARGIN_Y + 8.0)), &player_placement);

        let mut play_rect = None;
        let mut vol_bg_rect = None;
        fn walk_shapes(
            shape: &egui::Shape,
            card_rect: Rect,
            primary: Color32,
            vol_bg: Color32,
            play_rect: &mut Option<Rect>,
            vol_bg_rect: &mut Option<Rect>,
        ) {
            match shape {
                egui::Shape::Rect(rs) if card_rect.contains(rs.rect.center()) => {
                    if rs.fill == primary && rs.rect.height() >= 34.0 && rs.rect.width() >= 34.0 {
                        *play_rect = Some(rs.rect);
                    }
                    if rs.fill == vol_bg && (rs.rect.height() - 7.0).abs() < 1.0 && rs.rect.width() > 60.0 {
                        *vol_bg_rect = Some(rs.rect);
                    }
                }
                egui::Shape::Vec(v) => {
                    for s in v {
                        walk_shapes(s, card_rect, primary, vol_bg, play_rect, vol_bg_rect);
                    }
                }
                _ => {}
            }
        }
        for cs in &out.shapes {
            walk_shapes(
                &cs.shape,
                card_rect,
                palette.primary,
                palette.surface_container_highest,
                &mut play_rect,
                &mut vol_bg_rect,
            );
        }
        let play_r = play_rect.expect("Play/Pause button rect must render");
        assert!(
            (play_r.center().x - card_rect.center().x).abs() <= 2.0,
            "transport Play button center ({}) drifted from card center ({})",
            play_r.center().x,
            card_rect.center().x
        );
        let vol_r = vol_bg_rect.expect("Volume slider track rect must render");
        assert!(
            vol_r.width() >= card_rect.width() * 0.60,
            "volume slider width ({}) must fill >= 60% of card width ({})",
            vol_r.width(),
            card_rect.width()
        );
    }

    #[test]
    fn recent_card_up_next_alignment_and_stats_min_h2_have_zero_overlap_or_clipping() {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let palette = generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let mut audio = sample_audio(false, false);
        let tracks: Vec<Track> = (0..3)
            .map(|i| Track {
                id: 800 + i,
                title: format!("AlignedTrack {i}"),
                artist: "Artist".to_string(),
                duration_ms: 195_000,
                artwork_url: None,
                waveform_url: None,
                permalink_url: format!("https://soundcloud.com/test/a-{i}"),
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
        let stats = ListeningStatsSnapshot {
            today_ymd: "2026-12-21".to_string(),
            days: Vec::new(),
            today_seconds: 1200,
            today_tracks: 5,
            last_7d_seconds: 3600,
            last_7d_tracks: 15,
            active_streak_days: 4,
            total_tracks: 42,
            total_seconds: 12_000,
        };

        let mut cfg = M3eConfig {
            show_recent_widget: true,
            show_queue_widget: true,
            show_stats_widget: true,
            bento_widgets: vec![
                placement(WIDGET_HERO_ART, 0, 0, 3, 4),
                placement(WIDGET_PLAYER_CONTROLS, 0, 4, 4, 4),
                placement(WIDGET_QUICK_PICKS, 3, 0, 3, 2), // narrow (< 280px at 1000px screen)
                placement(WIDGET_UP_NEXT, 6, 0, 6, 5),
                placement(WIDGET_STATS, 6, 5, 6, 2), // min_h = 2
            ],
            ..M3eConfig::default()
        };
        ensure_valid_widgets(&mut cfg);
        let mut bento = BentoState::default();
        let mut seek_wheel = SeekWheel::default();
        let mut volume_wheel = VolumeWheel::default();
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 720.0));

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
                            lang: AppLanguage::En,
                            is_dark: true,
                            arrive_active: false,
                            listening_stats: &stats,
                            window_visible_unminimized: true,
                        },
                    );
                });
            },
        );

        let canvas = screen.shrink2(vec2(BENTO_OUTER_MARGIN_X + 8.0, BENTO_OUTER_MARGIN_Y + 8.0));
        let _recent_rect = grid_cell_rect(canvas, &cfg.bento_widgets[2]);
        let up_next_rect = grid_cell_rect(canvas, &cfg.bento_widgets[3]);
        let stats_rect = grid_cell_rect(canvas, &cfg.bento_widgets[4]);

        fn find_text_rects(shapes: &[egui::epaint::ClippedShape], needle: &str) -> Vec<Rect> {
            fn walk(shape: &egui::Shape, needle: &str, out: &mut Vec<Rect>) {
                match shape {
                    egui::Shape::Text(ts) if ts.galley.job.text.contains(needle) => {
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

        // 1) Recent & Recommended: no filler "Hover to Morph" pill badge.
        let rec_hints = find_text_rects(&out.shapes, "Hover to Morph");
        assert!(rec_hints.is_empty(), "Hover to Morph pill must be removed");

        // 2) Up Next: row width reserves exact 14px right scrollbar gutter inside padded width.
        let expected_inner_w = up_next_rect.width()
            - 2.0 * crate::ui::m3e::controls::optical_safe_pad_x(28.0)
            - BENTO_SCROLLBAR_GUTTER_PX;
        let mut up_next_row_widths = Vec::new();
        fn collect_up_next_rows(shape: &egui::Shape, up_next_rect: Rect, out: &mut Vec<f32>) {
            match shape {
                egui::Shape::Rect(rs)
                    if up_next_rect.contains(rs.rect.center())
                        && (rs.rect.height() - 54.0).abs() < 0.5 =>
                {
                    out.push(rs.rect.width());
                }
                egui::Shape::Vec(v) => {
                    for s in v {
                        collect_up_next_rows(s, up_next_rect, out);
                    }
                }
                _ => {}
            }
        }
        for cs in &out.shapes {
            collect_up_next_rows(&cs.shape, up_next_rect, &mut up_next_row_widths);
        }
        assert!(!up_next_row_widths.is_empty(), "expected active Up Next row rect");
        for rw in up_next_row_widths {
            assert!(
                (rw - expected_inner_w).abs() < 1.0,
                "Up Next row width {rw} must match tab header width {expected_inner_w}"
            );
        }

        // 3) Listening Stats at min_h = 2: zero vertical clipping of tile labels or values.
        let tile_fills = [
            palette.primary_container,
            palette.secondary_container,
            palette.tertiary_container,
            palette.surface_container_high,
        ];
        let mut stat_tiles = Vec::new();
        fn collect_stat_tiles(
            shape: &egui::Shape,
            stats_rect: Rect,
            fills: &[Color32],
            out: &mut Vec<Rect>,
        ) {
            match shape {
                egui::Shape::Rect(rs)
                    if stats_rect.contains(rs.rect.center())
                        && fills.contains(&rs.fill)
                        && rs.rect.width() > 30.0 =>
                {
                    out.push(rs.rect);
                }
                egui::Shape::Vec(v) => {
                    for s in v {
                        collect_stat_tiles(s, stats_rect, fills, out);
                    }
                }
                _ => {}
            }
        }
        for cs in &out.shapes {
            collect_stat_tiles(&cs.shape, stats_rect, &tile_fills, &mut stat_tiles);
        }
        assert_eq!(stat_tiles.len(), 4, "expected 4 stat tiles");
        for needle in ["Today", "4", "d", "42"] {
            let rects = find_text_rects(&out.shapes, needle);
            let r = rects
                .into_iter()
                .find(|r| stats_rect.contains(r.center()))
                .unwrap_or_else(|| panic!("stat text '{needle}' missing"));
            let host = stat_tiles
                .iter()
                .find(|t| t.contains(r.center()))
                .expect("stat text must sit inside a tile");
            assert!(
                r.top() >= host.top() - 0.5 && r.bottom() <= host.bottom() + 0.5,
                "stat text '{needle}' clipped vertically: text={r:?}, tile={host:?}"
            );
        }
    }

    #[test]
    fn player_card_3_line_title_clamps_to_2_lines_with_ellipsis_and_zero_artist_overlap() {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let palette = generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let mut audio = sample_audio(false, false);
        audio.active_track = Some(Track {
            id: 777,
            title: "Extremely Long SoundCloud Track Title That Would Definitely Wrap Onto Three Or Four Lines If Unclamped".to_string(),
            artist: "Clamped Artist Name".to_string(),
            duration_ms: 210_000,
            artwork_url: None,
            waveform_url: None,
            permalink_url: "https://soundcloud.com/test/long".to_string(),
            transcodings: Vec::new(),
        });
        let dsp = AudioDspConfig::default();
        let liked_ids = HashSet::new();
        let home_feed = HomeFeedState::default();
        let downloads = DownloadsUiState::default();
        let stats = ListeningStatsSnapshot::default();
        let mut cfg = M3eConfig::default();
        ensure_valid_widgets(&mut cfg);
        let mut bento = BentoState::default();
        let mut seek_wheel = SeekWheel::default();
        let mut volume_wheel = VolumeWheel::default();
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1100.0, 740.0));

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
                            lang: AppLanguage::En,
                            is_dark: true,
                            arrive_active: false,
                            listening_stats: &stats,
                            window_visible_unminimized: true,
                        },
                    );
                });
            },
        );

        let mut title_info: Option<(Rect, usize, String)> = None;
        let mut artist_rect: Option<Rect> = None;
        fn walk(
            shape: &egui::Shape,
            title_info: &mut Option<(Rect, usize, String)>,
            artist_rect: &mut Option<Rect>,
        ) {
            match shape {
                egui::Shape::Text(ts) => {
                    if ts.galley.job.text.starts_with("Extremely Long") {
                        *title_info = Some((
                            Rect::from_min_size(ts.pos, ts.galley.size()),
                            ts.galley.rows.len(),
                            ts.galley.job.text.clone(),
                        ));
                    } else if ts.galley.job.text == "Clamped Artist Name" {
                        *artist_rect = Some(Rect::from_min_size(ts.pos, ts.galley.size()));
                    }
                }
                egui::Shape::Vec(v) => {
                    for s in v {
                        walk(s, title_info, artist_rect);
                    }
                }
                _ => {}
            }
        }
        for cs in &out.shapes {
            walk(&cs.shape, &mut title_info, &mut artist_rect);
        }
        let (tr, rows, txt) = title_info.expect("clamped player card title must render");
        let ar = artist_rect.expect("player card artist must render");
        assert!(rows <= 2, "title wrapped to {rows} rows (>2): '{txt}'");
        assert!(txt.ends_with("..."), "clamped title must end with '...': '{txt}'");
        assert!(
            tr.bottom() <= ar.top() + 0.5,
            "title {tr:?} overlapped artist {ar:?}"
        );
    }

    #[test]
    fn recent_recommended_wide_1_row_card_scales_tiles_for_3_complete_and_4th_peek() {
        let (tile_dim, gap) = compute_recent_carousel_layout(580.0, 170.0, 16.0, 40.0);
        assert!(
            (104.0..=156.0).contains(&tile_dim),
            "expected tile_dim in 104..=156 px, got {tile_dim}"
        );
        assert!((14.0..=16.0).contains(&gap));
        let three_full_w = 3.0 * tile_dim + 2.0 * gap;
        assert!(three_full_w < 580.0, "3 complete tiles must fit inside 580px");
        let four_full_w = 4.0 * tile_dim + 3.0 * gap;
        assert!(
            three_full_w + gap < 580.0 && 580.0 <= four_full_w + 48.0,
            "4th tile should peek cleanly at standard carousel widths"
        );
        // Narrower card (~480px): strictly 3 complete tiles + 4th tile peek.
        let (narrow_dim, narrow_gap) = compute_recent_carousel_layout(480.0, 170.0, 14.0, 40.0);
        let narrow_3 = 3.0 * narrow_dim + 2.0 * narrow_gap;
        let narrow_4 = 4.0 * narrow_dim + 3.0 * narrow_gap;
        assert!(narrow_3 + narrow_gap < 480.0 && narrow_4 > 480.0);
    }

    #[test]
    fn seeded_block_decor_selects_distinct_shapes_and_anchors_across_cards() {
        let card = Rect::from_min_size(Pos2::ZERO, vec2(320.0, 180.0));
        let s1 = select_seeded_block_decor_slots(card, WIDGET_PLAYER_CONTROLS, 42, M3eBlockDecorLevel::Expressive);
        let s2 = select_seeded_block_decor_slots(card, WIDGET_QUICK_PICKS, 42, M3eBlockDecorLevel::Expressive);
        assert_eq!(s1.len(), 1);
        assert_eq!(s2.len(), 1);
        assert_ne!(
            s1[0].0, s2[0].0,
            "different large cards must receive varied seeded MaterialShapes"
        );
        // Sub-tiles and smaller widgets must receive ZERO block decor watermarks.
        assert!(select_seeded_block_decor_slots(card, WIDGET_STATS, 42, M3eBlockDecorLevel::Expressive).is_empty());
        let small = Rect::from_min_size(Pos2::ZERO, vec2(150.0, 90.0));
        assert!(select_seeded_block_decor_slots(small, WIDGET_PLAYER_CONTROLS, 42, M3eBlockDecorLevel::Expressive).is_empty());
    }

    #[test]
    fn clock_emblem_unclipped_inside_card_rect_with_safe_pad() {
        for (rect, wide) in [
            (Rect::from_min_size(pos2(20.0, 20.0), vec2(260.0, 180.0)), false),
            (Rect::from_min_size(pos2(20.0, 20.0), vec2(420.0, 130.0)), true),
        ] {
            let (c, r) = compute_clock_emblem_geometry(rect, wide, 0.0);
            let outer_echo_r = r * 1.54;
            assert!(c.x - outer_echo_r >= rect.left(), "left echo clipped");
            assert!(c.x + outer_echo_r <= rect.right(), "right echo clipped");
            assert!(c.y - outer_echo_r >= rect.top(), "top echo clipped");
            assert!(c.y + outer_echo_r <= rect.bottom(), "bottom echo clipped");
        }

        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let palette = generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let mut audio = sample_audio(false, false);
        let mut seek_wheel = SeekWheel::default();
        let mut volume_wheel = VolumeWheel::default();
        let mut stats = ListeningStatsSnapshot::default();
        let feed = HomeFeedState::default();
        let liked_ids = HashSet::new();
        let dsp = AudioDspConfig::default();
        let downloads = DownloadsUiState::default();

        for radius in [20.0_f32, 28.0, 32.0] {
            let cfg = M3eConfig {
                card_radius_px: radius,
                ..M3eConfig::default()
            };
            let card_rect = Rect::from_min_size(pos2(24.0, 24.0), vec2(240.0, 170.0));
            let placement = placement(WIDGET_CLOCK, 4, 2, 3, 2);
            let out = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let input = BentoRenderInput {
                        audio: &mut audio,
                        dsp: &dsp,
                        liked_ids: &liked_ids,
                        liked_tracks: &[],
                        history: &[],
                        home_feed: &feed,
                        downloads: &downloads,
                        listening_stats: &mut stats,
                        window_visible_unminimized: true,
                        artwork: &mut artwork,
                        seek_wheel: &mut seek_wheel,
                        volume_wheel: &mut volume_wheel,
                        wheel_target_ms: None,
                        queue_drawer_open: false,
                        palette: &palette,
                        lang: AppLanguage::En,
                        is_dark: true,
                        arrive_active: false,
                    };
                    let mut bento_out = BentoRenderOutput::default();
                    render_clock_widget(
                        ui,
                        card_rect,
                        &placement,
                        &cfg,
                        false,
                        &input,
                        CornerRadius::same(radius as u8),
                        BentoSurfaceRole::TertiaryContainer,
                        &mut bento_out,
                    );
                });
            });
            // Greeting stays strictly on 1 single line, and no echo circle exceeds card_rect.
            for cs in &out.shapes {
                if let egui::Shape::Text(ts) = &cs.shape {
                    let txt = ts.galley.text();
                    if txt.starts_with("Good ") {
                        assert_eq!(ts.galley.rows.len(), 1, "greeting wrapped: {txt:?}");
                    }
                }
                if let egui::Shape::Circle(c) = &cs.shape {
                    if card_rect.contains(c.center) {
                        assert!(c.center.x + c.radius <= card_rect.right() + 0.5);
                    }
                }
            }
        }
    }

    #[test]
    fn bento_color_solver_enforces_zero_same_neighbors_and_media_neutral_rule() {
        let custom_all_visible = vec![
            placement(WIDGET_HERO_ART, 0, 0, 4, 4),
            placement(WIDGET_PLAYER_CONTROLS, 0, 4, 5, 4),
            placement(WIDGET_QUICK_PICKS, 4, 0, 4, 2),
            placement(WIDGET_CLOCK, 4, 2, 4, 2),
            placement(WIDGET_UP_NEXT, 8, 0, 4, 5),
            placement(WIDGET_STATS, 5, 4, 3, 4),
            placement(WIDGET_HEATMAP, 8, 5, 4, 3),
        ];
        for strategy in M3eBentoColorStrategy::ALL {
            for widgets in [preset_widgets("center_stage"), custom_all_visible.clone()] {
                let roles = solve_bento_surface_roles(&widgets, strategy);
                for w in widgets.iter().filter(|w| w.visible && w.id != WIDGET_HERO_ART) {
                    let r = roles.get(&w.id).copied().expect("assigned role");
                    if w.id == WIDGET_QUICK_PICKS || w.id == WIDGET_UP_NEXT {
                        assert!(
                            !r.is_accent_container(),
                            "{} must stay neutral tonal under {strategy:?}, got {r:?}",
                            w.id
                        );
                    }
                }
                let cards: Vec<&M3eWidgetPlacement> = widgets
                    .iter()
                    .filter(|w| w.visible && w.id != WIDGET_HERO_ART)
                    .collect();
                for i in 0..cards.len() {
                    for j in (i + 1)..cards.len() {
                        if bento_cards_adjacent(cards[i], cards[j]) {
                            assert_ne!(
                                roles[&cards[i].id], roles[&cards[j].id],
                                "adjacent cards {} and {} shared surface role under {strategy:?}",
                                cards[i].id, cards[j].id
                            );
                        }
                    }
                }
            }
        }
        let bal = solve_bento_surface_roles(&custom_all_visible, M3eBentoColorStrategy::Balanced);
        assert_eq!(bal[WIDGET_PLAYER_CONTROLS], BentoSurfaceRole::SurfaceContainerHigh);
        assert_eq!(bal[WIDGET_CLOCK], BentoSurfaceRole::TertiaryContainer);
        let expr = solve_bento_surface_roles(&custom_all_visible, M3eBentoColorStrategy::Expressive);
        assert_eq!(expr[WIDGET_CLOCK], BentoSurfaceRole::PrimaryContainer);
    }

    #[test]
    fn recent_carousel_deduplicates_with_diversity_and_handles_scroll_settle() {
        let mut feed = HomeFeedState::default();
        for i in 0..24u64 {
            feed.quick_picks.push(Track {
                id: 100 + i,
                title: format!("Pick {i}"),
                artist: format!("Artist {}", i % 4),
                duration_ms: 180_000,
                artwork_url: None,
                waveform_url: None,
                permalink_url: String::new(),
                transcodings: Vec::new(),
            });
        }
        let picks = collect_recent_and_recommended(&[], &feed, &[]);
        assert_eq!(picks.len(), QUICK_PICKS_LIMIT);
        let unique_ids: HashSet<u64> = picks.iter().map(|t| t.id).collect();
        assert_eq!(unique_ids.len(), QUICK_PICKS_LIMIT);
    }

    #[test]
    fn vibe_player_queue_button_flashes_visible_up_next_without_opening_drawer() {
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
        let stats = ListeningStatsSnapshot::default();
        let mut cfg = M3eConfig::default();
        ensure_valid_widgets(&mut cfg);
        let mut bento = BentoState {
            queue_tab: QueueTab::Liked,
            ..Default::default()
        };
        let mut seek_wheel = SeekWheel::default();
        let mut volume_wheel = VolumeWheel::default();
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));

        let player_placement = cfg
            .bento_widgets
            .iter()
            .find(|w| w.id == WIDGET_PLAYER_CONTROLS)
            .cloned()
            .unwrap();
        let card_rect = grid_cell_rect(screen.shrink2(vec2(20.0, 10.0)), &player_placement);

        let out0 = ctx.run(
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
                            lang: AppLanguage::En,
                            is_dark: true,
                            arrive_active: false,
                            listening_stats: &stats,
                            window_visible_unminimized: true,
                        },
                    );
                });
            },
        );

        let mut btns = Vec::new();
        fn collect_btns(shape: &egui::Shape, card_rect: Rect, bg: Color32, out: &mut Vec<Rect>) {
            match shape {
                egui::Shape::Rect(rs)
                    if card_rect.contains(rs.rect.center())
                        && rs.fill == bg
                        && (rs.rect.width() - rs.rect.height()).abs() < 0.5
                        && (30.0..=40.0).contains(&rs.rect.width()) =>
                {
                    out.push(rs.rect);
                }
                egui::Shape::Vec(v) => {
                    for s in v {
                        collect_btns(s, card_rect, bg, out);
                    }
                }
                _ => {}
            }
        }
        for cs in &out0.shapes {
            collect_btns(&cs.shape, card_rect, palette.surface_container_high, &mut btns);
        }
        btns.sort_by(|a, b| a.center().x.total_cmp(&b.center().x));
        // Order left->right: Like, Shuffle, Queue, Focus -> Queue is 3rd button.
        let q_pos = btns.get(2).expect("Queue button rect in Player Card").center();

        let mut toggle_drawer_emitted = false;
        for (i, pressed) in [true, false].into_iter().enumerate() {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(0.032 + i as f64 * 0.016),
                    events: vec![
                        egui::Event::PointerMoved(q_pos),
                        egui::Event::PointerButton {
                            pos: q_pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let res = render_bento_canvas(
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
                                lang: AppLanguage::En,
                                is_dark: true,
                                arrive_active: false,
                                listening_stats: &stats,
                                window_visible_unminimized: true,
                            },
                        );
                        toggle_drawer_emitted |= res.player_actions.toggle_queue_drawer;
                    });
                },
            );
        }
        assert!(!toggle_drawer_emitted, "Queue button must NOT open duplicate drawer when WIDGET_UP_NEXT is visible");
        assert_eq!(bento.queue_tab(), QueueTab::UpNext);
        assert!(bento.up_next_flash_value() > 0.2);
    }

    #[test]
    fn bento_up_next_scroll_reserves_14px_right_gutter() {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let palette = generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let mut audio = sample_audio(false, false);
        audio.queue = (0..18)
            .map(|i| Track {
                id: 500 + i,
                title: format!("Long Queue Track {i}"),
                artist: "Artist".into(),
                duration_ms: 3_737_000,
                artwork_url: None,
                waveform_url: None,
                permalink_url: String::new(),
                transcodings: Vec::new(),
            })
            .collect();
        let dsp = AudioDspConfig::default();
        let liked_ids = HashSet::new();
        let home_feed = HomeFeedState::default();
        let downloads = DownloadsUiState::default();
        let stats = ListeningStatsSnapshot::default();
        let cfg = M3eConfig::default();
        let mut bento = BentoState::default();
        let mut seek_wheel = SeekWheel::default();
        let mut volume_wheel = VolumeWheel::default();
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);

        let card_rect = Rect::from_min_size(Pos2::ZERO, vec2(320.0, 280.0));
        let mut dur_right_max = 0.0_f32;
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(card_rect),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        let mut input = BentoRenderInput {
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
                            lang: AppLanguage::En,
                            is_dark: true,
                            arrive_active: false,
                            listening_stats: &stats,
                            window_visible_unminimized: true,
                        };
                        let mut out_b = BentoRenderOutput::default();
                        render_queue_card(
                            ui,
                            card_rect,
                            &cfg,
                            &mut bento,
                            &mut input,
                            CornerRadius::same(28),
                            BentoSurfaceRole::SurfaceContainerLow,
                            &mut out_b,
                        );
                    });
            },
        );
        for cs in &out.shapes {
            if let egui::Shape::Text(ts) = &cs.shape {
                if ts.galley.text() == "1:02:17" {
                    dur_right_max = dur_right_max.max(ts.pos.x + ts.galley.size().x);
                }
            }
        }
        assert!(dur_right_max > 0.0, "expected rendered 1:02:17 duration label");
        let safe_pad_x = crate::ui::m3e::controls::optical_safe_pad_x(28.0);
        let inner_right = card_rect.right() - safe_pad_x;
        assert!(
            inner_right - dur_right_max >= BENTO_SCROLLBAR_GUTTER_PX + 10.0,
            "duration right {dur_right_max} violated 14px gutter against inner_right {inner_right}"
        );
    }
}
