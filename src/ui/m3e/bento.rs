//! Material 3 Expressive (M3E) 12x8 Freeform Dot-Grid Canvas & Upright Morph Art (Wave UI-1f).
//!
//! - Real `12 cols x 8 rows` `BentoCardLayout` Grid Canvas with collision enforcement
//! - Clean dot-grid matrix (`• • •`), `1 px` hairline outlines, direct body drag-to-move,
//!   and anchored resize handles on all edges and corners
//! - Upright (`0.0 deg`) event-driven M3E shape morphing Album Art (`Squircle` paused ->
//!   7-shape expressive cycle on play/track-change, zero continuous spin, zero crop)
//! - Adaptive Compact Player Card (`row_span == 3` / compact window) preventing clipping

use std::collections::{HashMap, HashSet};
use std::f32::consts::{FRAC_PI_2, TAU};
use std::sync::Arc;
use std::time::Duration;

use bong::audio::AudioState;
use bong::config::{
    AppLanguage, AudioDspConfig, DEFAULT_M3E_BENTO_PRESET, M3E_CARD_RADIUS_MAX,
    M3E_CARD_RADIUS_MIN, M3E_GRID_ROWS, M3eBentoColorStrategy, M3eBlockDecorLevel, M3eConfig,
    M3eWidgetPlacement,
};
#[cfg(test)]
use bong::config::{ClockStyle, HeatmapRange};
#[cfg(test)]
use bong::db::DailyListeningStat;
use bong::db::{
    ListeningStatsSnapshot, civil_from_days, days_from_civil, format_ymd, local_now, parse_ymd,
};
use bong::models::{CrossfadeStyle, PlayHistoryEntry, StreamProtocol, Track};
use egui::text::LayoutJob;
use egui::{
    Align, Color32, CornerRadius, CursorIcon, FontId, Layout, Margin, Pos2, Rect, Response,
    RichText, Sense, Shape, Stroke, StrokeKind, Ui, UiBuilder, Vec2, pos2, vec2,
};

use crate::ui::artwork::ArtworkCache;
use crate::ui::classic::vector::{IconKey, paint_icon};
use crate::ui::color::{mix_rgb, unorm_tint};
use super::clock;
use crate::ui::i18n::{M3eTextKey, m3e_text, tr};
use crate::ui::m3e::color::{M3ePalette, contrast_ratio};
use crate::ui::m3e::controls::{
    CONNECTED_ACTION_GAP, DynamicButtonGroupState, SeekbarSpringState, SquircleToggleState, TransportGroupState,
    font_mono_bold, m3e_buffer_loader,
    m3e_codec_chip, m3e_connected_button_group, m3e_expressive_seekbar,
    m3e_pill_volume_slider, m3e_squircle_icon_button, m3e_transport_button_group,
    optical_safe_pad_x, optical_safe_pad_y,
};
use crate::ui::m3e::motion::{
    FAST_SPATIAL, SLOW_EFFECTS, Spring1D, SpringSpec, frame_animation_dt,
};
use crate::ui::m3e::queue_list::{
    QUEUE_LIST_TOP_PAD, QUEUE_ROW_H, QUEUE_SCROLLBAR_GUTTER, QueueScrollFade, paint_queue_track_row,
    queue_row_responses, queue_row_rounding, queue_scroll_area,
};
use crate::ui::m3e::shapes::{
    ExpressiveDiscMotion, HoverMorphTileState, M3eShapeKind, ShapePolygon,
    TimeOfDay, paint_hover_morph_tile, paint_morphed_artwork, paint_shape_shadow,
};
use super::decor_system::{
    StatsDecorKind, paint_morphed_block_decor, paint_resolved_block_decor,
    paint_stats_tile_decor_morphed, resolve_block_decor,
};
use super::shell::{
    CountedLabel, font_body as font_regular, font_display, font_display_round, font_medium,
    font_semibold,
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
const RECENT_MORPH_PAD: f32 = 10.0;
const RECENT_ROW_GAP: f32 = 14.0;
const RECENT_PAGE_DURATION: f32 = 0.28;
const BENTO_HEADER_H: f32 = 26.0;
const QUEUE_TRACE_FADE: SpringSpec = SpringSpec::new(60.0, SLOW_EFFECTS.damping_ratio);

#[inline]
fn seeded_recent_hover_shape(index: usize, seed: u64) -> M3eShapeKind {
    super::shapes::seeded_official_shape(seed, index)
}

fn is_light_card_fill(color: Color32) -> bool {
    color == Color32::WHITE
        || crate::ui::artwork::rgb_to_oklch(color.r(), color.g(), color.b()).1 >= 0.024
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
    fn tonal_level(self) -> u8 {
        match self {
            Self::SurfaceContainerLowest => 0,
            Self::SurfaceContainerLow => 1,
            Self::SurfaceContainer => 2,
            Self::SurfaceContainerHigh => 3,
            Self::SurfaceContainerHighest => 4,
            Self::PrimaryContainer | Self::SecondaryContainer | Self::TertiaryContainer => 5,
        }
    }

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
    is_light: bool,
) -> &'static [BentoSurfaceRole] {
    use BentoSurfaceRole::*;
    if is_light {
        match id {
            WIDGET_PLAYER_CONTROLS => {
                return &[SurfaceContainerHigh, SurfaceContainerLowest, SurfaceContainerHighest, PrimaryContainer];
            }
            WIDGET_UP_NEXT | WIDGET_QUICK_PICKS => {
                return &[SurfaceContainerLowest, SurfaceContainerHigh, SurfaceContainerHighest, SurfaceContainer];
            }
            WIDGET_STATS | WIDGET_HEATMAP => {
                return &[SurfaceContainerLowest, SurfaceContainerHigh, SurfaceContainerHighest, SecondaryContainer];
            }
            _ => {}
        }
    }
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
            SurfaceContainer,
            SurfaceContainerLow,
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
                SecondaryContainer,
                PrimaryContainer,
                SurfaceContainerHigh,
                SurfaceContainer,
                SurfaceContainerLow,
                SurfaceContainerHighest,
                SurfaceContainerLowest,
            ],
            M3eBentoColorStrategy::Expressive => &[
                PrimaryContainer,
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
                SurfaceContainerLow,
                SurfaceContainer,
                SurfaceContainerHigh,
                SurfaceContainerLowest,
            ],
            M3eBentoColorStrategy::Expressive => &[
                SurfaceContainer,
                SurfaceContainerLow,
                SurfaceContainerHigh,
                SurfaceContainerLowest,
            ],
            M3eBentoColorStrategy::CalmTonal => &[
                SurfaceContainerLow,
                SurfaceContainer,
                SurfaceContainerHigh,
                SurfaceContainerLowest,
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
                TertiaryContainer,
                SecondaryContainer,
                SurfaceContainerLow,
                SurfaceContainer,
                SurfaceContainerHigh,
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
/// 3. Edge-adjacent cards use distinct roles, with at least two tonal steps preferred.
pub fn solve_bento_surface_roles(
    widgets: &[M3eWidgetPlacement],
    strategy: M3eBentoColorStrategy,
    light_palette: Option<&M3ePalette>,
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
    order.sort_by_key(|&i| {
        let anchor = !matches!(cards[i].id.as_str(), WIDGET_CLOCK | WIDGET_PLAYER_CONTROLS);
        (anchor, std::cmp::Reverse(adj[i].len()), cards[i].id.as_str())
    });

    let candidates: Vec<Vec<BentoSurfaceRole>> = cards
        .iter()
        .map(|card| {
            let mut roles: Vec<_> = candidate_roles_for_widget(&card.id, strategy, light_palette.is_some())
                .iter()
                .copied()
                .filter(|role| light_palette.is_none_or(|p| is_light_card_fill(role.resolve(p).0)))
                .collect();
            if roles.is_empty() {
                roles.push(BentoSurfaceRole::SurfaceContainerLowest);
            }
            roles
        })
        .collect();
    let mut assigned: Vec<Option<BentoSurfaceRole>> = vec![None; n];
    fn backtrack(
        depth: usize,
        order: &[usize],
        cards: &[&M3eWidgetPlacement],
        adj: &[Vec<usize>],
        roles: &[Vec<BentoSurfaceRole>],
        assigned: &mut [Option<BentoSurfaceRole>],
    ) -> bool {
        if depth == order.len() {
            return true;
        }
        let u = order[depth];
        const ROLE_COUNT: usize = BentoSurfaceRole::TertiaryContainer as usize + 1;
        let mut sorted_roles = [BentoSurfaceRole::SurfaceContainerLowest; ROLE_COUNT];
        let candidates = &mut sorted_roles[..roles[u].len()];
        candidates.copy_from_slice(&roles[u]);
        if !matches!(cards[u].id.as_str(), WIDGET_CLOCK | WIDGET_PLAYER_CONTROLS) {
            candidates.sort_by_key(|role| {
                adj[u]
                    .iter()
                    .filter_map(|&v| assigned[v])
                    .map(|neighbor| {
                        let gap = role.tonal_level().abs_diff(neighbor.tonal_level());
                        2_u8.saturating_sub(gap)
                    })
                    .sum::<u8>()
            });
        }
        for &role in candidates.iter() {
            let clash = adj[u]
                .iter()
                .any(|&v| assigned[v].is_some_and(|r| r == role));
            if !clash {
                assigned[u] = Some(role);
                if backtrack(depth + 1, order, cards, adj, roles, assigned) {
                    return true;
                }
                assigned[u] = None;
            }
        }
        false
    }

    let solved = backtrack(0, &order, &cards, &adj, &candidates, &mut assigned);
    let mut out = HashMap::with_capacity(n);
    for (idx, card) in cards.iter().enumerate() {
        let role = if solved { assigned[idx] } else { None }.unwrap_or(candidates[idx][0]);
        out.insert(card.id.clone(), role);
    }
    out
}

#[derive(Default)]
struct BentoSurfaceRoles {
    widgets: Vec<M3eWidgetPlacement>,
    appearance: Option<(M3eBentoColorStrategy, Option<M3ePalette>)>,
    roles: HashMap<String, BentoSurfaceRole>,
}

impl BentoSurfaceRoles {
    fn update(
        &mut self,
        widgets: &[M3eWidgetPlacement],
        strategy: M3eBentoColorStrategy,
        light_palette: Option<&M3ePalette>,
    ) {
        let appearance = Some((strategy, light_palette.copied()));
        if self.widgets != widgets || self.appearance != appearance {
            self.roles = solve_bento_surface_roles(widgets, strategy, light_palette);
            self.widgets.clear();
            self.widgets.extend_from_slice(widgets);
            self.appearance = appearance;
        }
    }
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
            min_w: 2,
            min_h: HEATMAP_MIN_ROWS,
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
        WIDGET_HEATMAP => (6, HEATMAP_MIN_ROWS),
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
    let mut placement = p.clone();
    clamp_placement_in_place(&mut placement);
    placement
}

fn clamp_placement_in_place(p: &mut M3eWidgetPlacement) {
    let bounds = widget_bounds(&p.id);
    let min_w = bounds.min_w.clamp(1, BENTO_COLS);
    let max_w = bounds.max_w.clamp(min_w, BENTO_COLS);
    p.w = p.w.clamp(min_w, max_w);
    p.col = p.col.min(BENTO_COLS.saturating_sub(p.w));

    let min_h = bounds.min_h.clamp(1, BENTO_ROWS);
    let max_h = bounds.max_h.clamp(min_h, BENTO_ROWS);
    p.h = p.h.clamp(min_h, max_h);
    p.row = p.row.min(BENTO_ROWS.saturating_sub(p.h));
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

/// Pulls visible widgets upward to close empty vertical gaps (e.g., when a top-right widget
/// is hidden, `Listening Stats` lifts flush to `row == 0` with the left column).
fn compact_vertical_gaps(widgets: &mut [M3eWidgetPlacement]) {
    let mut order: Vec<usize> = widgets
        .iter()
        .enumerate()
        .filter(|(_, w)| w.visible)
        .map(|(i, _)| i)
        .collect();
    order.sort_by_key(|&i| (widgets[i].row, widgets[i].col, i));
    for idx in order {
        while widgets[idx].row > 0 {
            let mut probe = widgets[idx].clone();
            probe.row -= 1;
            if overlaps_other(widgets, idx, &probe) {
                break;
            }
            widgets[idx].row -= 1;
        }
    }
}

pub fn ensure_valid_widgets(config: &mut M3eConfig) {
    if config.bento_preset.trim().is_empty() {
        config.bento_preset = DEFAULT_M3E_BENTO_PRESET.to_string();
    }
    let mut seen = [false; ALL_WIDGET_IDS.len()];
    let mut valid = std::mem::take(&mut config.bento_widgets);
    let mut grown_heatmap = false;
    valid.retain_mut(|widget| {
        let Some(slot) = ALL_WIDGET_IDS.iter().position(|&id| id == widget.id) else {
            return false;
        };
        if std::mem::replace(&mut seen[slot], true) {
            return false;
        }
        let old_height = widget.h;
        clamp_placement_in_place(widget);
        grown_heatmap |= widget.id == WIDGET_HEATMAP && widget.visible && widget.h > old_height;
        true
    });
    if let Some(idx) = valid.iter().position(|w| grown_heatmap && w.id == WIDGET_HEATMAP) {
        if overlaps_other(&valid, idx, &valid[idx]) {
            // Let optional-widget placement relocate the grown card without resetting the preset.
            valid[idx].visible = false;
        }
    }

    // Ensure core disc & player widgets are always present and visible.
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
        } else {
            let defaults = preset_widgets("center_stage");
            if let Some(def) = defaults.iter().find(|w| w.id == core_id) {
                if let Some(slot) = find_free_slot(&valid, None, core_id, def) {
                    valid.push(slot);
                } else {
                    valid = defaults;
                    break;
                }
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum ResizeHandle {
    Left,
    Right,
    Top,
    Bottom,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

#[derive(Clone, Copy)]
enum ResizeEdge {
    Fixed,
    Start,
    End,
}

impl ResizeEdge {
    fn target(self, start: u8, span: u8, delta: i32, limit: u8, min: u8, max: u8) -> (u8, u8) {
        let start = i32::from(start);
        let end = start + i32::from(span);
        let (min, max, limit) = (i32::from(min), i32::from(max), i32::from(limit));
        let (new_start, new_end) = match self {
            Self::Fixed => (start, end),
            Self::Start => (start.saturating_add(delta).clamp((end - max).max(0), end - min), end),
            Self::End => (start, end.saturating_add(delta).clamp(start + min, (start + max).min(limit))),
        };
        (new_start as u8, (new_end - new_start) as u8)
    }

    fn hit_range(self, start: f32, end: f32, depth: f32) -> (f32, f32) {
        match self {
            Self::Fixed => (start + depth, end - depth),
            Self::Start => (start - 6.0, start + depth),
            Self::End => (end - depth, end + 6.0),
        }
    }
}

impl ResizeHandle {
    const ALL: [Self; 8] = [
        Self::Left, Self::Right, Self::Top, Self::Bottom,
        Self::TopLeft, Self::TopRight, Self::BottomLeft, Self::BottomRight,
    ];

    fn edges(self) -> (ResizeEdge, ResizeEdge) {
        use ResizeEdge::{End, Fixed, Start};
        match self {
            Self::Left => (Start, Fixed),
            Self::Right => (End, Fixed),
            Self::Top => (Fixed, Start),
            Self::Bottom => (Fixed, End),
            Self::TopLeft => (Start, Start),
            Self::TopRight => (End, Start),
            Self::BottomLeft => (Start, End),
            Self::BottomRight => (End, End),
        }
    }

    fn cursor(self) -> CursorIcon {
        match self {
            Self::Left | Self::Right => CursorIcon::ResizeHorizontal,
            Self::Top | Self::Bottom => CursorIcon::ResizeVertical,
            Self::TopLeft | Self::BottomRight => CursorIcon::ResizeNwSe,
            Self::TopRight | Self::BottomLeft => CursorIcon::ResizeNeSw,
        }
    }

    fn grip_center(self, rect: Rect) -> Pos2 {
        match self {
            Self::Left => pos2(rect.left(), rect.center().y),
            Self::Right => pos2(rect.right(), rect.center().y),
            Self::Top => pos2(rect.center().x, rect.top()),
            Self::Bottom => pos2(rect.center().x, rect.bottom()),
            Self::TopLeft => rect.left_top(),
            Self::TopRight => rect.right_top(),
            Self::BottomLeft => rect.left_bottom(),
            Self::BottomRight => rect.right_bottom(),
        }
    }

    fn hit_rect(self, rect: Rect) -> Rect {
        let depth = (rect.width().min(rect.height()) * 0.25).min(16.0);
        let (x, y) = self.edges();
        let (left, right) = x.hit_range(rect.left(), rect.right(), depth);
        let (top, bottom) = y.hit_range(rect.top(), rect.bottom(), depth);
        Rect::from_min_max(pos2(left, top), pos2(right, bottom))
    }
}

fn resize_widget_anchored(
    p: &M3eWidgetPlacement,
    handle: ResizeHandle,
    d_col: i32,
    d_row: i32,
) -> M3eWidgetPlacement {
    let mut base = clamp_placement(p);
    let bounds = widget_bounds(&base.id);
    let (x, y) = handle.edges();
    (base.col, base.w) = x.target(base.col, base.w, d_col, BENTO_COLS, bounds.min_w, bounds.max_w);
    (base.row, base.h) = y.target(base.row, base.h, d_row, BENTO_ROWS, bounds.min_h, bounds.max_h);
    base
}

#[cfg(test)]
fn resize_widget_clamped(p: &M3eWidgetPlacement, d_w: i32, d_h: i32) -> M3eWidgetPlacement {
    resize_widget_anchored(p, ResizeHandle::BottomRight, d_w, d_h)
}

const RESIZE_HANDLE_PROXIMITY_PX: f32 = 28.0;

/// Selects at most one resize handle to show: the active dragged handle (if any),
/// otherwise the single closest edge/corner handle within proximity of `pointer`.
fn closest_visible_resize_handle(
    rect: Rect,
    pointer: Pos2,
    active_drag_handle: Option<ResizeHandle>,
) -> Option<ResizeHandle> {
    if let Some(drag_h) = active_drag_handle {
        return Some(drag_h);
    }
    let mut best: Option<(ResizeHandle, f32)> = None;
    for handle in ResizeHandle::ALL {
        let hit = handle.hit_rect(rect);
        let center_dist = (pointer - handle.grip_center(rect)).length();
        let edge_dist = (pointer - hit.clamp(pointer)).length();
        if (edge_dist <= 8.0 || center_dist <= RESIZE_HANDLE_PROXIMITY_PX)
            && best.is_none_or(|(_, best_d)| center_dist < best_d)
        {
            best = Some((handle, center_dist));
        }
    }
    best.map(|(h, _)| h)
}

fn paint_resize_grip(ui: &Ui, center: Pos2, cursor: CursorIcon, active: bool, palette: &M3ePalette) {
    let (fill, ink) = if active {
        (palette.primary_container, palette.on_primary_container)
    } else {
        (unorm_tint(palette.surface_container_highest, 0.90), palette.on_surface_variant)
    };
    let direction = match cursor {
        CursorIcon::ResizeHorizontal => vec2(4.0, 0.0),
        CursorIcon::ResizeVertical => vec2(0.0, 4.0),
        CursorIcon::ResizeNwSe => vec2(3.0, 3.0),
        _ => vec2(3.0, -3.0),
    };
    ui.painter().circle_filled(center, 6.0, fill);
    ui.painter().line_segment([center - direction, center + direction], Stroke::new(1.5_f32, ink));
}

fn update_resize_preview(
    drag: &mut EditDrag,
    pointer: Pos2,
    stride: Vec2,
    widgets: &[M3eWidgetPlacement],
) {
    if let EditDrag::Resize { widget_idx, handle, press_origin, preview, reflow_preview } = drag {
        let delta = (pointer - *press_origin) / stride;
        let candidate = resize_widget_anchored(
            &widgets[*widget_idx], *handle, delta.x.round() as i32, delta.y.round() as i32,
        );
        if *preview != candidate {
            *reflow_preview = resolve_layout_with_reflow(widgets, *widget_idx, candidate.clone());
            *preview = candidate;
        }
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
#[cfg(test)]
fn try_resize_widget(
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
        compact_vertical_gaps(widgets);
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
        compact_vertical_gaps(widgets);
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
        compact_vertical_gaps(widgets);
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
        handle: ResizeHandle,
        press_origin: Pos2,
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
    shuffle_btn: SquircleToggleState,
    queue_btn: SquircleToggleState,
    mini_player_btn: SquircleToggleState,
    seekbar: SeekbarSpringState,
    recent_picks: RecentPicks,
    recent_tiles: [HoverMorphTileState; QUICK_PICKS_LIMIT],
    recent_scroll_offset: f32,
    recent_scroll_vel: f32,
    recent_drag_velocity: Option<f32>,
    recent_scroll_target: Option<f32>,
    recent_scroll_start: f32,
    recent_scroll_elapsed: f32,
    queue_tab: QueueTab,
    pub queue_group: DynamicButtonGroupState,
    up_next_label: CountedLabel,
    liked_label: CountedLabel,
    up_next_flash: Spring1D,
    up_next_trace_progress: f32,
    up_next_orbit_phase: f32,
    up_next_follow_progress: f32,
    up_next_charge: f32,
    up_next_wave_phase: f32,
    up_next_burst_progress: f32,
    up_next_burst_charge: f32,
    up_next_trace_alpha: Spring1D,
    up_next_keyboard_held: bool,
    up_next_pointer_held: bool,
    up_next_trace_active: bool,
    pub(super) up_next_focus_requested: bool,
    edit_drag: Option<EditDrag>,
    surface_roles: BentoSurfaceRoles,
    prev_queue_drawer_open: bool,
    decor_prev_seed: Option<u64>,
    decor_curr_seed: Option<u64>,
    decor_morph_spring: Spring1D,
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
            shuffle_btn: SquircleToggleState::default(),
            queue_btn: SquircleToggleState::default(),
            mini_player_btn: SquircleToggleState::default(),
            seekbar: SeekbarSpringState::default(),
            recent_picks: RecentPicks::default(),
            recent_tiles: [HoverMorphTileState::default(); QUICK_PICKS_LIMIT],
            recent_scroll_offset: 0.0,
            recent_scroll_vel: 0.0,
            recent_drag_velocity: None,
            recent_scroll_target: None,
            recent_scroll_start: 0.0,
            recent_scroll_elapsed: 0.0,
            queue_tab: QueueTab::UpNext,
            queue_group: DynamicButtonGroupState::default(),
            up_next_label: CountedLabel::default(),
            liked_label: CountedLabel::default(),
            up_next_flash: Spring1D::new(0.0, SpringSpec::new(180.0, 1.0)),
            up_next_trace_progress: 0.0,
            up_next_orbit_phase: 0.0,
            up_next_follow_progress: 0.0,
            up_next_charge: 0.0,
            up_next_wave_phase: 0.0,
            up_next_burst_progress: 0.0,
            up_next_burst_charge: 0.0,
            up_next_trace_alpha: Spring1D::new(0.0, QUEUE_TRACE_FADE),
            up_next_keyboard_held: false,
            up_next_pointer_held: false,
            up_next_trace_active: false,
            up_next_focus_requested: false,
            edit_drag: None,
            surface_roles: BentoSurfaceRoles::default(),
            prev_queue_drawer_open: false,
            decor_prev_seed: None,
            decor_curr_seed: None,
            decor_morph_spring: Spring1D::new(1.0, SpringSpec::new(240.0, 0.90)),
        }
    }
}

impl BentoState {
    pub(super) fn exit_edit_mode(&mut self) {
        self.edit_mode = false;
        self.edit_drag = None;
    }

    pub(super) fn focus_up_next_card(&mut self) {
        self.queue_tab = QueueTab::UpNext;
        if !self.up_next_is_held() || !self.up_next_trace_active {
            self.up_next_flash.snap(1.0);
            self.up_next_flash.set_target(0.0);
            self.reset_up_next_trace();
            self.up_next_trace_alpha.snap(1.0);
            self.up_next_trace_active = true;
        }
    }

    fn up_next_is_held(&self) -> bool {
        self.up_next_keyboard_held || self.up_next_pointer_held
    }

    pub(super) fn set_up_next_keyboard_held(&mut self, held: bool) {
        if held && !self.up_next_is_held() {
            self.focus_up_next_card();
        }
        self.up_next_keyboard_held = held;
    }

    pub(super) fn set_up_next_pointer_held(&mut self, held: bool) {
        if held && !self.up_next_is_held() {
            self.focus_up_next_card();
        }
        self.up_next_pointer_held = held;
    }

    fn reset_up_next_trace(&mut self) {
        self.up_next_trace_progress = 0.0;
        self.up_next_orbit_phase = 0.0;
        self.up_next_follow_progress = 0.0;
        self.up_next_charge = 0.0;
        self.up_next_wave_phase = 0.0;
        self.up_next_burst_progress = 0.0;
        self.up_next_burst_charge = 0.0;
        self.up_next_trace_alpha.snap(0.0);
        self.up_next_trace_active = false;
    }

    fn step_up_next_charge(&mut self, dt: f32) -> f32 {
        const CHARGE_SECS: f32 = 1.65;
        self.up_next_charge = (self.up_next_charge + dt / CHARGE_SECS).min(1.0);
        let charge_eased = queue_charge_eased(self.up_next_charge);
        self.up_next_wave_phase =
            (self.up_next_wave_phase + dt * TAU * (1.0 + 1.8 * charge_eased)).rem_euclid(TAU);
        charge_eased
    }

    fn step_up_next_trace(&mut self, dt: f32) -> bool {
        if !self.up_next_trace_active {
            return false;
        }
        const CHASE_SECS: f32 = 0.56;
        const ORBIT_SPEED: f32 = 0.62;
        const TAP_FOLLOW_SECS: f32 = 0.58;
        const FADE_START: f32 = 0.45;
        const BURST_MIN_CHARGE: f32 = 0.08;

        let mut step_dt = dt.clamp(0.0, 0.05);
        let held = self.up_next_is_held();
        if self.up_next_trace_progress < 1.0 {
            let old = self.up_next_trace_progress;
            let time_to_join = (1.0 - old) * CHASE_SECS;
            let chase_dt = step_dt.min(time_to_join);
            let progress = if step_dt >= time_to_join { 1.0 } else { old + chase_dt / CHASE_SECS };
            self.up_next_trace_progress = progress;
            self.up_next_orbit_phase = (self.up_next_orbit_phase + chase_dt * ORBIT_SPEED).rem_euclid(1.0);
            if held && progress > 0.85 {
                self.step_up_next_charge((progress - old.max(0.85)) * CHASE_SECS);
            }
            step_dt -= chase_dt;
            if progress < 1.0 || step_dt <= 0.0 {
                return true;
            }
        }

        if held {
            let charge_eased = self.step_up_next_charge(step_dt);
            self.up_next_orbit_phase =
                (self.up_next_orbit_phase + step_dt * (0.22 + 0.35 * charge_eased)).rem_euclid(1.0);
            return true;
        }

        if self.up_next_burst_charge > 0.0 || self.up_next_charge >= BURST_MIN_CHARGE {
            if self.up_next_burst_charge == 0.0 {
                self.up_next_burst_charge = std::mem::take(&mut self.up_next_charge);
                self.up_next_burst_progress = 0.0;
            }
            self.up_next_burst_progress = (self.up_next_burst_progress + step_dt / QUEUE_BURST_SECS).min(1.0);
            if self.up_next_burst_progress >= 1.0 {
                self.reset_up_next_trace();
                return false;
            }
            return true;
        }

        self.up_next_charge = 0.0;
        let old_progress = self.up_next_follow_progress;
        let old_time = old_progress.sqrt();
        let remaining_secs = (1.0 - old_time) * TAP_FOLLOW_SECS;
        let follow_dt = step_dt.min(remaining_secs);
        let time = if step_dt >= remaining_secs { 1.0 } else { old_time + follow_dt / TAP_FOLLOW_SECS };
        let progress = time * time;
        self.up_next_follow_progress = progress;
        // Ease into the braking so velocity carries through the join. Integrate
        // the squared progress over this frame to keep the orbit independent of frame rate.
        let mean_progress = (old_progress + old_time * time + progress) / 3.0;
        let orbit_delta = follow_dt * ORBIT_SPEED * (1.0 - mean_progress);
        self.up_next_orbit_phase = (self.up_next_orbit_phase + orbit_delta).rem_euclid(1.0);

        if time >= FADE_START {
            self.up_next_trace_alpha.set_target(0.0);
            let fade_dt = step_dt - (FADE_START - old_time).max(0.0) * TAP_FOLLOW_SECS;
            let fading = self.up_next_trace_alpha.step(fade_dt.max(0.0));
            if time >= 1.0 && !fading {
                self.reset_up_next_trace();
                return false;
            }
        }
        true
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
    pub win_actions: crate::ui::state::WindowActions,
    pub config_changed: bool,
    pub needs_repaint: bool,
    pub playing_motion_active: bool,
    pub hero_disc_visible: bool,
    pub coarse_repaint_after: Option<Duration>,
    pub player_card_rect: Option<Rect>,
}

/// Optional widget IDs currently hidden from the Bento canvas (shown in the morphed Edit Top Bar).
pub(super) fn hidden_optional_widgets(config: &M3eConfig) -> Vec<&'static str> {
    OPTIONAL_WIDGET_IDS
        .iter()
        .copied()
        .filter(|&opt_id| !config_show_widget(config, opt_id))
        .collect()
}

pub(super) fn add_optional_widget(config: &mut M3eConfig, opt_id: &str) {
    if let Some(flag) = config_show_widget_mut(config, opt_id) {
        *flag = true;
    }
    let _ = add_widget_from_catalog(&mut config.bento_widgets, opt_id);
    ensure_valid_widgets(config);
}

pub(super) fn reset_default_bento_layout(config: &mut M3eConfig) {
    reset_layout_to_preset(config, "center_stage");
    config.card_radius_px = 28.0;
}

pub(super) fn widget_label_key_for_bar(id: &str) -> M3eTextKey {
    widget_label_key(id)
}

#[inline]
fn block_decor_alpha(level: M3eBlockDecorLevel, base: f32, is_dark: bool) -> f32 {
    match (level, is_dark) {
        (M3eBlockDecorLevel::Off, _) => 0.0,
        (M3eBlockDecorLevel::Subtle, true) => base * 0.52,
        (M3eBlockDecorLevel::Expressive, true) => base,
        (M3eBlockDecorLevel::Subtle, false) => 0.105,
        (M3eBlockDecorLevel::Expressive, false) => 0.165,
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_seeded_block_decor(
    painter: &egui::Painter,
    card_rect: Rect,
    card_r: CornerRadius,
    level: M3eBlockDecorLevel,
    widget_id: &str,
    prev_seed: Option<u64>,
    seed: u64,
    morph_t: f32,
    ink: Color32,
    base_alpha: f32,
    is_dark: bool,
) {
    let min_dim = card_rect.width().min(card_rect.height());
    let base = base_alpha.clamp(0.06, 0.11);
    let alpha = block_decor_alpha(level, base, is_dark);
    if alpha <= 0.005 || min_dim < 120.0 {
        return;
    }
    let resolved = resolve_block_decor(card_rect, widget_id, seed);
    if let Some(ps) = prev_seed.filter(|&ps| ps != seed && morph_t < 0.999) {
        let from = resolve_block_decor(card_rect, widget_id, ps);
        paint_morphed_block_decor(painter, card_rect, card_r, from, resolved, morph_t, ink, alpha);
    } else {
        paint_resolved_block_decor(painter, card_rect, card_r, resolved, ink, alpha);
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

fn bento_canvas_rect(stage: Rect) -> Rect {
    Rect::from_min_size(
        stage.min,
        vec2(stage.width().max(320.0), stage.height().max(260.0)),
    )
}

pub fn render_bento_canvas(
    ui: &mut Ui,
    config: &mut M3eConfig,
    bento: &mut BentoState,
    mut input: BentoRenderInput<'_>,
) -> BentoRenderOutput {
    let _ = input.dsp;
    let mut out = BentoRenderOutput::default();
    ensure_valid_widgets(config);

    if std::mem::take(&mut bento.up_next_focus_requested)
        && up_next_card_visible(config)
    {
        bento.focus_up_next_card();
    }
    let dt = frame_animation_dt(ui.ctx());
    if bento.up_next_flash.step(dt) {
        out.needs_repaint = true;
    }
    if bento.up_next_pointer_held && !ui.input(|i| i.pointer.primary_down() && i.focused) {
        bento.set_up_next_pointer_held(false);
    }
    if bento.step_up_next_trace(dt) {
        out.needs_repaint = true;
        ui.ctx().request_repaint();
    }
    if bento.decor_curr_seed != Some(config.block_decor_seed) {
        if let Some(prev) = bento.decor_curr_seed {
            bento.decor_prev_seed = Some(prev);
            bento.decor_morph_spring.snap(0.0);
            bento.decor_morph_spring.set_target(1.0);
            out.needs_repaint = true;
        }
        bento.decor_curr_seed = Some(config.block_decor_seed);
    }
    if bento.decor_morph_spring.step(dt) {
        out.needs_repaint = true;
    } else if bento.decor_morph_spring.value >= 0.999 {
        bento.decor_prev_seed = None;
    }
    if !bento.edit_mode {
        bento.edit_drag = None;
    } else {
        let settings_drawer_was_open = ui.ctx().data(|d| {
            d.get_temp::<bool>(egui::Id::new(super::settings::SETTINGS_DRAWER_OPEN_KEY))
                .unwrap_or(false)
        });
        let modal_blocking_esc = ui.ctx().wants_keyboard_input()
            || ui.memory(egui::Memory::any_popup_open)
            || input.queue_drawer_open
            || bento.prev_queue_drawer_open
            || settings_drawer_was_open;
        if !modal_blocking_esc
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            bento.edit_mode = false;
            bento.edit_drag = None;
            out.needs_repaint = true;
        }
    }
    bento.prev_queue_drawer_open = input.queue_drawer_open;

    let stage_rect = ui.max_rect();
    let bg_drag_resp = (!bento.edit_mode).then(|| {
        ui.interact(
            stage_rect,
            egui::Id::new("m3e_bento_bg_drag"),
            Sense::click_and_drag(),
        )
    });
    let bg_pointer = bg_drag_resp
        .as_ref()
        .and_then(Response::interact_pointer_pos);
    let mut on_widget = false;

    let card_r = card_corner_radius(config);
    let stage = ui.available_rect_before_wrap()
        .shrink2(vec2(BENTO_OUTER_MARGIN_X, BENTO_OUTER_MARGIN_Y));
    let canvas_h = if config.show_heatmap_widget {
        stage.height().max(heatmap_min_canvas_height(stage.width(), card_r))
    } else {
        stage.height()
    };
    let frame = egui::Frame::new().inner_margin(Margin::symmetric(
        BENTO_OUTER_MARGIN_X as i8,
        BENTO_OUTER_MARGIN_Y as i8,
    ));
    let mut draw_canvas = |ui: &mut Ui| {
        frame.show(ui, |ui| {
            let palette = input.palette;

            let stage = ui.available_rect_before_wrap();
            let canvas_rect = bento_canvas_rect(Rect::from_min_size(
                stage.min,
                vec2(stage.width(), canvas_h),
            ));
            let _ = ui.allocate_rect(canvas_rect, Sense::hover());

            if bento.edit_mode {
                paint_dot_grid_matrix(ui.painter(), canvas_rect, palette);
            }

            bento.surface_roles.update(
                &config.bento_widgets,
                config.bento_color_strategy,
                (!input.is_dark).then_some(palette),
            );
            let arrive_since = if input.arrive_active {
                crate::ui::arrive::group(ui, "m3e_v8_now_playing_grid")
            } else {
                None
            };

            let widget_count = config.bento_widgets.len();
            for idx in 0..widget_count {
                let placement = &config.bento_widgets[idx];
                if !placement.visible {
                    continue;
                }
                let cell_rect = grid_cell_rect(canvas_rect, placement);
                on_widget |= bg_pointer.is_some_and(|p| cell_rect.contains(p));
                if !bento.edit_mode && !ui.is_rect_visible(cell_rect) {
                    continue;
                }
                let Some(widget_id) = ALL_WIDGET_IDS.iter().copied().find(|&id| id == placement.id)
                else {
                    continue;
                };
                let grid_size = [placement.w, placement.h];
                let role = bento
                    .surface_roles
                    .roles
                    .get(widget_id)
                    .copied()
                    .unwrap_or(BentoSurfaceRole::SurfaceContainerLow);
                let arrive_idx = match widget_id {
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
                    // Only the trace can extend outside the card clip, and it still follows arrival.
                    let queue_trace_painter = (widget_id == WIDGET_UP_NEXT && bento.up_next_trace_active)
                        .then(|| ui.painter().with_clip_rect(cell_rect.expand(30.0)));
                    ui.scope_builder(
                        UiBuilder::new()
                            .id_salt(("m3e_bento_cell", widget_id))
                            .max_rect(cell_rect),
                        |ui| {
                            if widget_id == WIDGET_HERO_ART {
                                // Keep the soft disc shadow unclipped beyond cell bounds.
                                ui.set_clip_rect(cell_rect.expand(24.0).intersect(ui.clip_rect()));
                            } else {
                                ui.set_clip_rect(cell_rect.intersect(ui.clip_rect()));
                            }
                            match widget_id {
                                WIDGET_HERO_ART => render_living_album_disc(
                                    ui,
                                    cell_rect,
                                    grid_size,
                                    config,
                                    bento,
                                    &mut input,
                                    &mut out,
                                ),
                                WIDGET_PLAYER_CONTROLS => render_player_card(
                                    ui,
                                    cell_rect,
                                    grid_size[1],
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
                                    config,
                                    bento,
                                    &mut input,
                                    card_r,
                                    role,
                                    &mut out,
                                ),
                                WIDGET_UP_NEXT => {
                                    render_queue_card(ui, cell_rect, config, bento, &mut input, card_r, role, &mut out);
                                    if let Some(painter) = &queue_trace_painter {
                                        paint_rounded_rect_perimeter_trace(painter, cell_rect, card_r, bento, input.palette);
                                    }
                                }
                                WIDGET_HEATMAP => render_heatmap_widget(
                                    ui,
                                    cell_rect,
                                    config,
                                    bento.edit_mode,
                                    bento.decor_prev_seed.map(|ps| (ps, bento.decor_morph_spring.value)),
                                    &input,
                                    card_r,
                                    role,
                                ),
                                WIDGET_STATS => render_stats_widget(
                                    ui,
                                    cell_rect,
                                    config,
                                    bento.edit_mode,
                                    bento.decor_prev_seed.map(|ps| (ps, bento.decor_morph_spring.value)),
                                    &input,
                                    card_r,
                                    role,
                                ),
                                WIDGET_CLOCK => {
                                    out.coarse_repaint_after = render_clock_widget(
                                        ui,
                                        cell_rect,
                                        clock::layout_aspect(cell_rect),
                                        config,
                                        bento.edit_mode,
                                        &input,
                                        card_r,
                                        role,
                                    );
                                }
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
                out.needs_repaint |= out.config_changed;
            }
        });
    };
    if canvas_h > stage.height() {
        egui::ScrollArea::vertical()
            .id_salt("bento_heatmap_canvas")
            .auto_shrink([false; 2])
            .show(ui, draw_canvas);
    } else {
        draw_canvas(ui);
    }

    if let Some(bg_drag) = bg_drag_resp {
        if !on_widget {
            crate::ui::window_frame::handle_drag_response(&bg_drag, &mut out.win_actions);
        }
    }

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

fn render_living_album_disc(
    ui: &mut Ui,
    zone_rect: Rect,
    [grid_w, grid_h]: [u8; 2],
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

    let dt = frame_animation_dt(ui.ctx());
    let is_playing = input.audio.is_playing;

    let inner_rect = zone_rect.shrink(12.0);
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
                input.palette.tertiary_container,
                input.palette.on_tertiary_container,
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
            let show_badge = grid_w >= 3 && grid_h >= 3 && inner_rect.width() >= 170.0;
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
    let liked_ids = input.liked_ids;
    let downloads = input.downloads;
    let lang = input.lang;
    let shuffle_on = input.audio.shuffle_enabled;

    if !bento.synced_once {
        bento.transport_group =
            TransportGroupState::new([false, input.audio.is_playing, false], config.motion_preset);
        bento.shuffle_btn = SquircleToggleState::new(shuffle_on, config.motion_preset);
        bento.synced_once = true;
    }

    ui.painter().rect_filled(card_rect, card_r, card_fill);
    out.player_card_rect = Some(card_rect);
    paint_seeded_block_decor(
        ui.painter(),
        card_rect,
        card_r,
        config.block_decor_level,
        WIDGET_PLAYER_CONTROLS,
        bento.decor_prev_seed,
        config.block_decor_seed,
        bento.decor_morph_spring.value,
        palette.primary,
        0.075,
        input.is_dark,
    );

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
    let radius = f32::from(card_r.nw);
    let pad_x = optical_safe_pad_x(radius);
    let pad_y = optical_safe_pad_y(radius);
    let inner = card_rect.shrink2(if narrow_pad {
        vec2(pad_x, pad_y)
    } else if roomy {
        vec2(pad_x.max(22.0), pad_y.max(16.0))
    } else {
        vec2(pad_x, pad_y.max(14.0))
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

            let render_mini_player_btn = |ui: &mut Ui,
                                          btn_dim: f32,
                                          bento: &mut BentoState,
                                          lang: AppLanguage,
                                          out: &mut BentoRenderOutput,
                                          child_interacted: &mut bool| {
                let (mini_resp, mini_rep) = m3e_squircle_icon_button(
                    ui,
                    false,
                    vec2(btn_dim, btn_dim),
                    palette,
                    config.motion_preset,
                    &mut bento.mini_player_btn,
                    |painter, r, fg| {
                        paint_icon(painter, IconKey::MiniPlayer, r.center(), 14.5, fg);
                    },
                );
                out.needs_repaint |= mini_rep;
                if mini_resp
                    .on_hover_text(tr(lang, "Mini Player (Ctrl+M)", "Mini Player (Ctrl+M)"))
                    .clicked()
                {
                    *child_interacted = true;
                    out.player_actions.toggle_mini_player = true;
                }
            };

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
                            (band_rect.width()
                                - chip_reserve
                                - if show_chip { 8.0 } else { 0.0 })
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
                                |ui| { m3e_codec_chip(ui, &chip_label, palette); },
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
                        let mut seek_palette = *palette;
                        if contrast_ratio(palette.tertiary, card_fill) >= 3.0 {
                            seek_palette.primary = palette.tertiary;
                            seek_palette.on_primary = palette.on_tertiary;
                        } else if contrast_ratio(palette.secondary, card_fill) >= 3.0 {
                            seek_palette.primary = palette.secondary;
                            seek_palette.on_primary = palette.on_secondary;
                        }
                        let seek_out = m3e_expressive_seekbar(
                            ui,
                            progress,
                            duration_secs,
                            input.audio.is_playing,
                            &seek_palette,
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

            let render_track_actions =
                |ui: &mut Ui,
                 btn_dim: f32,
                 out: &mut BentoRenderOutput,
                 child_interacted: &mut bool| {
                    let (pair_rect, _) = ui.allocate_exact_size(
                        vec2(btn_dim * 2.0 + CONNECTED_ACTION_GAP, btn_dim),
                        Sense::empty(),
                    );
                    let like_rect = Rect::from_min_size(pair_rect.min, Vec2::splat(btn_dim));
                    *child_interacted |= super::shell::render_m3e_track_actions(
                        ui,
                        like_rect,
                        track,
                        15.0,
                        palette,
                        lang,
                        liked_ids,
                        downloads,
                        &mut out.player_actions,
                        &mut out.view_actions,
                    );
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

            let up_next_visible = up_next_card_visible(config);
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
                let was_pointer_held = bento.up_next_pointer_held;
                let pointer_held = up_next_visible
                    && q_resp.is_pointer_button_down_on()
                    && ui.input(|i| i.pointer.primary_down());
                if pointer_held != was_pointer_held {
                    bento.set_up_next_pointer_held(pointer_held);
                    out.needs_repaint = true;
                }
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
                        if !was_pointer_held {
                            bento.focus_up_next_card();
                        }
                        out.needs_repaint = true;
                    } else {
                        out.player_actions.toggle_queue_drawer = true;
                    }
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

            let volume_fixed_w = 48.0 + ui.painter()
                .layout_no_wrap(
                    "100%".to_owned(),
                    font_mono_bold(ui.ctx(), 11.0),
                    palette.on_surface_variant,
                )
                .size().x.ceil();

            let render_full_width_volume = |ui: &mut Ui,
                                            vol_rect: Rect,
                                            input: &mut BentoRenderInput<'_>,
                                            out: &mut BentoRenderOutput,
                                            child_interacted: &mut bool| {
                let bar_w = (vol_rect.width() - volume_fixed_w).max(40.0);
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

                    // Keep the transport centered wherever the utility clusters leave room.
                    let row_top = seek_rect.bottom() + gap_y;
                    let row_rect = Rect::from_min_size(
                        pos2(inner.left(), row_top),
                        vec2(inner.width(), transport_h),
                    );
                    let side_gap = 6.0_f32;
                    let left_zone = Rect::from_min_size(
                        row_rect.min,
                        vec2(
                            side_btn_dim * 3.0 + CONNECTED_ACTION_GAP + side_gap,
                            transport_h,
                        ),
                    );
                    ui.scope_builder(
                        UiBuilder::new()
                            .id_salt("m3e_v8_player_left_btns")
                            .max_rect(left_zone)
                            .layout(Layout::left_to_right(Align::Center)),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = side_gap;
                            render_track_actions(ui, side_btn_dim, out, &mut child_interacted);
                            render_shuffle_btn(ui, side_btn_dim, bento, out, &mut child_interacted);
                        },
                    );
                    let right_w = side_btn_dim * 2.0 + side_gap;
                    let transport_left = left_zone.right() + side_gap;
                    let transport_right = row_rect.right() - right_w - side_gap;
                    let center_x = inner.center().x.clamp(transport_left + 40.0, transport_right - 40.0);
                    let transport_w = 2.0 * (center_x - transport_left).min(transport_right - center_x);
                    render_transport_centered(
                        ui,
                        center_x,
                        row_top,
                        transport_h,
                        transport_w,
                        input.audio.is_playing,
                        bento,
                        out,
                        &mut child_interacted,
                    );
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
                            render_mini_player_btn(
                                ui,
                                side_btn_dim,
                                bento,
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
                                let txt_w = (inner.width() - chip_w - 38.0).max(80.0);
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
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    if show_chip {
                                        m3e_codec_chip(ui, &chip_label, palette);
                                    }
                                });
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
                        vec2(
                            side_btn_dim * 3.0 + CONNECTED_ACTION_GAP + side_gap,
                            transport_h,
                        ),
                    );
                    ui.scope_builder(
                        UiBuilder::new()
                            .id_salt("m3e_v8_player_wide_left")
                            .max_rect(left_zone)
                            .layout(Layout::left_to_right(Align::Center)),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = side_gap;
                            render_track_actions(ui, side_btn_dim, out, &mut child_interacted);
                            render_shuffle_btn(ui, side_btn_dim, bento, out, &mut child_interacted);
                        },
                    );
                    let desired_unit = (transport_h * 1.25).max(28.0);
                    let transport_w = desired_unit * 3.0 + 4.0;
                    let utility_w = side_btn_dim * 2.0 + side_gap * 2.0;
                    let min_right_w = utility_w + volume_fixed_w + 60.0;
                    let transport_center = inner.center().x.min(
                        inner.right() - min_right_w - 8.0 - transport_w * 0.5,
                    );
                    render_transport_centered(
                        ui,
                        transport_center,
                        row_top,
                        transport_h,
                        transport_w,
                        input.audio.is_playing,
                        bento,
                        out,
                        &mut child_interacted,
                    );
                    let right_zone = Rect::from_min_max(
                        pos2(transport_center + transport_w * 0.5 + 8.0, row_top),
                        pos2(inner.right(), row_top + transport_h),
                    );
                    ui.scope_builder(
                        UiBuilder::new()
                            .id_salt("m3e_v8_player_wide_right")
                            .max_rect(right_zone)
                            .layout(Layout::right_to_left(Align::Center)),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = side_gap;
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
                            render_mini_player_btn(
                                ui,
                                side_btn_dim,
                                bento,
                                input.lang,
                                out,
                                &mut child_interacted,
                            );
                            let vol_bar_w =
                                (right_zone.width() - utility_w - volume_fixed_w).clamp(40.0, 160.0);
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
                    let narrow_btn_dim = 28.0_f32.min(side_btn_dim);
                    let spacing = ((inner.width() - narrow_btn_dim * 5.0 - CONNECTED_ACTION_GAP)
                        / 3.0)
                        .max(2.0);
                    ui.scope_builder(
                        UiBuilder::new()
                            .id_salt("m3e_v8_player_narrow_utils")
                            .max_rect(util_rect)
                            .layout(Layout::left_to_right(Align::Center)),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = spacing;
                            render_track_actions(ui, narrow_btn_dim, out, &mut child_interacted);
                            render_shuffle_btn(ui, narrow_btn_dim, bento, out, &mut child_interacted);
                            render_queue_btn(
                                ui,
                                narrow_btn_dim,
                                bento,
                                input.queue_drawer_open,
                                up_next_visible,
                                input.lang,
                                out,
                                &mut child_interacted,
                            );
                            render_mini_player_btn(
                                ui,
                                narrow_btn_dim,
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
        && !out.player_actions.toggle_mini_player
        && out.player_actions.toggle_like_track.is_none()
        && out.player_actions.seek_commit_ms.is_none()
        && out.player_actions.seek_preview_ms.is_none()
        && out.player_actions.set_volume.is_none()
        && out.player_actions.open_artist.is_none()
    {
        out.player_actions.toggle_now_playing = true;
    }
}

#[derive(Default)]
struct RecentPicks {
    history: Vec<PlayHistoryEntry>,
    quick_picks: Vec<Track>,
    liked_tracks: Vec<Track>,
    picks: Arc<[Track]>,
}

impl RecentPicks {
    fn update(
        &mut self,
        history: &[PlayHistoryEntry],
        home_feed: &HomeFeedState,
        liked_tracks: &[Track],
    ) -> Arc<[Track]> {
        if self.history != history
            || self.quick_picks != home_feed.quick_picks
            || self.liked_tracks != liked_tracks
        {
            self.picks = collect_recent_and_recommended(history, home_feed, liked_tracks).into();
            self.history.clear();
            self.history.extend_from_slice(history);
            self.quick_picks.clone_from(&home_feed.quick_picks);
            self.liked_tracks.clear();
            self.liked_tracks.extend_from_slice(liked_tracks);
        }
        Arc::clone(&self.picks)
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

fn compute_recent_carousel_layout(
    avail_w: f32,
    avail_h: f32,
    item_count: usize,
    caption_h: f32,
) -> (usize, f32, f32) {
    let gap = if avail_w >= 520.0 { 18.0 } else { 15.0 };
    let preferred_tile = ((avail_w - gap * 2.0) / 3.35).clamp(92.0, 186.0);
    let max_tile = (preferred_tile * 1.45).min(224.0).min(avail_w);
    let min_row_tile = (preferred_tile * 0.68).clamp(72.0, 104.0).min(avail_w);
    let artwork_height = |rows: usize| {
        (avail_h - (rows - 1) as f32 * RECENT_ROW_GAP) / rows as f32
            - caption_h
            - RECENT_MORPH_PAD
    };

    // Add rows until the artwork can fill the height. Keep a larger tile when
    // splitting into another row would make the captions too narrow.
    let mut rows = 1;
    while rows < item_count.min(3)
        && artwork_height(rows) > max_tile
        && artwork_height(rows + 1) >= min_row_tile
    {
        rows += 1;
    }
    (rows, artwork_height(rows).min(max_tile), gap)
}

fn recent_row_height(tile_dim: f32, caption_h: f32) -> f32 {
    tile_dim + caption_h + RECENT_MORPH_PAD
}

fn recent_tile_top(carousel_rect: Rect, row_idx: usize, row_h: f32) -> f32 {
    carousel_rect.top() + RECENT_MORPH_PAD + row_idx as f32 * (row_h + RECENT_ROW_GAP)
}

fn take_recent_carousel_wheel(input: &mut egui::InputState) -> f32 {
    if input.smooth_scroll_delta.x.abs() > 0.01 {
        std::mem::take(&mut input.smooth_scroll_delta.x)
    } else if input.modifiers.shift && input.smooth_scroll_delta.y.abs() > 0.01 {
        std::mem::take(&mut input.smooth_scroll_delta.y)
    } else {
        0.0
    }
}

impl BentoState {
    fn drag_recent_carousel(&mut self, dx: f32, dt: f32, viewport_w: f32, max_scroll: f32) {
        self.recent_scroll_target = None;
        self.recent_scroll_vel = 0.0;
        let previous = self.recent_scroll_offset;
        self.recent_scroll_offset = (previous - dx).clamp(0.0, max_scroll);
        let dt = dt.clamp(0.008, 0.05);
        let max_speed = viewport_w * 3.0;
        let sample = ((self.recent_scroll_offset - previous) / dt).clamp(-max_speed, max_speed);
        let gain = 1.0 - (-dt / 0.035).exp();
        self.recent_drag_velocity = Some(egui::lerp(
            self.recent_drag_velocity.unwrap_or(0.0)..=sample,
            gain,
        ));
    }

    fn finish_recent_carousel_drag(&mut self, released: bool) {
        if let Some(velocity) = self.recent_drag_velocity.take() {
            self.recent_scroll_vel = if released { velocity } else { 0.0 };
        }
    }

    fn wheel_recent_carousel(&mut self, delta: f32, stride: f32, viewport_w: f32, max_scroll: f32) {
        let notch_step = 0.9 * stride.min(viewport_w);
        let gain = (notch_step / crate::ui::wheel::NOTCH_PX).clamp(1.0, 1.9);
        self.page_recent_carousel(-delta * gain, max_scroll);
    }

    fn step_recent_carousel(&mut self, dt: f32, max_scroll: f32) -> bool {
        self.recent_scroll_offset = self.recent_scroll_offset.clamp(0.0, max_scroll);
        if self.recent_drag_velocity.is_some() {
            return false;
        }
        if self.recent_scroll_target.is_some() {
            return self.step_recent_carousel_page(dt, max_scroll);
        }
        if self.recent_scroll_vel.abs() <= 4.0 {
            self.recent_scroll_vel = 0.0;
            return false;
        }
        let decay = (-dt.clamp(0.0, 0.05) * 13.0).exp();
        let next = self.recent_scroll_offset + self.recent_scroll_vel * (1.0 - decay) / 13.0;
        self.recent_scroll_offset = next.clamp(0.0, max_scroll);
        let velocity = self.recent_scroll_vel * decay;
        self.recent_scroll_vel = if next > 0.0 && next < max_scroll && velocity.abs() > 4.0 {
            velocity
        } else {
            0.0
        };
        self.recent_scroll_vel != 0.0
    }

    fn page_recent_carousel(&mut self, delta: f32, max_scroll: f32) {
        let base = self
            .recent_scroll_target
            .unwrap_or(self.recent_scroll_offset);
        let target = (base + delta).clamp(0.0, max_scroll);
        if (target - base).abs() > f32::EPSILON {
            self.recent_scroll_start = self.recent_scroll_offset;
            self.recent_scroll_elapsed = 0.0;
            self.recent_scroll_target = Some(target);
            self.recent_scroll_vel = 0.0;
        }
    }

    fn step_recent_carousel_page(&mut self, dt: f32, max_scroll: f32) -> bool {
        let Some(target) = self.recent_scroll_target else {
            return false;
        };
        let target = target.min(max_scroll);
        self.recent_scroll_elapsed += dt.clamp(0.0, 0.05);
        let progress = (self.recent_scroll_elapsed / RECENT_PAGE_DURATION).min(1.0);
        let remaining = (1.0 - progress).powi(3);
        let start = self.recent_scroll_start.min(max_scroll);
        self.recent_scroll_offset = target + (start - target) * remaining;
        let moving = progress < 1.0 && (self.recent_scroll_offset - target).abs() > 0.02;
        self.recent_scroll_target = moving.then_some(target);
        if !moving {
            self.recent_scroll_offset = target;
        }
        moving
    }
}

#[allow(clippy::too_many_arguments)]
fn render_recent_recommended_card(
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
    let safe_role = if input.is_dark && role.is_accent_container() {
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
        bento.decor_prev_seed,
        config.block_decor_seed,
        bento.decor_morph_spring.value,
        palette.secondary,
        0.065,
        input.is_dark,
    );

    let radius = f32::from(card_r.nw);
    let inner = card_rect.shrink2(vec2(
        optical_safe_pad_x(radius),
        optical_safe_pad_y(radius).max(16.0),
    ));
    let picks = bento.recent_picks.update(input.history, input.home_feed, input.liked_tracks);
    let dt = frame_animation_dt(ui.ctx());
    let edit_inset = if bento.edit_mode { 26.0 } else { 0.0 };
    let mut header_page_delta = 0.0_f32;

    ui.scope_builder(
        UiBuilder::new().id_salt("m3e_v8_recent_inner").max_rect(inner),
        |ui| {
            ui.set_clip_rect(inner.intersect(ui.clip_rect()));

            let hdr_h = BENTO_HEADER_H;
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
                                .font(font_semibold(ui.ctx(), 14.5))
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
                    let (bg, arrow_fg) = if resp.hovered() {
                        (palette.secondary_container, palette.on_secondary_container)
                    } else {
                        (palette.surface_container_high, card_fg)
                    };
                    ui.painter().circle_filled(ar.center(), 13.0, bg);
                    paint_icon(ui.painter(), icon, ar.center(), 12.0, arrow_fg);
                    if resp.clicked() {
                        header_page_delta += dir;
                    }
                }
            }

            if picks.is_empty() {
                ui.add_space(12.0);
                bento.recent_drag_velocity = None;
                bento.recent_scroll_target = None;
                bento.recent_scroll_offset = 0.0;
                bento.recent_scroll_vel = 0.0;
                ui.centered_and_justified(|ui| {
                    ui.label(
                        RichText::new(m3e_text(input.lang, M3eTextKey::NoTracksYet))
                            .font(font_regular(ui.ctx(), 13.0))
                            .color(card_muted),
                    );
                });
                return;
            }

            let carousel_top = hdr_rect.bottom() + 12.0 - RECENT_MORPH_PAD;
            let avail_w = inner.width();
            let avail_h = inner.bottom() - carousel_top;
            let caption_h = 40.0;
            let shown_count = picks.len().min(QUICK_PICKS_LIMIT);
            let (rows, tile_dim, tile_gap) =
                compute_recent_carousel_layout(avail_w, avail_h, shown_count, caption_h);
            if tile_dim <= 1.0 {
                return;
            }
            let stride = tile_dim + tile_gap;
            let num_cols = shown_count.div_ceil(rows);
            let content_w = num_cols as f32 * tile_dim + (num_cols - 1) as f32 * tile_gap;
            let max_scroll = (content_w - avail_w).max(0.0);
            let single_row_h = recent_row_height(tile_dim, caption_h);
            let total_rows_h = single_row_h * rows as f32 + (rows - 1) as f32 * RECENT_ROW_GAP;
            let carousel_rect = Rect::from_min_size(
                pos2(inner.left(), carousel_top),
                vec2(avail_w, total_rows_h),
            );
            let _ = ui.allocate_rect(carousel_rect, Sense::hover());

            if header_page_delta.abs() > 0.5 && max_scroll > 1.0 {
                bento.page_recent_carousel(header_page_delta * stride, max_scroll);
            }

            if !bento.edit_mode && max_scroll > 1.0 {
                let drag_resp = ui.interact(
                    carousel_rect,
                    ui.id().with("m3e_recent_carousel_drag"),
                    Sense::drag(),
                );
                if drag_resp.dragged_by(egui::PointerButton::Primary) {
                    bento.drag_recent_carousel(drag_resp.drag_delta().x, dt, avail_w, max_scroll);
                } else {
                    let released = drag_resp.drag_stopped_by(egui::PointerButton::Primary)
                        && ui.input(|i| i.unstable_dt <= 0.10);
                    bento.finish_recent_carousel_drag(released);
                    if ui.rect_contains_pointer(carousel_rect) {
                        let delta = ui.ctx().input_mut(take_recent_carousel_wheel);
                        if delta != 0.0 {
                            bento.wheel_recent_carousel(delta, stride, avail_w, max_scroll);
                        }
                    }
                }
            } else {
                bento.finish_recent_carousel_drag(false);
                bento.recent_scroll_vel = 0.0;
            }

            if bento.step_recent_carousel(dt, max_scroll) {
                out.needs_repaint = true;
                ui.ctx().request_repaint();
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
                        let (col_idx, row_idx) = (i / rows, i % rows);
                        let tile_x = carousel_rect.left() - offset_x + (col_idx as f32) * stride;
                        let tile_y = recent_tile_top(carousel_rect, row_idx, single_row_h);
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
                            .on_hover_ui(|ui| {
                                ui.set_max_width(ui.spacing().tooltip_width);
                                ui.label(format!("{} — {}", track.title, track.artist));
                            });
                        let hovered = resp.hovered();
                        if bento.recent_tiles[i].step(hovered, config.motion_preset, dt) {
                            out.needs_repaint = true;
                        }
                        if resp.clicked() {
                            out.view_actions.set_queue_and_play = Some((picks.to_vec(), i));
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

pub(super) fn up_next_card_visible(config: &M3eConfig) -> bool {
    config.bento_widgets.iter().any(|widget| widget.id == WIDGET_UP_NEXT && widget.visible)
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
    let safe_role = if input.is_dark && role.is_accent_container() {
        BentoSurfaceRole::SurfaceContainer
    } else {
        role
    };
    let (surface, _, _) = safe_role.resolve(palette);
    let flash = if !input.is_dark || bento.up_next_is_held() || bento.up_next_trace_progress >= 1.0 {
        0.0
    } else {
        bento.up_next_flash.value.clamp(0.0, 1.0)
    };
    let card_fill = mix_rgb(surface, palette.secondary_container, flash * 0.12);
    ui.painter().rect_filled(card_rect, card_r, card_fill);

    let radius = f32::from(card_r.nw);
    let pad_x = optical_safe_pad_x(radius);
    let pad_y = optical_safe_pad_y(radius);
    const LIST_HEADER_GAP: f32 = 10.0;
    let inner = Rect::from_min_max(
        pos2(card_rect.left() + pad_x, card_rect.top() + pad_y.max(14.0)),
        pos2(card_rect.right() - pad_x, card_rect.bottom() - pad_y.max(12.0)),
    );
    ui.scope_builder(
        UiBuilder::new().id_salt("m3e_v8_queue_inner").max_rect(inner),
        |ui| {
            let clip_rect = Rect::from_min_max(
                pos2(inner.left(), inner.top()),
                pos2((inner.right() + QUEUE_SCROLLBAR_GUTTER).min(card_rect.right() - 2.0), inner.bottom()),
            );
            ui.set_clip_rect(clip_rect.intersect(ui.clip_rect()));
            ui.spacing_mut().item_spacing.y = 0.0;

            let up_next_base = m3e_text(input.lang, M3eTextKey::WidgetUpNext);
            let liked_base = m3e_text(input.lang, M3eTextKey::LikedTab);
            let seg_w = ((inner.width() - 2.0) * 0.5).max(32.0);
            let seg_text_budget = (seg_w - 18.0).max(16.0);
            let tab_font = font_medium(ui.ctx(), 12.5);
            let up_next_full = bento.up_next_label.counted(
                ui, up_next_base, input.audio.queue.len(), tab_font.clone(), palette.on_surface,
            );
            let liked_full = bento.liked_label.counted(
                ui, liked_base, input.liked_tracks.len(), tab_font, palette.on_surface,
            );
            let fits_counts = up_next_full.size().x <= seg_text_budget
                && liked_full.size().x <= seg_text_budget;
            let up_next_label = if fits_counts {
                up_next_full.job.text.as_str()
            } else {
                up_next_base
            };
            let liked_label = if fits_counts {
                liked_full.job.text.as_str()
            } else {
                liked_base
            };
            let opts = [
                (QueueTab::UpNext, up_next_label),
                (QueueTab::Liked, liked_label),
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

            ui.add_space(LIST_HEADER_GAP);

            let fade = QueueScrollFade::new(card_fill, card_r);
            match bento.queue_tab {
                QueueTab::UpNext => render_up_next_list(ui, input, fade, out),
                QueueTab::Liked => render_liked_list(ui, input, fade, out),
            }
        },
    );
}

fn queue_charge_eased(charge: f32) -> f32 {
    1.0 - (1.0 - charge).powf(1.5)
}

/// Arc-length parameterization of the clockwise inset rounded rectangle.
struct QueuePerimeter {
    rect: Rect,
    radius: f32,
    horizontal: f32,
    vertical: f32,
    total: f32,
    wave_count: f32,
    samples: f32,
}

impl QueuePerimeter {
    fn new(rect: Rect, rounding: CornerRadius) -> Option<Self> {
        const WAVY_WAVELENGTH_PX: f32 = 40.0;
        let rect = rect.shrink(1.5);
        if !rect.is_positive() {
            return None;
        }
        let radius = (f32::from(rounding.nw) - 1.5)
            .clamp(0.0, rect.width().min(rect.height()) * 0.5);
        let horizontal = rect.width() - 2.0 * radius;
        let vertical = rect.height() - 2.0 * radius;
        let total = 2.0 * (horizontal + vertical) + TAU * radius;
        Some(Self {
            rect,
            radius,
            horizontal,
            vertical,
            total,
            wave_count: (total / WAVY_WAVELENGTH_PX).round().max(8.0),
            samples: 180.0_f32.max((total / 5.0).ceil()),
        })
    }

    fn sample_wavy(&self, u: f32, wave_amp: f32, wave_phase: f32, radial_offset: f32) -> Pos2 {
        let u = u.rem_euclid(1.0);
        let (base, tangent) = self.sample_base(u);
        let normal = vec2(tangent.y, -tangent.x);
        let wave = wave_amp * (u * self.wave_count * TAU - wave_phase).sin();
        base + normal * (wave + radial_offset)
    }

    fn sample_base(&self, u: f32) -> (Pos2, Vec2) {
        let r = self.radius;
        let arc_len = r * FRAC_PI_2;
        let mut distance = (u * self.total - 0.5 * self.horizontal).rem_euclid(self.total);
        let corners = [
            (self.rect.right_top() + vec2(-r, r), -FRAC_PI_2, Vec2::X, self.vertical),
            (self.rect.right_bottom() + vec2(-r, -r), 0.0, Vec2::Y, self.horizontal),
            (self.rect.left_bottom() + vec2(r, -r), FRAC_PI_2, -Vec2::X, self.vertical),
            (self.rect.left_top() + vec2(r, r), 2.0 * FRAC_PI_2, -Vec2::Y, self.horizontal),
        ];
        for (center, start_angle, side_normal, side_len) in corners {
            if distance < arc_len {
                let normal = Vec2::angled(start_angle + distance / r);
                return (center + normal * r, vec2(-normal.y, normal.x));
            }
            distance -= arc_len;
            let tangent = vec2(-side_normal.y, side_normal.x);
            if distance <= side_len {
                return (center + side_normal * r + tangent * distance, tangent);
            }
            distance -= side_len;
        }
        // The lap endpoint can round above the last segment by a fraction of a pixel.
        (pos2(self.rect.right() - r, self.rect.top()), Vec2::X)
    }

    fn arc(&self, tail: f32, head: f32, sample: impl Fn(f32) -> Pos2) -> Vec<Pos2> {
        let first = (tail * self.samples).floor() as i32 + 1;
        let end = (head * self.samples).ceil() as i32;
        std::iter::once(sample(tail))
            .chain((first..end).map(|i| sample(i as f32 / self.samples)))
            .chain(std::iter::once(sample(head)))
            .collect()
    }

    fn corner_phases(&self) -> [f32; 4] {
        let arc_len = self.radius * FRAC_PI_2;
        let first = (self.horizontal + arc_len) * 0.5;
        let next = first + arc_len + self.vertical;
        let opposite = next + arc_len + self.horizontal;
        [first, next, opposite, opposite + arc_len + self.vertical].map(|d| d / self.total)
    }

    fn ring(&self, sample: impl Fn(f32) -> Pos2) -> Vec<Pos2> {
        (0..self.samples as usize).map(|i| sample(i as f32 / self.samples)).collect()
    }
}

fn rounded_queue_arc(points: Vec<Pos2>, stroke: Stroke) -> Shape {
    let first = points[0];
    let last = points[points.len() - 1];
    Shape::Vec(vec![
        Shape::line(points, stroke),
        Shape::circle_filled(first, stroke.width * 0.5, stroke.color),
        Shape::circle_filled(last, stroke.width * 0.5, stroke.color),
    ])
}

const QUEUE_SNAP_SECS: f32 = 0.36;
const QUEUE_ECHO_DELAY: f32 = 0.06;
const QUEUE_ECHO_SECS: f32 = 0.42;
const QUEUE_BURST_SECS: f32 = QUEUE_ECHO_DELAY + QUEUE_ECHO_SECS;

fn paint_queue_trace_burst(
    painter: &egui::Painter,
    path: &QueuePerimeter,
    bento: &BentoState,
    palette: &M3ePalette,
) {
    const SHARD_COUNT: u16 = 12;
    let charge = bento.up_next_burst_charge;
    let t = bento.up_next_burst_progress;
    let age = t * QUEUE_BURST_SECS;
    let remaining = 1.0 - t;
    let b = 1.0 - remaining.powi(3);
    let fade = remaining.powf(1.25);
    let phase = bento.up_next_wave_phase;
    let drift = (18.0 + 22.0 * charge) * b / path.total;
    let shard_color = mix_rgb(palette.primary, palette.tertiary, 0.80 * charge);
    let core = Stroke::new((2.6 + 3.6 * charge) * (1.0 - 0.55 * b), unorm_tint(shard_color, fade));
    let halo = Stroke::new(
        core.width + 3.5,
        unorm_tint(palette.primary_container, 0.35 * fade),
    );

    for i in 0..SHARD_COUNT {
        let long = i % 2 == 0;
        let center = bento.up_next_orbit_phase + f32::from(i) / f32::from(SHARD_COUNT) + drift;
        let reach = if long { 20.0 } else { 13.0 };
        let span = (0.86 - 0.64 * b) * if long { 1.10 } else { 0.72 } / f32::from(SHARD_COUNT);
        let radial = (4.0 + reach * charge) * b;
        let points = path.arc(center - span * 0.5, center + span * 0.5, |u| {
            path.sample_wavy(u, 3.4 * charge * (1.0 - b), phase, radial)
        });
        painter.add(Shape::Vec(vec![
            rounded_queue_arc(points.clone(), halo),
            rounded_queue_arc(points, core),
        ]));
    }
    let accent = Stroke::new(1.8 + charge, unorm_tint(palette.tertiary, fade));
    for corner in path.corner_phases() {
        let (_, tangent) = path.sample_base(corner);
        let normal = vec2(tangent.y, -tangent.x);
        let anchor = path.sample_wavy(corner, 0.0, 0.0, (5.0 + 17.0 * charge) * b);
        let wing = (4.0 + 4.0 * charge) * (1.0 - 0.42 * b);
        painter.add(rounded_queue_arc(
            vec![anchor - tangent * wing - normal * 3.0, anchor, anchor + tangent * wing - normal * 3.0],
            accent,
        ));
    }

    for (delay, duration, reach, width, ripple, color) in [
        (0.0, QUEUE_SNAP_SECS, 28.0, 1.8, 0.0, palette.tertiary),
        (QUEUE_ECHO_DELAY, QUEUE_ECHO_SECS, 16.0, 3.2, 2.0, palette.primary_container),
    ] {
        let band_t = (age - delay) / duration;
        if !(0.0..1.0).contains(&band_t) {
            continue;
        }
        let remaining = 1.0 - band_t;
        let expansion = 1.0 - remaining.powi(3);
        let offset = reach * charge * expansion;
        let amplitude = ripple * charge * (1.0 - expansion);
        painter.add(Shape::closed_line(
            path.ring(|u| path.sample_wavy(u, amplitude, phase + std::f32::consts::PI, offset)),
            Stroke::new(width * remaining.powf(1.25), color),
        ));
    }
}

/// Uses one perimeter for the chasing arc, closed wave and releasing shards.
fn paint_rounded_rect_perimeter_trace(
    painter: &egui::Painter,
    rect: Rect,
    rounding: CornerRadius,
    bento: &BentoState,
    palette: &M3ePalette,
) {
    let p = bento.up_next_trace_progress;
    let alpha = bento.up_next_trace_alpha.value;
    if !bento.up_next_trace_active || p <= 0.0 || alpha <= 0.001 {
        return;
    }
    let Some(path) = QueuePerimeter::new(rect, rounding) else { return };
    if bento.up_next_burst_charge > 0.0 {
        paint_queue_trace_burst(painter, &path, bento, palette);
        return;
    }

    let orbit = bento.up_next_orbit_phase;
    let charge_eased = if p < 1.0 { 0.0 } else { queue_charge_eased(bento.up_next_charge) };
    let core_width = 2.6 + 3.6 * charge_eased;
    let halo = Stroke::new(
        core_width + 3.5 + 3.0 * charge_eased,
        unorm_tint(palette.primary_container, alpha * (0.30 + 0.28 * charge_eased)),
    );
    let core_color = mix_rgb(palette.primary, palette.tertiary, 0.72 * charge_eased);
    let core = Stroke::new(core_width, unorm_tint(core_color, alpha));
    let crest = Stroke::new(core_width + 0.6, unorm_tint(palette.tertiary, alpha));
    let sample = |u| path.sample_wavy(u, 3.4 * charge_eased, bento.up_next_wave_phase, 0.0);

    if p < 1.0 {
        let coverage = 1.0 - (1.0 - p).powi(3);
        let head = orbit + coverage;
        let arc = path.arc(orbit, head, sample);
        painter.add(Shape::line(arc.clone(), halo));
        painter.add(Shape::line(arc, core));
        painter.add(Shape::line(path.arc(orbit.max(head - 0.24), head, sample), crest));
    } else {
        let ring = path.ring(sample);
        painter.add(Shape::closed_line(ring.clone(), halo));
        painter.add(Shape::closed_line(ring, core));
        let half_span = if charge_eased > 0.0 { 0.11 } else { 0.13 };
        painter.add(Shape::line(path.arc(orbit - half_span, orbit + half_span, sample), crest));
    }
}

fn render_up_next_list(
    ui: &mut Ui,
    input: &mut BentoRenderInput<'_>,
    fade: QueueScrollFade,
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

    let window_active = input.window_visible_unminimized;
    let list_rect = ui.available_rect_before_wrap();
    let expanded = Rect::from_min_max(
        list_rect.min,
        pos2(list_rect.right() + QUEUE_SCROLLBAR_GUTTER, list_rect.bottom()),
    );
    ui.scope_builder(
        UiBuilder::new().id_salt("bento_up_next_area").max_rect(expanded),
        |ui| {
            queue_scroll_area(ui, "bento_up_next_scroll", fade, QUEUE_LIST_TOP_PAD, true, |ui, row_w| {
                let count = input.audio.queue.len();
                for (idx, track) in input.audio.queue.iter().enumerate() {
                    let is_active = input.audio.queue_index == Some(idx);
                    let (row_rect, _) = ui.allocate_exact_size(vec2(row_w, QUEUE_ROW_H), Sense::hover());
                    if !ui.is_rect_visible(row_rect) {
                        continue;
                    }

                    let (row_resp, remove_resp) =
                        queue_row_responses(ui, row_rect, ui.id().with(("bento_queue_row", idx)), is_active, true);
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
                    if remove_resp.as_ref().is_some_and(Response::clicked) {
                        out.view_actions.remove_queue_index = Some(idx);
                    }

                    let row_hovered = row_resp.hovered()
                        || menu_active
                        || remove_resp.as_ref().is_some_and(Response::hovered);
                    let _ = paint_queue_track_row(
                        ui,
                        row_rect,
                        track,
                        is_active,
                        row_hovered,
                        queue_row_rounding(idx, count, is_active),
                        remove_resp.as_ref(),
                        input.audio.is_playing,
                        window_active,
                        false,
                        1.0,
                        input.artwork,
                        palette,
                        ui.id().with(("bento_queue_txt", idx)),
                    );
                }
            });
        },
    );
}

fn render_liked_list(
    ui: &mut Ui,
    input: &mut BentoRenderInput<'_>,
    fade: QueueScrollFade,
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

    let window_active = input.window_visible_unminimized;
    let liked_slice = &input.liked_tracks[..input.liked_tracks.len().min(120)];
    let list_rect = ui.available_rect_before_wrap();
    let expanded = Rect::from_min_max(
        list_rect.min,
        pos2(list_rect.right() + QUEUE_SCROLLBAR_GUTTER, list_rect.bottom()),
    );
    ui.scope_builder(
        UiBuilder::new().id_salt("bento_liked_area").max_rect(expanded),
        |ui| {
            queue_scroll_area(ui, "bento_liked_scroll", fade, QUEUE_LIST_TOP_PAD, true, |ui, row_w| {
                let count = liked_slice.len();
                for (idx, track) in liked_slice.iter().enumerate() {
                    let is_active = input.audio.active_track.as_ref().is_some_and(|t| t.id == track.id);
                    let (row_rect, _) = ui.allocate_exact_size(vec2(row_w, QUEUE_ROW_H), Sense::hover());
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
                    let _ = paint_queue_track_row(
                        ui,
                        row_rect,
                        track,
                        is_active,
                        row_resp.hovered() || menu_active,
                        queue_row_rounding(idx, count, is_active),
                        None,
                        input.audio.is_playing,
                        window_active,
                        false,
                        1.0,
                        input.artwork,
                        palette,
                        ui.id().with(("bento_liked_txt", idx)),
                    );
                }
            });
        },
    );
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

const HEATMAP_FIXED_CELL_PX: f32 = 16.0;
const HEATMAP_FIXED_GAP_PX: f32 = 4.0;
const HEATMAP_FIXED_RADIUS: u8 = 4;
const HEATMAP_MIN_ROWS: u8 = 3;
const HEATMAP_DAYS_PER_WEEK: usize = 7;
const HEATMAP_STRIDE: f32 = HEATMAP_FIXED_CELL_PX + HEATMAP_FIXED_GAP_PX;
const HEATMAP_GRID_H: f32 = HEATMAP_DAYS_PER_WEEK as f32 * HEATMAP_STRIDE - HEATMAP_FIXED_GAP_PX;
const HEATMAP_HEADER_GAP: f32 = 8.0;
const HEATMAP_MIN_CONTENT_H: f32 = 155.0;

fn heatmap_min_canvas_height(canvas_w: f32, card_r: CornerRadius) -> f32 {
    let gutter = responsive_gutter(canvas_w);
    let rows = f32::from(HEATMAP_MIN_ROWS);
    let card_h = HEATMAP_MIN_CONTENT_H + BENTO_HEADER_H + HEATMAP_HEADER_GAP
        + 2.0 * optical_safe_pad_y(f32::from(card_r.nw));
    // Invert the grid's height calculation for a minimum-span heatmap.
    ((card_h - (rows - 1.0) * gutter) / rows * f32::from(BENTO_ROWS)
        + gutter * f32::from(BENTO_ROWS - 1))
    .ceil()
}

fn heatmap_grid(avail_rect: Rect) -> (Rect, usize) {
    let weeks = ((avail_rect.width() + HEATMAP_FIXED_GAP_PX) / HEATMAP_STRIDE).floor() as usize;
    let weeks = weeks.clamp(4, 52);
    let width = weeks as f32 * HEATMAP_STRIDE - HEATMAP_FIXED_GAP_PX;
    let grid = Rect::from_center_size(avail_rect.center(), vec2(width, HEATMAP_GRID_H));
    (grid, weeks)
}

fn heatmap_cells(grid: Rect, weeks: usize) -> impl Iterator<Item = Rect> {
    (0..weeks * HEATMAP_DAYS_PER_WEEK).map(move |index| {
        // Column-major: one column per week, Monday at the top row.
        let col = index / HEATMAP_DAYS_PER_WEEK;
        let row = index % HEATMAP_DAYS_PER_WEEK;
        Rect::from_min_size(
            grid.min + vec2(col as f32 * HEATMAP_STRIDE, row as f32 * HEATMAP_STRIDE),
            Vec2::splat(HEATMAP_FIXED_CELL_PX),
        )
    })
}

fn heatmap_first_day(today: i64, weeks: usize) -> i64 {
    // 1970-01-01 was a Thursday. Anchor the final column to this week's Monday.
    let weekday = (today + 3).rem_euclid(HEATMAP_DAYS_PER_WEEK as i64);
    today - weekday - ((weeks - 1) * HEATMAP_DAYS_PER_WEEK) as i64
}

fn paint_heatmap_header(
    ui: &mut Ui,
    width: f32,
    edit_inset: f32,
    lang: AppLanguage,
    streak_days: u32,
    card_fg: Color32,
    palette: &M3ePalette,
) {
    let available = (width - edit_inset).max(0.0);
    let badge = match lang {
        AppLanguage::Vi if available < 180.0 => format!("{streak_days} ngày"),
        AppLanguage::Vi => format!("{streak_days} ngày liên tiếp"),
        AppLanguage::En => format!("{streak_days}d streak"),
    };
    let badge_g = ui.painter().layout_no_wrap(
        badge,
        font_mono_bold(ui.ctx(), 10.5),
        palette.on_primary_container,
    );
    let pill_h = badge_g.size().y + 4.0;
    let badge_w = badge_g.size().x + 12.0;
    let pill_w = if available >= badge_w + 56.0 { badge_w } else { 0.0 };
    let avail_title_w = (available - pill_w - 8.0).max(0.0);
    let (header, _) = ui.allocate_exact_size(vec2(width, BENTO_HEADER_H), Sense::hover());
    let title_rect =
        Rect::from_min_size(header.min, vec2(avail_title_w.min(width), header.height()));
    let title = if avail_title_w < 120.0 {
        match lang {
            AppLanguage::Vi => "Hoạt động",
            AppLanguage::En => "Activity",
        }
    } else {
        m3e_text(lang, M3eTextKey::WidgetHeatmap)
    };
    let mut title_ui = ui.new_child(
        UiBuilder::new()
            .id_salt("heatmap_title")
            .max_rect(title_rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    title_ui.set_clip_rect(title_rect.intersect(ui.clip_rect()));
    title_ui.add(
        egui::Label::new(
            RichText::new(title)
                .font(font_semibold(ui.ctx(), 14.5))
                .color(card_fg),
        )
        .truncate()
        .selectable(false),
    );

    if pill_w > 0.0 {
        let pill_rect = Rect::from_center_size(
            pos2(
                header.right() - edit_inset - pill_w * 0.5,
                header.center().y,
            ),
            vec2(pill_w, pill_h),
        );
        let painter = ui.painter().with_clip_rect(pill_rect);
        painter.rect_filled(pill_rect, pill_h * 0.5, palette.primary_container);
        painter.galley(
            pill_rect.center() - badge_g.size() * 0.5,
            badge_g,
            palette.on_primary_container,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn render_heatmap_widget(
    ui: &mut Ui,
    card_rect: Rect,
    config: &M3eConfig,
    edit_mode: bool,
    decor_morph: Option<(u64, f32)>,
    input: &BentoRenderInput<'_>,
    card_r: CornerRadius,
    role: BentoSurfaceRole,
) {
    let palette = input.palette;
    let (card_fill, card_fg, _) = role.resolve(palette);
    ui.painter().rect_filled(card_rect, card_r, card_fill);
    if config.block_decor_level != M3eBlockDecorLevel::Off {
        paint_seeded_block_decor(
            ui.painter(),
            card_rect,
            card_r,
            config.block_decor_level,
            WIDGET_HEATMAP,
            decor_morph.map(|(ps, _)| ps),
            config.block_decor_seed,
            decor_morph.map_or(1.0, |(_, t)| t),
            card_fg,
            0.08,
            input.is_dark,
        );
    }
    let radius = f32::from(card_r.nw);
    let inner = card_rect.shrink2(vec2(optical_safe_pad_x(radius), optical_safe_pad_y(radius)));
    let edit_inset = if edit_mode { 26.0 } else { 0.0 };

    ui.scope_builder(
        UiBuilder::new().id_salt("m3e_v8_heatmap_inner").max_rect(inner),
        |ui| {
            ui.set_clip_rect(inner.intersect(ui.clip_rect()));
            paint_heatmap_header(
                ui,
                inner.width(),
                edit_inset,
                input.lang,
                input.listening_stats.active_streak_days,
                card_fg,
                palette,
            );
            let avail_rect = Rect::from_min_max(
                inner.min + vec2(0.0, BENTO_HEADER_H + HEATMAP_HEADER_GAP),
                inner.max,
            );
            let (grid, weeks) = heatmap_grid(avail_rect);
            let grid_clip = avail_rect.intersect(ui.clip_rect());
            if !avail_rect.contains_rect(grid) || !grid_clip.is_positive() {
                return;
            }
            ui.set_clip_rect(grid_clip);

            let empty = mix_rgb(card_fill, card_fg, 0.14);
            let mid_accent = if contrast_ratio(palette.secondary, card_fill) >= 2.2 {
                palette.secondary
            } else {
                palette.primary
            };
            let high_accent = if contrast_ratio(palette.tertiary, card_fill) >= 2.2 {
                palette.tertiary
            } else {
                palette.primary
            };

            let stats_by_date: HashMap<_, _> = input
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

            let (year, month, day) = parse_ymd(&input.listening_stats.today_ymd)
                .unwrap_or_else(|| {
                    let now = local_now();
                    (now.year, now.month, now.day)
                });
            let today = days_from_civil(year, month, day);
            let first_day = heatmap_first_day(today, weeks);
            let corner_radius = CornerRadius::same(HEATMAP_FIXED_RADIUS);
            for (index, cell_rect) in heatmap_cells(grid, weeks).enumerate() {
                if !ui.is_rect_visible(cell_rect) {
                    continue;
                }
                let day = first_day + index as i64;
                if day > today {
                    ui.painter().rect_filled(cell_rect, corner_radius, empty);
                    continue;
                }
                let (year, month, day) = civil_from_days(day);
                let ymd = format_ymd(year, month, day);
                let stat = stats_by_date.get(ymd.as_str());
                let secs = stat.map_or(0, |s| s.play_seconds);
                let tracks = stat.map_or(0, |s| s.tracks_played);
                let ratio = secs as f32 / max_secs as f32;
                let fill = if secs == 0 {
                    empty
                } else if ratio <= 0.25 {
                    mix_rgb(empty, mid_accent, 0.36)
                } else if ratio <= 0.55 {
                    mix_rgb(empty, mid_accent, 0.68)
                } else if ratio <= 0.80 {
                    mix_rgb(mid_accent, high_accent, 0.55)
                } else {
                    high_accent
                };

                let resp = ui.interact(
                    cell_rect,
                    ui.id().with(("bento_heatmap_cell", index)),
                    Sense::hover(),
                );
                let cell_fill = if resp.hovered() {
                    mix_rgb(fill, palette.on_surface, 0.14)
                } else {
                    fill
                };
                ui.painter().rect_filled(cell_rect, corner_radius, cell_fill);
                let mins = secs / 60;
                let tip = match input.lang {
                    AppLanguage::Vi => format!("{ymd} · {mins} phút · {tracks} bài"),
                    AppLanguage::En => format!("{ymd} · {mins} min · {tracks} tracks"),
                };
                resp.on_hover_text(tip);
            }
        },
    );
}

/// Computes 4 harmonious stepped tonal fills `(tile_bg, tile_fg, watermark_back, watermark_front)`
/// within the active primary hue family, differentiating adjacent tiles via clear
/// Lightness + Chroma steps rather than opposing hues.
pub(crate) fn stats_tile_tones(
    palette: &M3ePalette,
    _is_dark: bool,
) -> [(Color32, Color32); 4] {
    let pick_fg = |bg: Color32, preferred: Color32| {
        [preferred, palette.on_surface, Color32::WHITE, Color32::BLACK]
            .into_iter()
            .find(|&ink| contrast_ratio(ink, bg) >= 4.5)
            .unwrap_or(preferred)
    };
    let last_7d_bg = mix_rgb(palette.surface_container_high, palette.primary_container, 0.45);
    [
        (
            palette.primary_container,
            pick_fg(palette.primary_container, palette.on_primary_container),
        ),
        (last_7d_bg, pick_fg(last_7d_bg, palette.on_surface)),
        (
            palette.surface_container_high,
            pick_fg(palette.surface_container_high, palette.on_surface),
        ),
        (
            palette.surface_container_highest,
            pick_fg(palette.surface_container_highest, palette.on_surface),
        ),
    ]
}

fn single_line_job(text: &str, font: FontId, color: Color32, width: f32) -> LayoutJob {
    let mut job = LayoutJob::simple(text.into(), font, color, width);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job
}

fn stats_tile_labels(lang: AppLanguage, inner_width: f32) -> [&'static str; 4] {
    if inner_width < 112.0 {
        return match lang {
            AppLanguage::En => ["Today", "7d", "Streak", "Tracks"],
            AppLanguage::Vi => ["Nay", "7 ngày", "Chuỗi", "Bài"],
        };
    }
    [
        M3eTextKey::StatToday,
        M3eTextKey::StatLast7Days,
        M3eTextKey::StatStreak,
        M3eTextKey::StatTotalTracks,
    ]
    .map(|key| m3e_text(lang, key))
}

/// Picks a subtle tonal backdrop decor fill that stays visually crisp while strictly
/// preserving `>= 4.5:1` contrast under `tile_fg`.
#[cfg(test)]
fn stats_tile_decor_fill(tile_bg: Color32, tile_fg: Color32, is_dark: bool) -> Color32 {
    super::decor_system::stats_tile_decor_fill(tile_bg, tile_fg, is_dark)
}

#[cfg(test)]
const STATS_DECOR_SHAPES: [(StatsDecorKind, M3eShapeKind); 4] = [
    (StatsDecorKind::Today, M3eShapeKind::Flower),
    (StatsDecorKind::Week, M3eShapeKind::ClamShell),
    (StatsDecorKind::Streak, M3eShapeKind::Arch),
    (StatsDecorKind::Tracks, M3eShapeKind::Heart),
];

/// Paints the expressive backdrop through the tile's rounded clip with a 1px AA fringe.
#[cfg(test)]
fn paint_stats_tile_organic_decor(
    painter: &egui::Painter,
    tile_rect: Rect,
    tile_r: CornerRadius,
    stat: StatsDecorKind,
    tile_colors: [Color32; 2],
    is_dark: bool,
) {
    paint_stats_tile_decor_morphed(
        painter,
        tile_rect,
        tile_r,
        stat,
        tile_colors,
        is_dark,
        bong::config::BlockDecorMode::Default,
        None,
        0,
        1.0,
    );
}

fn stats_grid_dims(layout_rect: Rect, card_r: CornerRadius) -> (usize, usize) {
    let radius = f32::from(card_r.nw);
    let inner = layout_rect.shrink2(vec2(optical_safe_pad_x(radius), optical_safe_pad_y(radius)));
    let avail_w = inner.width().max(1.0);
    let avail_h = (inner.height() - BENTO_HEADER_H - 6.0).max(1.0);
    if (avail_w >= 420.0 && avail_h < 150.0) || avail_w / avail_h >= 2.8 {
        (4_usize, 1_usize)
    } else if avail_h / avail_w >= 1.5 || (avail_w < 126.0 && avail_h >= 136.0) {
        (1_usize, 4_usize)
    } else {
        (2_usize, 2_usize)
    }
}

#[allow(clippy::too_many_arguments)]
fn render_stats_widget(
    ui: &mut Ui,
    card_rect: Rect,
    config: &M3eConfig,
    edit_mode: bool,
    decor_morph: Option<(u64, f32)>,
    input: &BentoRenderInput<'_>,
    card_r: CornerRadius,
    role: BentoSurfaceRole,
) {
    let palette = input.palette;
    let safe_role = if input.is_dark
        && (role.is_accent_container() || role == BentoSurfaceRole::SurfaceContainerHighest)
    {
        BentoSurfaceRole::SurfaceContainerLow
    } else {
        role
    };
    let (card_fill, card_fg, _) = safe_role.resolve(palette);
    ui.painter().rect_filled(card_rect, card_r, card_fill);
    let radius = f32::from(card_r.nw);
    let inner = card_rect.shrink2(vec2(optical_safe_pad_x(radius), optical_safe_pad_y(radius)));
    let tile_r = super::controls::concentric_tile_corner_radius(radius, optical_safe_pad_y(radius));
    let edit_inset = if edit_mode { 26.0 } else { 0.0 };
    let tones = stats_tile_tones(palette, input.is_dark);

    ui.scope_builder(
        UiBuilder::new().id_salt("m3e_v8_stats_inner").max_rect(inner),
        |ui| {
            ui.set_clip_rect(inner.intersect(ui.clip_rect()));
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.allocate_ui_with_layout(
                vec2((inner.width() - edit_inset).max(60.0), BENTO_HEADER_H),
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
                (StatsDecorKind::Today, today_parts),
                (StatsDecorKind::Week, last7_parts),
                (StatsDecorKind::Streak, vec![(streak_num, streak_unit)]),
                (StatsDecorKind::Tracks, vec![(stats.total_tracks.to_string(), total_unit)]),
            ];

            let avail_w = ui.available_width();
            let avail_h = ui.available_height();
            if avail_w < 48.0 || avail_h < 30.0 {
                return;
            }
            let (cols, rows) = stats_grid_dims(card_rect, card_r);
            let gap = 8.0_f32;
            let tile_w = (avail_w - gap * (cols as f32 - 1.0)) / cols as f32;
            let tile_h = (avail_h - gap * (rows as f32 - 1.0)) / rows as f32;
            let tile_radius = f32::from(tile_r.nw);
            let pad_x = (tile_radius * 0.68).max(14.0);
            let pad_y = optical_safe_pad_y(tile_radius);
            let text_budget_h = tile_h - pad_y * 2.0;
            let text_w = tile_w - pad_x * 2.0;
            if text_w <= 0.0 || text_budget_h <= 0.0 {
                return;
            }
            let label_w = text_w;
            let labels = stats_tile_labels(input.lang, label_w);
            let label_size = (text_budget_h * 0.24).clamp(8.5, 12.5);
            let val_size = if tile_h >= 62.0 {
                (text_budget_h * 0.56).clamp(26.0, 38.0)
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
                        let (shape, parts) = &items[idx];
                        let (tile_bg, tile_fg) = tones[idx];
                        let (tile_rect, _) =
                            ui.allocate_exact_size(vec2(tile_w, tile_h), Sense::hover());
                        if !ui.is_rect_visible(tile_rect) {
                            continue;
                        }
                        ui.painter().rect_filled(tile_rect, tile_r, tile_bg);
                        let text_rect = tile_rect.shrink2(vec2(pad_x, pad_y));
                        let clipped = ui.painter().with_clip_rect(text_rect.intersect(ui.clip_rect()));
                        let lbl_g = clipped.layout_job(single_line_job(
                            labels[idx],
                            font_medium(ui.ctx(), label_size),
                            tile_fg,
                            label_w,
                        ));
                        let build_pair_galleys = |sz: f32| -> (Vec<(egui::Galley, egui::Galley)>, f32, f32) {
                            let unit_sz = (sz * 0.35).clamp(8.5, 13.5);
                            let mut total_w = 0.0_f32;
                            let mut max_h = 0.0_f32;
                            let mut galleys = Vec::with_capacity(parts.len());
                            for (pi, (num, unit)) in parts.iter().enumerate() {
                                let ng = ui.painter().layout_no_wrap(
                                    num.clone(),
                                    font_display_round(ui.ctx(), sz),
                                    tile_fg,
                                );
                                let ug = ui.painter().layout_no_wrap(
                                    (*unit).to_string(),
                                    font_medium(ui.ctx(), unit_sz),
                                    tile_fg,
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
                        if config.block_decor_level != M3eBlockDecorLevel::Off {
                            paint_stats_tile_decor_morphed(
                                ui.painter(),
                                tile_rect,
                                tile_r,
                                *shape,
                                [tile_bg, tile_fg],
                                input.is_dark,
                                config.block_decor_mode,
                                decor_morph.map(|(ps, _)| ps),
                                config.block_decor_seed,
                                decor_morph.map_or(1.0, |(_, t)| t),
                            );
                        }
                        let total_txt_h = (lbl_g.size().y + 1.0 + val_h).min(text_budget_h);
                        let content_top = text_rect.top();
                        let content_center_y = content_top + text_budget_h * 0.5;
                        let start_y = (content_center_y - total_txt_h * 0.5).max(content_top);
                        let val_y = start_y + (total_txt_h - val_h);
                        clipped.galley(pos2(text_rect.left(), start_y), lbl_g, tile_fg);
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
                            clipped.galley(pos2(cur_x, val_y), std::sync::Arc::new(ng), tile_fg);
                            cur_x += nw + 2.0;
                            clipped.galley(pos2(cur_x, unit_y), std::sync::Arc::new(ug), tile_fg);
                            cur_x += uw;
                        }
                    }
                });
            }
        },
    );
}

fn format_clock_date(now: bong::db::LocalDateTime, lang: AppLanguage) -> String {
    match lang {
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
    }
}

fn paint_dashed_guide_rect(painter: &egui::Painter, rect: Rect, color: Color32) {
    let stroke = Stroke::new(1.0_f32, color);
    let dash = 6.0_f32;
    let gap = 5.0_f32;
    let step = dash + gap;
    let edges = [
        (rect.left_top(), rect.right_top()),
        (rect.right_top(), rect.right_bottom()),
        (rect.right_bottom(), rect.left_bottom()),
        (rect.left_bottom(), rect.left_top()),
    ];
    for (a, b) in edges {
        let delta = b - a;
        let len = delta.length();
        if len <= 1.0 {
            continue;
        }
        let dir = delta / len;
        let mut t = 0.0_f32;
        while t < len {
            let end = (t + dash).min(len);
            painter.line_segment([a + dir * t, a + dir * end], stroke);
            t += step;
        }
    }
}

fn clock_emblem_radius(card_rect: Rect) -> f32 {
    (card_rect.size().min_elem() * 0.085).clamp(12.0, 28.0)
}

fn paint_clock_emblem(
    painter: &egui::Painter,
    anchor: Pos2,
    radius: f32,
    time: TimeOfDay,
    ink: Color32,
    align_left: bool,
) {
    use super::art_geometry::{PathSegment::Cubic, Polygon, arc, radial_wave, sample_path};
    use std::f32::consts::PI;
    use std::sync::OnceLock;

    static SUN: OnceLock<(Polygon, f32)> = OnceLock::new();
    static MOON: OnceLock<(Polygon, f32)> = OnceLock::new();
    let glyph_with_left = |points: Vec<Pos2>| {
        let left = Rect::from_points(&points).left();
        (Polygon::new(points), left)
    };
    let center_at = |left| anchor - vec2(if align_left { left * radius } else { 0.0 }, 0.0);
    let (glyph, left) = match time {
        TimeOfDay::Morning | TimeOfDay::Midday => {
            SUN.get_or_init(|| {
                let sun = radial_wave(Pos2::ZERO, 0.90, 0.10, 9, -90.0);
                let left = sun.mesh(|p| p, &[], Color32::WHITE).vertices.iter()
                    .filter(|vertex| vertex.color == Color32::WHITE)
                    .map(|vertex| vertex.pos.x)
                    .fold(f32::INFINITY, f32::min);
                (sun, left)
            })
        }
        TimeOfDay::Evening => {
            let stroke = Stroke::new(radius * 0.13, ink);
            let center = center_at(-0.92 - stroke.width * 0.5 / radius);
            let horizon = center + vec2(0.0, radius * 0.39);
            painter.add(Shape::line(
                arc(horizon - vec2(0.0, radius * 0.23), radius * 0.66, PI, PI, 24).collect(),
                stroke,
            ));
            painter.line_segment(
                [horizon - vec2(radius * 0.92, 0.0), horizon + vec2(radius * 0.92, 0.0)],
                stroke,
            );
            return;
        }
        TimeOfDay::Night => MOON.get_or_init(|| {
            glyph_with_left(sample_path(
                [0.88, 0.42],
                &[
                    Cubic([0.47, 1.18], [-0.75, 1.10], [-0.94, 0.35]),
                    Cubic([-1.13, -0.37], [-0.68, -1.00], [0.04, -1.00]),
                    Cubic([-0.42, -0.64], [-0.41, -0.08], [-0.08, 0.29]),
                    Cubic([0.14, 0.55], [0.53, 0.63], [0.88, 0.42]),
                ],
            ))
        }),
    };
    let center = center_at(*left);
    painter.add(Shape::mesh(glyph.mesh(|p| center + p.to_vec2() * radius, &[], ink)));
}

fn clock_line_pad(fill: Option<Color32>) -> Vec2 {
    if fill.is_some() { vec2(8.0, 3.0) } else { Vec2::ZERO }
}

fn paint_clock_chrome_line(
    painter: &egui::Painter,
    anchor: egui::Pos2,
    align: egui::Align2,
    galley: std::sync::Arc<egui::Galley>,
    fg: Color32,
    fill: Option<Color32>,
) -> Rect {
    let pad = clock_line_pad(fill);
    let mesh = galley.mesh_bounds;
    let (left_bearing, ink_width) = if mesh.is_positive() {
        (mesh.left(), mesh.width())
    } else {
        (0.0, galley.size().x)
    };
    let line_h = if fill.is_some() {
        galley.size().y
    } else {
        galley.size().y.max(mesh.bottom())
    };
    let rect = align.anchor_size(anchor, vec2(ink_width, line_h) + 2.0 * pad);
    if let Some(fill) = fill {
        painter.rect_filled(rect, rect.height() * 0.5, fill);
    }
    painter.galley(rect.min + pad - vec2(left_bearing, 0.0), galley, fg);
    rect
}

fn paint_clock_date(
    painter: &egui::Painter,
    header: Rect,
    date: &str,
    font_size: f32,
    inks: &clock::CardChromeInks,
) {
    if header.width() < 32.0 {
        return;
    }
    let font = font_medium(painter.ctx(), font_size);
    let text_width = header.width() - 2.0 * clock_line_pad(inks.date_pill_bg).x;
    let galley = painter.layout_job(single_line_job(date, font, inks.date_fg, text_width));
    paint_clock_chrome_line(
        painter, header.left_center(), egui::Align2::LEFT_CENTER,
        galley, inks.date_fg, inks.date_pill_bg,
    );
}

#[allow(clippy::too_many_arguments)]
fn render_clock_widget(
    ui: &mut Ui,
    card_rect: Rect,
    aspect: f32,
    config: &M3eConfig,
    edit_mode: bool,
    input: &BentoRenderInput<'_>,
    card_r: CornerRadius,
    role: BentoSurfaceRole,
) -> Option<Duration> {
    let palette = input.palette;
    let style = config.clock_style;
    let frameless = clock::is_frameless(style);
    let condensed = style == bong::config::ClockStyle::CondensedSplit;
    let landscape = clock::is_landscape_layout(aspect);
    let now = clock::ClockTime::now();
    let dt = now.date_time();
    let painter = ui.painter().with_clip_rect(card_rect.intersect(ui.clip_rect()));

    let inks = clock::paint_card_surface(&painter, card_rect, card_r, style, palette, role);
    if edit_mode {
        paint_dashed_guide_rect(&painter, card_rect.shrink(1.0), unorm_tint(palette.outline, 0.50));
    }

    let condensed_tier = condensed.then(|| clock::condensed_split_tier(card_rect));
    let show_chrome = if let Some(tier) = condensed_tier {
        tier != clock::CondensedSplitTier::CompactPicker
    } else {
        card_rect.height() >= 132.0 && card_rect.width() >= 110.0
    };
    let emblem_r = clock_emblem_radius(card_rect);
    let t = ((card_rect.size().min_elem() - 150.0) / 170.0).clamp(0.0, 1.0);
    let date_sz = egui::lerp(12.0..=15.5, t);
    let greet_sz = egui::lerp(12.5..=16.0, t);
    let face_rect = if let Some(tier) = condensed_tier {
        match tier {
            clock::CondensedSplitTier::CompactPicker => {
                card_rect.shrink2(card_rect.size() * 0.06)
            }
            clock::CondensedSplitTier::WideLandscape => {
                let radius = f32::from(card_r.nw);
                let inner = card_rect.shrink2(vec2(optical_safe_pad_x(radius), optical_safe_pad_y(radius)));
                let t = ((card_rect.height() - 120.0) / 220.0).clamp(0.0, 1.0);
                let date_sz = egui::lerp(13.5..=17.0, t);
                let greet_sz = egui::lerp(14.5..=19.0, t);
                let time_of_day = TimeOfDay::from_hour(dt.hour);

                let gap_x = 10.0;
                let usable_w = (inner.width() - gap_x).max(0.0);
                let left_w = usable_w * 0.62;
                let right_x = inner.left() + left_w + gap_x;
                let right_w = usable_w - left_w;

                let date_str = format_clock_date(dt, input.lang);
                let date_g = painter.layout_job(single_line_job(
                    &date_str,
                    font_medium(ui.ctx(), date_sz),
                    inks.date_fg,
                    right_w,
                ));
                let greeting_key = match time_of_day {
                    TimeOfDay::Morning => M3eTextKey::GoodMorning,
                    TimeOfDay::Midday => M3eTextKey::GoodAfternoon,
                    TimeOfDay::Evening => M3eTextKey::GoodEvening,
                    TimeOfDay::Night => M3eTextKey::GoodNight,
                };
                let greeting_g = painter.layout_job(single_line_job(
                    m3e_text(input.lang, greeting_key),
                    font_semibold(ui.ctx(), greet_sz),
                    inks.greeting_fg,
                    right_w,
                ));

                let date_h = date_g.size().y.max(date_g.mesh_bounds.bottom());
                let greet_h = greeting_g.size().y.max(greeting_g.mesh_bounds.bottom());
                let row_gap = (inner.height() * 0.055).clamp(4.0, 7.0);
                let stack_h = emblem_r * 2.0 + date_h + greet_h + row_gap * 2.0;
                let stack_top = (inner.center().y - stack_h * 0.5).max(inner.top());

                paint_clock_emblem(
                    &painter,
                    pos2(right_x, stack_top + emblem_r),
                    emblem_r,
                    time_of_day,
                    inks.date_fg,
                    true,
                );

                let date_y = stack_top + emblem_r * 2.0 + row_gap;
                paint_clock_chrome_line(
                    &painter, pos2(right_x, date_y), egui::Align2::LEFT_TOP,
                    date_g, inks.date_fg, None,
                );

                let greet_y = date_y + date_h + row_gap;
                paint_clock_chrome_line(
                    &painter, pos2(right_x, greet_y), egui::Align2::LEFT_TOP,
                    greeting_g, inks.greeting_fg, None,
                );

                Rect::from_min_max(inner.min, pos2(inner.left() + left_w, inner.bottom()))
            }
            clock::CondensedSplitTier::Standard | clock::CondensedSplitTier::LargeHero => {
                let is_hero = tier == clock::CondensedSplitTier::LargeHero;
                let radius = f32::from(card_r.nw);
                let inner = card_rect.shrink2(vec2(optical_safe_pad_x(radius), optical_safe_pad_y(radius)));
                let header_right = inner.right();
                let header_h = emblem_r * 2.0;
                let time_of_day = TimeOfDay::from_hour(dt.hour);
                paint_clock_emblem(
                    &painter,
                    pos2(header_right - emblem_r, inner.top() + emblem_r),
                    emblem_r,
                    time_of_day,
                    inks.date_fg,
                    false,
                );
                let header = Rect::from_min_size(
                    inner.min,
                    vec2(header_right - inner.left() - header_h - 6.0, header_h),
                );
                paint_clock_date(&painter, header, &format_clock_date(dt, input.lang), date_sz, &inks);
                let greeting_key = match time_of_day {
                    TimeOfDay::Morning => M3eTextKey::GoodMorning,
                    TimeOfDay::Midday => M3eTextKey::GoodAfternoon,
                    TimeOfDay::Evening => M3eTextKey::GoodEvening,
                    TimeOfDay::Night => M3eTextKey::GoodNight,
                };
                let greeting_g = painter.layout_job(single_line_job(
                    m3e_text(input.lang, greeting_key),
                    font_semibold(ui.ctx(), greet_sz),
                    inks.greeting_fg,
                    (inner.width() - 2.0 * clock_line_pad(inks.greeting_pill_bg).x).max(1.0),
                ));
                let greeting_top = paint_clock_chrome_line(
                    &painter, inner.right_bottom(), egui::Align2::RIGHT_BOTTOM,
                    greeting_g, inks.greeting_fg, inks.greeting_pill_bg,
                ).top();
                let gap_y = if is_hero { 10.0 } else { 6.0 };
                let face_top = inner.top() + header_h + gap_y;
                let center_area = Rect::from_min_max(
                    pos2(inner.left(), face_top),
                    pos2(inner.right(), (greeting_top - gap_y).max(face_top)),
                );
                let safe_left = card_rect.left() + 16.0;
                let safe_right = card_rect.right() - 16.0;
                Rect::from_min_max(
                    pos2(center_area.left().max(safe_left), center_area.top()),
                    pos2(center_area.right().min(safe_right), center_area.bottom()),
                )
            }
        }
    } else if show_chrome {
        let radius = f32::from(card_r.nw);
        let inner = card_rect.shrink2(vec2(optical_safe_pad_x(radius), optical_safe_pad_y(radius)));
        let header_right = inner.right();
        let header_h = emblem_r * 2.0;
        let time_of_day = TimeOfDay::from_hour(dt.hour);
        let date = format_clock_date(dt, input.lang);
        let (emblem_r, emblem_ink, date_sz) = if style == bong::config::ClockStyle::DualChamber {
            let date_sz = date_sz.max(13.5);
            let date_w = painter.layout_no_wrap(date.clone(), font_medium(ui.ctx(), date_sz), inks.date_fg).size().x;
            // Leave room for the full date, its 8 px side padding and a 6 px gap to the emblem.
            let emblem_budget = (inner.width() - date_w.ceil() - 22.0) * 0.5;
            (emblem_budget.clamp(9.0, emblem_r), inks.greeting_fg, date_sz)
        } else {
            (emblem_r, inks.date_fg, date_sz)
        };
        paint_clock_emblem(
            &painter,
            pos2(header_right - emblem_r, inner.top() + header_h * 0.5),
            emblem_r,
            time_of_day,
            emblem_ink,
            false,
        );
        let header = Rect::from_min_size(
            inner.min,
            vec2(inner.width() - emblem_r * 2.0 - 6.0, header_h),
        );
        paint_clock_date(&painter, header, &date, date_sz, &inks);

        let greeting_key = match time_of_day {
            TimeOfDay::Morning => M3eTextKey::GoodMorning,
            TimeOfDay::Midday => M3eTextKey::GoodAfternoon,
            TimeOfDay::Evening => M3eTextKey::GoodEvening,
            TimeOfDay::Night => M3eTextKey::GoodNight,
        };
        let greeting_str = m3e_text(input.lang, greeting_key);
        let greeting_pad = 2.0 * clock_line_pad(inks.greeting_pill_bg).x;
        let greeting_max_w = inner.width();
        let greeting_g = painter.layout_job(single_line_job(
            greeting_str,
            font_semibold(ui.ctx(), greet_sz),
            inks.greeting_fg,
            (greeting_max_w - greeting_pad).max(20.0),
        ));
        let (anchor, align) = if condensed && inks.greeting_pill_bg.is_none() {
            (inner.right_bottom(), egui::Align2::RIGHT_BOTTOM)
        } else if frameless && !landscape && inks.greeting_pill_bg.is_none() {
            (inner.center_bottom(), egui::Align2::CENTER_BOTTOM)
        } else {
            (inner.left_bottom(), egui::Align2::LEFT_BOTTOM)
        };
        let greeting_top = paint_clock_chrome_line(
            &painter, anchor, align, greeting_g, inks.greeting_fg, inks.greeting_pill_bg,
        ).top();

        let gap_y = if landscape { 4.0 } else { 6.0 };
        let face_top = inner.top() + header_h + gap_y;
        let center_area = Rect::from_min_max(
            pos2(inner.left(), face_top),
            pos2(inner.right(), (greeting_top - gap_y).max(face_top)),
        );
        if frameless {
            center_area.shrink2(vec2(center_area.width() * 0.03, center_area.height() * 0.03))
        } else if condensed && card_rect.width() >= 140.0 {
            let safe_left = card_rect.left() + 16.0;
            let safe_right = card_rect.right() - 16.0;
            Rect::from_min_max(
                pos2(center_area.left().max(safe_left), center_area.top()),
                pos2(center_area.right().min(safe_right), center_area.bottom()),
            )
        } else {
            center_area
        }
    } else if condensed {
        card_rect.shrink2(card_rect.size() * 0.08)
    } else if frameless {
        card_rect.shrink2(vec2(card_rect.width() * 0.05, card_rect.height() * 0.05))
    } else {
        let px = (card_rect.width() * 0.05).min(10.0);
        let py = (card_rect.height() * 0.05).min(8.0);
        card_rect.shrink2(vec2(px, py))
    };

    if style == bong::config::ClockStyle::DualChamber && show_chrome {
        clock::paint_dual_chamber(&painter, face_rect, card_rect, dt, None, palette, role);
    } else {
        clock::paint_face(
            &painter,
            face_rect,
            aspect,
            style,
            now,
            palette,
            input.lang,
            !show_chrome,
            role,
        );
    }

    (face_rect.is_positive() && input.window_visible_unminimized)
        .then(|| now.next_repaint(style))
}
enum NoteLineKind<'a> {
    Plain(&'a str),
    Checklist { checked: bool, body: &'a str },
}

fn parse_note_line(line: &str) -> NoteLineKind<'_> {
    if let Some(body) = line
        .strip_prefix("- [x] ")
        .or_else(|| line.strip_prefix("- [X] "))
    {
        NoteLineKind::Checklist {
            checked: true,
            body,
        }
    } else if let Some(body) = line.strip_prefix("- [ ] ") {
        NoteLineKind::Checklist {
            checked: false,
            body,
        }
    } else {
        NoteLineKind::Plain(line)
    }
}

fn char_index_to_byte(s: &str, char_idx: usize) -> usize {
    s.char_indices()
        .nth(char_idx)
        .map_or(s.len(), |(b, _)| b)
}

fn line_start_before(s: &str, byte_idx: usize) -> usize {
    s[..byte_idx].rfind('\n').map_or(0, |i| i + 1)
}

fn apply_note_checkbox_prefix(text: &mut String, cursor_char: usize) -> Option<usize> {
    let cursor_byte = char_index_to_byte(text, cursor_char);
    let start = line_start_before(text, cursor_byte);
    let prefix = ["[] ", "[ ] ", "• [] ", "• [ ] "]
        .into_iter()
        .find(|prefix| text[start..cursor_byte].starts_with(prefix))?;
    let canonical = "- [ ] ";
    text.replace_range(start..start + prefix.len(), canonical);
    Some(cursor_char + canonical.len() - prefix.chars().count())
}

fn apply_note_auto_bullet_prefix(text: &mut String, cursor_char: usize) -> Option<usize> {
    let cursor_byte = char_index_to_byte(text, cursor_char);
    let line_start = line_start_before(text, cursor_byte);
    let prefix = &text[line_start..cursor_byte];
    if prefix != "- " && prefix != "* " {
        return None;
    }
    let line_end = text[cursor_byte..]
        .find('\n')
        .map_or(text.len(), |i| cursor_byte + i);
    let rest = &text[cursor_byte..line_end];
    if prefix == "- "
        && (rest.starts_with("[ ] ") || rest.starts_with("[x] ") || rest.starts_with("[X] "))
    {
        return None;
    }
    text.replace_range(line_start..cursor_byte, "\u{2022} ");
    Some(cursor_char)
}

fn apply_note_bullet_enter(
    text: &mut String,
    cursor_char: usize,
    shift_held: bool,
) -> Option<usize> {
    if shift_held {
        return None;
    }
    let cursor_byte = char_index_to_byte(text, cursor_char);
    let before_nl = text[..cursor_byte].strip_suffix('\n')?;
    let prev_line_start = line_start_before(text, before_nl.len());
    let prev_line = text[prev_line_start..before_nl.len()]
        .strip_suffix('\r')
        .unwrap_or(&text[prev_line_start..before_nl.len()]);
    let body = prev_line.strip_prefix("\u{2022} ")?;
    if !body.trim().is_empty() {
        text.insert_str(cursor_byte, "\u{2022} ");
        Some(cursor_char + 2)
    } else {
        let start_char = text[..prev_line_start].chars().count();
        text.replace_range(prev_line_start..cursor_byte, "");
        Some(start_char)
    }
}

fn apply_note_bullet_backspace(
    prev_text: &str,
    prev_cursor_char: usize,
    text: &mut String,
    cursor_char: usize,
) -> Option<usize> {
    if prev_cursor_char != cursor_char + 1 {
        return None;
    }
    let prev_cursor_byte = char_index_to_byte(prev_text, prev_cursor_char);
    let prev_line_start = line_start_before(prev_text, prev_cursor_byte);
    if &prev_text[prev_line_start..prev_cursor_byte] != "\u{2022} " {
        return None;
    }
    let cursor_byte = char_index_to_byte(text, cursor_char);
    let line_start = line_start_before(text, cursor_byte);
    if &text[line_start..cursor_byte] != "\u{2022}" {
        return None;
    }
    text.replace_range(line_start..cursor_byte, "");
    Some(cursor_char.saturating_sub(1))
}

fn toggle_note_checklist_line(text: &mut String, target_line: usize) -> bool {
    let mut changed = false;
    let mut lines: Vec<String> = Vec::new();
    for (idx, raw) in text.split('\n').enumerate() {
        if idx == target_line {
            let (content, cr) = match raw.strip_suffix('\r') {
                Some(s) => (s, "\r"),
                None => (raw, ""),
            };
            let updated = if let Some(body) = content
                .strip_prefix("- [x] ")
                .or_else(|| content.strip_prefix("- [X] "))
            {
                changed = true;
                format!("- [ ] {body}{cr}")
            } else if let Some(body) = content.strip_prefix("- [ ] ") {
                changed = true;
                format!("- [x] {body}{cr}")
            } else {
                raw.to_string()
            };
            lines.push(updated);
        } else {
            lines.push(raw.to_string());
        }
    }
    if changed {
        *text = lines.join("\n");
    }
    changed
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
    let (card_fill, card_fg, _) = role.resolve(palette);
    ui.painter().rect_filled(card_rect, card_r, card_fill);
    let radius = f32::from(card_r.nw);
    let inner = card_rect.shrink2(vec2(
        optical_safe_pad_x(radius),
        optical_safe_pad_y(radius).max(14.0),
    ));
    let edit_inset = if bento.edit_mode { 26.0 } else { 0.0 };
    let hint = m3e_text(input.lang, M3eTextKey::CustomNotePlaceholder);
    let chars = config.custom_note_text.chars().count();
    let counter_text = match input.lang {
        AppLanguage::Vi => format!("{chars} ký tự"),
        AppLanguage::En => format!("{chars} chars"),
    };
    if config.block_decor_level != M3eBlockDecorLevel::Off {
        paint_seeded_block_decor(
            ui.painter(),
            card_rect,
            card_r,
            config.block_decor_level,
            WIDGET_NOTE,
            bento.decor_prev_seed,
            config.block_decor_seed,
            bento.decor_morph_spring.value,
            card_fg,
            0.11,
            input.is_dark,
        );
    }
    let accent = [
        palette.tertiary,
        palette.on_tertiary_container,
        palette.secondary,
        palette.on_surface,
        card_fg,
    ]
    .into_iter()
    .find(|&c| contrast_ratio(c, card_fill) >= 3.0)
    .unwrap_or(card_fg);
    let check_ink = if contrast_ratio(Color32::WHITE, accent) >= contrast_ratio(Color32::BLACK, accent)
    {
        Color32::WHITE
    } else {
        Color32::BLACK
    };
    let hint_col = unorm_tint(card_fg, 0.56);

    ui.scope_builder(
        UiBuilder::new()
            .id_salt("m3e_v8_note_inner")
            .max_rect(inner),
        |ui| {
            ui.set_clip_rect(inner.intersect(ui.clip_rect()));
            let edit_id = ui.make_persistent_id("bento_custom_note_edit");
            let req_edit_key = edit_id.with("req_edit");
            let has_checklist = config.custom_note_text.split('\n').any(|l| {
                matches!(
                    parse_note_line(l.strip_suffix('\r').unwrap_or(l)),
                    NoteLineKind::Checklist { .. }
                )
            });
            let req_edit = ui.data(|d| d.get_temp::<bool>(req_edit_key).unwrap_or(false));
            let has_focus = ui.memory(|m| m.has_focus(edit_id));
            let editing = !bento.edit_mode && (has_focus || req_edit || !has_checklist);

            let counter_galley =
                ui.painter()
                    .layout_no_wrap(counter_text, font_mono_bold(ui.ctx(), 10.0), hint_col);
            let header_width = (inner.width() - edit_inset).max(0.0);
            let reserve_counter = header_width >= counter_galley.size().x + 80.0;
            let show_edit_btn = !bento.edit_mode && !editing && has_checklist && header_width >= 100.0;
            let title_reserve = if show_edit_btn {
                48.0
            } else if editing && has_focus && reserve_counter {
                counter_galley.size().x + 8.0
            } else {
                0.0
            };
            let title = ui.painter().layout_job(single_line_job(
                m3e_text(input.lang, M3eTextKey::CustomNote),
                font_semibold(ui.ctx(), 14.5),
                card_fg,
                (header_width - title_reserve).max(0.0),
            ));
            let header = Rect::from_min_size(inner.min, vec2(header_width, BENTO_HEADER_H));
            ui.painter().galley(
                pos2(header.left(), header.center().y - title.size().y * 0.5),
                title,
                card_fg,
            );
            let mut want_edit = false;
            if show_edit_btn {
                let edit_lbl = match input.lang {
                    AppLanguage::Vi => "Sửa",
                    AppLanguage::En => "Edit",
                };
                let edit_g = ui.painter().layout_no_wrap(
                    edit_lbl.to_string(),
                    font_medium(ui.ctx(), 10.5),
                    card_fg,
                );
                let pill_w = (edit_g.size().x + 14.0).max(36.0);
                let pill_rect = Rect::from_min_size(
                    pos2(header.right() - pill_w, header.center().y - 10.0),
                    vec2(pill_w, 20.0),
                );
                let pill_resp = ui
                    .interact(pill_rect, edit_id.with("edit_btn"), Sense::click())
                    .on_hover_cursor(CursorIcon::PointingHand);
                let fill_alpha = if pill_resp.hovered() { 0.16 } else { 0.08 };
                ui.painter()
                    .rect_filled(pill_rect, CornerRadius::same(10), unorm_tint(card_fg, fill_alpha));
                ui.painter().galley(
                    pill_rect.center() - edit_g.size() * 0.5,
                    edit_g,
                    card_fg,
                );
                if pill_resp.clicked() {
                    want_edit = true;
                }
            }

            let text_inner =
                Rect::from_min_max(pos2(inner.left(), header.bottom() + 8.0), inner.max);
            if text_inner.width() < 24.0 || text_inner.height() < 16.0 {
                return;
            }
            let bar_rect = Rect::from_min_max(
                pos2(text_inner.left(), text_inner.top() + 2.0),
                pos2(
                    text_inner.left() + 3.0,
                    (text_inner.bottom() - 2.0).max(text_inner.top() + 2.0),
                ),
            );
            ui.painter()
                .rect_filled(bar_rect, CornerRadius::same(2), unorm_tint(accent, 0.72));

            let body_rect = Rect::from_min_max(
                pos2(text_inner.left() + 12.0, text_inner.top()),
                text_inner.max,
            );
            if body_rect.width() < 16.0 || body_rect.height() < 16.0 {
                return;
            }

            let mut show_counter_now = false;
            let mut toggle_idx: Option<usize> = None;

            ui.scope_builder(
                UiBuilder::new()
                    .id_salt("m3e_v8_note_body")
                    .max_rect(body_rect)
                    .layout(Layout::top_down(Align::Min)),
                |ui| {
                    ui.set_clip_rect(body_rect.intersect(ui.clip_rect()));
                    let note_font = font_regular(ui.ctx(), 13.0);
                    if bento.edit_mode {
                        let is_empty = config.custom_note_text.trim().is_empty();
                        let (preview_txt, preview_col) = if is_empty {
                            (hint, hint_col)
                        } else {
                            (config.custom_note_text.as_str(), card_fg)
                        };
                        ui.add(
                            egui::Label::new(
                                RichText::new(preview_txt)
                                    .font(note_font)
                                    .color(preview_col),
                            )
                            .selectable(false)
                            .wrap(),
                        );
                    } else if !editing {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        for (idx, raw) in config.custom_note_text.split('\n').enumerate() {
                            let line = raw.strip_suffix('\r').unwrap_or(raw);
                            match parse_note_line(line) {
                                NoteLineKind::Checklist { checked, body } => {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        let (cb_rect, cb_resp) = ui.allocate_exact_size(
                                            vec2(18.0, 18.0),
                                            Sense::click(),
                                        );
                                        let cb_resp = cb_resp
                                            .on_hover_cursor(CursorIcon::PointingHand);
                                        let center = cb_rect.center();
                                        let radius = 7.0;
                                        if checked {
                                            ui.painter().circle_filled(center, radius, accent);
                                            let pts = vec![
                                                center + vec2(-3.0, 0.2),
                                                center + vec2(-0.8, 2.4),
                                                center + vec2(3.3, -2.3),
                                            ];
                                            ui.painter().add(Shape::line(
                                                pts,
                                                Stroke::new(1.6_f32, check_ink),
                                            ));
                                        } else {
                                            let hover_a =
                                                if cb_resp.hovered() { 0.88 } else { 0.56 };
                                            ui.painter().circle_stroke(
                                                center,
                                                radius,
                                                Stroke::new(1.5_f32, unorm_tint(card_fg, hover_a)),
                                            );
                                        }
                                        if cb_resp.clicked() {
                                            toggle_idx = Some(idx);
                                        }
                                        let mut rt = RichText::new(body)
                                            .font(note_font.clone())
                                            .color(if checked { hint_col } else { card_fg });
                                        if checked {
                                            rt = rt.strikethrough();
                                        }
                                        let txt_resp = ui.add(
                                            egui::Label::new(rt)
                                                .selectable(false)
                                                .wrap()
                                                .sense(Sense::click()),
                                        );
                                        if txt_resp.on_hover_cursor(CursorIcon::Text).clicked() {
                                            want_edit = true;
                                        }
                                    });
                                }
                                NoteLineKind::Plain(plain) => {
                                    let display = if plain.is_empty() { " " } else { plain };
                                    let resp = ui.add(
                                        egui::Label::new(
                                            RichText::new(display)
                                                .font(note_font.clone())
                                                .color(card_fg),
                                        )
                                        .selectable(false)
                                        .wrap()
                                        .sense(Sense::click()),
                                    );
                                    if resp.on_hover_cursor(CursorIcon::Text).clicked() {
                                        want_edit = true;
                                    }
                                }
                            }
                        }
                        let rem_h = ui.available_height();
                        if rem_h > 4.0 {
                            let (rem_rect, _) =
                                ui.allocate_exact_size(vec2(ui.available_width().max(8.0), rem_h), Sense::hover());
                            let rem_resp = ui
                                .interact(rem_rect, edit_id.with("empty_click"), Sense::click())
                                .on_hover_cursor(CursorIcon::Text);
                            if rem_resp.clicked() {
                                want_edit = true;
                            }
                        }
                    } else {
                        let (enter_pressed, shift_held, backspace_pressed) = if has_focus {
                            ui.input(|i| {
                                let mut enter = false;
                                let mut shift = i.modifiers.shift;
                                let mut bs = false;
                                for ev in &i.events {
                                    if let egui::Event::Key {
                                        key,
                                        pressed: true,
                                        modifiers,
                                        ..
                                    } = ev
                                    {
                                        match key {
                                            egui::Key::Enter => {
                                                enter = true;
                                                shift |= modifiers.shift;
                                            }
                                            egui::Key::Backspace => bs = true,
                                            _ => {}
                                        }
                                    }
                                }
                                (enter, shift, bs)
                            })
                        } else {
                            (false, false, false)
                        };
                        let prev_text = config.custom_note_text.clone();
                        let prev_single_cursor = egui::TextEdit::load_state(ui.ctx(), edit_id)
                            .and_then(|s| s.cursor.char_range())
                            .filter(|r| r.primary == r.secondary)
                            .map(|r| r.primary.index);
                        let mut output = egui::TextEdit::multiline(&mut config.custom_note_text)
                            .id(edit_id)
                            .frame(false)
                            .margin(Margin::ZERO)
                            .desired_rows(1)
                            .desired_width(body_rect.width())
                            .min_size(body_rect.size())
                            .font(note_font)
                            .text_color(card_fg)
                            .hint_text(RichText::new(hint).color(hint_col))
                            .show(ui);
                        if req_edit {
                            output.response.request_focus();
                            ui.data_mut(|d| d.remove::<bool>(req_edit_key));
                        }
                        if output.response.changed() {
                            out.config_changed = true;
                            if let Some(range) =
                                output.state.cursor.char_range().filter(|r| r.primary == r.secondary)
                            {
                                let cur = range.primary.index;
                                let next_cursor = if enter_pressed {
                                    apply_note_bullet_enter(
                                        &mut config.custom_note_text,
                                        cur,
                                        shift_held,
                                    )
                                } else if backspace_pressed {
                                    prev_single_cursor.and_then(|prev_cur| {
                                        apply_note_bullet_backspace(
                                            &prev_text,
                                            prev_cur,
                                            &mut config.custom_note_text,
                                            cur,
                                        )
                                    })
                                } else {
                                    apply_note_checkbox_prefix(&mut config.custom_note_text, cur)
                                        .or_else(|| apply_note_auto_bullet_prefix(&mut config.custom_note_text, cur))
                                };
                                if let Some(next_c) = next_cursor {
                                    output.state.cursor.set_char_range(Some(
                                        egui::text::CCursorRange::one(
                                            egui::text::CCursor::new(next_c),
                                        ),
                                    ));
                                    output.state.store(ui.ctx(), edit_id);
                                    out.needs_repaint = true;
                                }
                            }
                        }
                        show_counter_now = output.response.has_focus() && reserve_counter;
                    }
                },
            );

            if show_counter_now {
                ui.painter().galley(
                    pos2(
                        header.right() - counter_galley.size().x,
                        header.center().y - counter_galley.size().y * 0.5,
                    ),
                    counter_galley,
                    hint_col,
                );
            }

            if let Some(idx) = toggle_idx {
                if toggle_note_checklist_line(&mut config.custom_note_text, idx) {
                    out.config_changed = true;
                }
            } else if want_edit {
                ui.data_mut(|d| d.insert_temp(req_edit_key, true));
                ui.memory_mut(|m| m.request_focus(edit_id));
                out.needs_repaint = true;
            }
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

    let pointer_local = ui.input(|i| i.pointer.hover_pos()).map(|pos| {
        ui.ctx()
            .layer_transform_from_global(ui.layer_id())
            .map_or(pos, |transform| transform * pos)
    });
    let focused_resize_idx: Option<usize> = match &bento.edit_drag {
        Some(EditDrag::Resize { widget_idx, .. }) => Some(*widget_idx),
        Some(EditDrag::Move { .. }) => None,
        None => pointer_local.and_then(|ptr| {
            let mut inside_match = None;
            let mut near_match: Option<(usize, f32)> = None;
            for (idx, w) in config.bento_widgets.iter().enumerate() {
                if !w.visible {
                    continue;
                }
                let r = grid_cell_rect(canvas_rect, w);
                if r.contains(ptr) {
                    inside_match = Some(idx);
                    break;
                }
                if r.expand(10.0).contains(ptr) {
                    let d2 = (ptr - r.clamp(ptr)).length_sq();
                    if near_match.is_none_or(|(_, best)| d2 < best) {
                        near_match = Some((idx, d2));
                    }
                }
            }
            inside_match.or_else(|| near_match.map(|(idx, _)| idx))
        }),
    };

    for idx in 0..widget_len {
        let p = config.bento_widgets[idx].clone();
        if !p.visible {
            continue;
        }
        let rect = grid_cell_rect(canvas_rect, &p);
        let can_hide = is_optional_widget_id(&p.id);

        let hide_rect = if can_hide {
            Some(Rect::from_center_size(
                pos2(rect.right() - 28.0, rect.top() + 27.0),
                vec2(18.0, 18.0),
            ))
        } else {
            None
        };
        // Register the body first so edit controls have pointer priority.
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
        let handles = ResizeHandle::ALL.map(|handle| {
            let hit_rect = handle.hit_rect(rect);
            let cursor = handle.cursor();
            let response = ui.interact(
                hit_rect,
                ui.id().with(("m3e_dot_resize", p.id.as_str(), handle)),
                Sense::drag(),
            ).on_hover_and_drag_cursor(cursor);
            (handle, hit_rect, response)
        });
        let hide_resp = hide_rect.map(|hr| {
            ui.interact(hr, ui.id().with(("m3e_dot_hide", p.id.as_str())), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand)
        });

        let active_drag_handle = match &bento.edit_drag {
            Some(EditDrag::Resize {
                widget_idx, handle, ..
            }) if *widget_idx == idx => Some(*handle),
            _ => None,
        };
        let visible_handle = if focused_resize_idx == Some(idx) {
            if let Some(drag_h) = active_drag_handle {
                Some(drag_h)
            } else {
                pointer_local.and_then(|ptr| closest_visible_resize_handle(rect, ptr, None))
            }
        } else {
            None
        };
        let show_grips = focused_resize_idx == Some(idx);
        let active_outline = show_grips
            || body_resp.hovered()
            || handles.iter().any(|(_, _, response)| response.hovered())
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

        for (handle, hit_rect, response) in handles {
            if visible_handle == Some(handle) {
                paint_resize_grip(
                    ui,
                    handle.grip_center(rect),
                    handle.cursor(),
                    response.hovered() || response.dragged(),
                    palette,
                );
            }

            if response.drag_started() {
                let fallback = response.interact_pointer_pos().unwrap_or(hit_rect.center());
                let press_origin = ui.input(|i| i.pointer.press_origin()).map_or(fallback, |pos| {
                    ui.ctx().layer_transform_from_global(ui.layer_id()).map_or(pos, |transform| transform * pos)
                });
                bento.edit_drag = Some(EditDrag::Resize {
                    widget_idx: idx,
                    handle,
                    press_origin,
                    preview: p.clone(),
                    reflow_preview: Some(config.bento_widgets.clone()),
                });
            }
            if response.dragged() || response.drag_stopped() {
                if let (Some(pos), Some(drag)) = (response.interact_pointer_pos(), &mut bento.edit_drag) {
                    update_resize_preview(drag, pos, vec2(stride_x, stride_y), &config.bento_widgets);
                }
                if response.drag_stopped() {
                    if let Some(EditDrag::Resize { widget_idx, preview, reflow_preview: Some(next), .. }) = bento.edit_drag.take() {
                        if widget_idx == idx && preview != p {
                            config.bento_widgets = next;
                            out.config_changed = true;
                        }
                    }
                }
            }
        }
        // Body drag-to-move.
        if body_resp.drag_started() {
            let pointer = body_resp
                .interact_pointer_pos()
                .unwrap_or_else(|| rect.center());
            let on_handle = hide_rect.is_some_and(|hr| hr.contains(pointer))
                || ResizeHandle::ALL.iter().any(|handle| handle.hit_rect(rect).contains(pointer));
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
        compact_vertical_gaps(&mut config.bento_widgets);
        out.config_changed = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bong::config::{DEFAULT_M3E_SEED, M3eColorScheme, M3eContrast, M3eMotionPreset};
    use bong::models::{RepeatMode, Track};
    use crate::ui::fonts::configure_vietnamese_fonts;
    use crate::ui::m3e::color::generate_palette;

    #[test]
    fn surface_role_cache_tracks_layout_strategy_and_light_palette() {
        let mut widgets = preset_widgets("center_stage");
        let mut cache = BentoSurfaceRoles::default();
        let balanced = M3eBentoColorStrategy::Balanced;
        cache.update(&widgets, balanced, None);
        assert_eq!(cache.roles, solve_bento_surface_roles(&widgets, balanced, None));

        widgets[2].visible = false;
        cache.update(&widgets, balanced, None);
        assert!(!cache.roles.contains_key(WIDGET_QUICK_PICKS));

        let strategy = M3eBentoColorStrategy::Expressive;
        cache.update(&widgets, strategy, None);
        assert_eq!(cache.roles, solve_bento_surface_roles(&widgets, strategy, None));

        let mut palette = generate_palette(DEFAULT_M3E_SEED, M3eColorScheme::Expressive, M3eContrast::Standard, false);
        cache.update(&widgets, strategy, Some(&palette));
        assert_eq!(cache.roles, solve_bento_surface_roles(&widgets, strategy, Some(&palette)));
        palette.surface_container_high = Color32::BLACK;
        cache.update(&widgets, strategy, Some(&palette));
        assert_eq!(cache.roles, solve_bento_surface_roles(&widgets, strategy, Some(&palette)));
        assert_ne!(cache.roles[WIDGET_PLAYER_CONTROLS], BentoSurfaceRole::SurfaceContainerHigh);
    }

    #[test]
    fn recent_picks_cache_reuses_tracks_and_refreshes_same_id_metadata() {
        let mut feed = HomeFeedState::default();
        feed.quick_picks.push(sample_audio(false, false).active_track.unwrap());
        let mut cache = RecentPicks::default();
        let first = cache.update(&[], &feed, &[]);
        assert!(Arc::ptr_eq(&first, &cache.update(&[], &feed, &[])));

        feed.quick_picks[0].title = "Updated title".to_owned();
        let updated = cache.update(&[], &feed, &[]);
        assert_eq!(&*updated, &feed.quick_picks);
        assert_ne!(first[0].title, updated[0].title);

        let liked = [feed.quick_picks.pop().unwrap()];
        assert_eq!(&*cache.update(&[], &feed, &liked), &liked);
        assert!(cache.update(&[], &feed, &[]).is_empty());
    }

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
    fn all_eight_resize_handles_anchor_the_opposite_edges_and_clamp_spans() {
        let p = M3eWidgetPlacement {
            id: WIDGET_CLOCK.to_owned(),
            col: 3,
            row: 2,
            w: 4,
            h: 3,
            visible: true,
        };
        assert_eq!(clamp_placement(&p), p);
        let bounds = widget_bounds(&p.id);
        for (handle, expected) in ResizeHandle::ALL.into_iter().zip([
            (2, 2, 5, 3), (3, 2, 3, 3), (3, 1, 4, 4), (3, 2, 4, 2),
            (2, 1, 5, 4), (3, 1, 3, 4), (2, 2, 5, 2), (3, 2, 3, 2),
        ]) {
            let next = resize_widget_anchored(&p, handle, -1, -1);
            assert_eq!((next.col, next.row, next.w, next.h), expected, "{handle:?}");
            let (x, y) = handle.edges();
            for delta in [i32::MIN, 0, i32::MAX] {
                let next = resize_widget_anchored(&p, handle, delta, delta);
                assert_eq!(next, clamp_placement(&next), "{handle:?} at {delta}");
                assert!((bounds.min_w..=bounds.max_w).contains(&next.w));
                assert!((bounds.min_h..=bounds.max_h).contains(&next.h));
                match x {
                    ResizeEdge::Start => assert_eq!(next.col + next.w, p.col + p.w),
                    ResizeEdge::End => assert_eq!(next.col, p.col),
                    ResizeEdge::Fixed => assert_eq!((next.col, next.w), (p.col, p.w)),
                }
                match y {
                    ResizeEdge::Start => assert_eq!(next.row + next.h, p.row + p.h),
                    ResizeEdge::End => assert_eq!(next.row, p.row),
                    ResizeEdge::Fixed => assert_eq!((next.row, next.h), (p.row, p.h)),
                }
            }
        }
    }

    #[test]
    fn top_left_resize_handle_commits_the_same_anchored_rect_as_its_drag_preview() {
        let ctx = egui::Context::default();
        let palette = generate_palette(DEFAULT_M3E_SEED, M3eColorScheme::Expressive, M3eContrast::Standard, true);
        let canvas = Rect::from_min_size(pos2(25.0, 25.0), vec2(720.0, 480.0));
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 540.0));
        let original = M3eWidgetPlacement {
            id: WIDGET_CLOCK.to_owned(),
            col: 3,
            row: 2,
            w: 4,
            h: 3,
            visible: true,
        };
        let mut cfg = M3eConfig { bento_widgets: vec![original.clone()], ..M3eConfig::default() };
        let mut bento = BentoState { edit_mode: true, ..BentoState::default() };
        let handle = ResizeHandle::TopLeft;
        let start = handle.hit_rect(grid_cell_rect(canvas, &original)).center();
        let top_left = grid_cell_rect(canvas, &original).min;
        let neighbor = move_widget_clamped(&original, -1, -1);
        let end = start + (grid_cell_rect(canvas, &neighbor).min - top_left);
        let click = |pos, pressed| egui::Event::PointerButton {
            pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE,
        };
        let expected = resize_widget_anchored(&original, handle, -1, -1);
        for (step, events) in [
            vec![egui::Event::PointerMoved(start)],
            vec![click(start, true)],
            vec![egui::Event::PointerMoved(end)],
            vec![click(end, false)],
        ].into_iter().enumerate() {
            let mut out = BentoRenderOutput::default();
            let frame = ctx.run(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    render_dot_grid_edit_overlays(ui, canvas, CornerRadius::same(24), &mut cfg, &mut bento, &palette, &mut out);
                });
            });
            if step == 2 {
                assert_eq!(frame.platform_output.cursor_icon, CursorIcon::ResizeNwSe);
                assert!(matches!(&bento.edit_drag, Some(EditDrag::Resize { preview, .. }) if preview == &expected));
                assert_eq!(cfg.bento_widgets[0], original);
            }
            if step == 3 {
                assert!(out.config_changed);
                assert_eq!(cfg.bento_widgets[0], expected);
            }
        }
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

        // Hover row 1 (non-active) and advance past the 0.14s crossfade -> timestamp hides and × renders.
        let row1_pos = titles[1].center();
        let _ = run_frame(
            &mut bento,
            &mut seek_wheel,
            &mut volume_wheel,
            0.032,
            vec![egui::Event::PointerMoved(row1_pos)],
        );
        let out_hov = run_frame(
            &mut bento,
            &mut seek_wheel,
            &mut volume_wheel,
            0.25,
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
        assert!(coarse > Duration::ZERO && coarse <= Duration::from_secs(60));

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
                    if rs.fill == primary && (rs.rect.height() - 7.0).abs() < 1.0 {
                        // Active half of the split M3E volume track.
                        *vol_bg_rect = Some(vol_bg_rect.map_or(rs.rect, |r| r.union(rs.rect)));
                    }
                    if rs.fill == vol_bg && (rs.rect.height() - 7.0).abs() < 1.0 && rs.rect.width() > 1.0 {
                        *vol_bg_rect = Some(vol_bg_rect.map_or(rs.rect, |r| r.union(rs.rect)));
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
        let recent_rect = grid_cell_rect(canvas, &cfg.bento_widgets[2]);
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
        let recent_headers = find_text_rects(
            &out.shapes,
            m3e_text(AppLanguage::En, M3eTextKey::RecentAndRecommended),
        );
        let [recent_header] = recent_headers.as_slice() else {
            panic!("expected one recent carousel heading, got {recent_headers:?}");
        };
        let recent_inner = recent_rect.shrink2(vec2(optical_safe_pad_x(28.0), optical_safe_pad_y(28.0)));
        assert!(recent_inner.expand(0.5).contains_rect(*recent_header));
        assert!((recent_header.left() - recent_inner.left()).abs() <= 0.5);
        let rec_hints = find_text_rects(&out.shapes, "Hover to Morph");
        assert!(rec_hints.is_empty(), "Hover to Morph pill must be removed");

        // 2) Up Next rows fill the padded card width.
        let expected_inner_w = up_next_rect.width()
            - 2.0 * crate::ui::m3e::controls::optical_safe_pad_x(28.0);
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

        // 3) Listening Stats at min_h = 2: zero vertical clipping of tile labels or values,
        //    and 4 harmonious same-hue stepped tonal fills with zero progress bars.
        let tones = stats_tile_tones(&palette, true);
        let tile_fills = [tones[0].0, tones[1].0, tones[2].0, tones[3].0];
        for i in 0..4 {
            for j in (i + 1)..4 {
                assert_ne!(tile_fills[i], tile_fills[j], "adjacent stats tiles must differ in L+C");
            }
        }
        let mut stat_tiles = Vec::new();
        let mut progress_bars_in_stats = 0usize;
        fn collect_stat_tiles(
            shape: &egui::Shape,
            stats_rect: Rect,
            fills: &[Color32],
            out: &mut Vec<Rect>,
            progress_bars: &mut usize,
        ) {
            match shape {
                egui::Shape::Rect(rs) if stats_rect.contains(rs.rect.center()) => {
                    if rs.rect.width() > 30.0 && rs.rect.height() > 15.0 {
                        assert!(rs.stroke.is_empty(), "Listening Stats tile has an outline");
                    }
                    if fills.contains(&rs.fill) && rs.rect.width() > 30.0 {
                        out.push(rs.rect);
                    } else if (rs.rect.height() - 3.0).abs() < 0.5 && rs.rect.width() > 16.0 {
                        *progress_bars += 1;
                    }
                }
                egui::Shape::Vec(v) => {
                    for s in v {
                        collect_stat_tiles(s, stats_rect, fills, out, progress_bars);
                    }
                }
                _ => {}
            }
        }
        for cs in &out.shapes {
            collect_stat_tiles(
                &cs.shape,
                stats_rect,
                &tile_fills,
                &mut stat_tiles,
                &mut progress_bars_in_stats,
            );
        }
        assert_eq!(stat_tiles.len(), 4, "expected 4 stat tiles");
        assert_eq!(
            progress_bars_in_stats, 0,
            "Listening Stats must not render bottom progress bars"
        );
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
    fn recent_carousel_adapts_to_height_without_shrinking_readable_tiles() {
        for (width, height, expected_rows) in [
            (580.0, 170.0, 1),
            (480.0, 170.0, 1),
            (320.0, 290.0, 2),
            (580.0, 340.0, 2),
            (220.0, 460.0, 3),
        ] {
            let (rows, tile_dim, gap) = compute_recent_carousel_layout(width, height, 12, 40.0);
            assert_eq!(rows, expected_rows, "{width}×{height}");
            assert!(tile_dim >= 80.0, "{width}×{height}: {tile_dim}px tile");
            assert!((15.0..=18.0).contains(&gap));
            let grid_h = rows as f32 * recent_row_height(tile_dim, 40.0)
                + (rows - 1) as f32 * RECENT_ROW_GAP;
            assert!((height - grid_h).abs() < 0.01, "{width}×{height}: {grid_h}px grid");
        }
        assert_eq!(compute_recent_carousel_layout(220.0, 460.0, 1, 40.0).0, 1);
        assert_eq!(compute_recent_carousel_layout(580.0, 260.0, 12, 40.0).0, 1);
    }

    #[test]
    fn recent_morph_meshes_have_vertical_clearance_in_both_carousel_layouts() {
        let ctx = egui::Context::default();
        let palette = generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        for seed in [0, 1, 42] {
            let shapes: HashSet<_> = (0..35)
                .map(|i| seeded_recent_hover_shape(i, seed))
                .collect();
            assert_eq!(shapes.len(), 35);
        }
        let render_art = |art, clip, target, spring| {
            let out = ctx.run(egui::RawInput::default(), |ctx| {
                let painter = ctx
                    .layer_painter(egui::LayerId::background())
                    .with_clip_rect(clip);
                paint_hover_morph_tile(
                    &painter,
                    art,
                    M3eShapeKind::Squircle,
                    target,
                    spring,
                    None,
                    palette.secondary_container,
                    &palette,
                );
            });
            out.shapes
                .into_iter()
                .find_map(|cs| match &cs.shape {
                    Shape::Mesh(_) => Some(cs.shape),
                    Shape::Rect(rect) if rect.fill == palette.secondary_container => Some(cs.shape),
                    _ => None,
                })
                .expect("hovered artwork")
        };
        for target in crate::ui::m3e::shapes::OFFICIAL_M3E_SHAPES {
            for rows in [1, 2] {
                let dim = 156.0;
                let row_h = recent_row_height(dim, 40.0);
                let height = rows as f32 * row_h + (rows - 1) as f32 * RECENT_ROW_GAP;
                let clip = Rect::from_min_size(pos2(10.0, 10.0), vec2(600.0, height));
                for row in 0..rows {
                    let top = recent_tile_top(clip, row, row_h);
                    let art = Rect::from_min_size(pos2(30.0, top), Vec2::splat(dim));
                    for spring in [0.4, 1.0, 1.15] {
                        let bounds = render_art(art, clip, target, spring).visual_bounding_rect();
                        assert!(
                            bounds.top() > top - RECENT_MORPH_PAD,
                            "{target:?}: {bounds:?}"
                        );
                        assert!(
                            bounds.bottom() < art.bottom() + 8.0,
                            "{target:?}: {bounds:?}"
                        );
                        assert!(
                            clip.contains_rect(bounds),
                            "{target:?} clipped in row {row}"
                        );
                    }
                }
            }
        }

        // The sibling home shelves use the same morph painter with 5px of top padding.
        let clip = Rect::from_min_size(
            pos2(10.0, 10.0),
            vec2(
                super::super::shell::SHELF_CARD_W,
                super::super::shell::SHELF_CARD_H,
            ),
        );
        let art = Rect::from_min_size(clip.min + vec2(5.0, 5.0), Vec2::splat(clip.width() - 10.0));
        let mut hover = HoverMorphTileState::default();
        for motion in [
            M3eMotionPreset::Standard,
            M3eMotionPreset::Expressive,
            M3eMotionPreset::Fluid,
        ] {
            hover.hover_spring.snap(0.0);
            let peak = (0..85)
                .map(|_| {
                    hover.step(true, motion, 1.0 / 85.0);
                    hover.hover_spring.value
                })
                .fold(0.0_f32, f32::max);
            for target in crate::ui::m3e::shapes::OFFICIAL_M3E_SHAPES {
                let rendered = render_art(art, clip, target, peak);
                let Shape::Mesh(mesh) = rendered else {
                    assert!(clip.contains_rect(rendered.visual_bounding_rect()));
                    continue;
                };
                for point in mesh
                    .vertices
                    .iter()
                    .filter(|v| v.color.a() == 255)
                    .map(|v| v.pos)
                {
                    assert!(
                        point.y > clip.top() && point.y < clip.bottom(),
                        "{target:?}: {point:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn listening_stats_decor_bleeds_in_the_rounded_corner_below_the_ceiling() {
        let ctx = egui::Context::default();
        let tile = Rect::from_min_size(pos2(8.0, 8.0), vec2(112.0, 64.0));
        let tile_r = CornerRadius::same(16);
        assert_eq!(
            STATS_DECOR_SHAPES
                .map(|(_, shape)| shape)
                .into_iter()
                .collect::<HashSet<_>>()
                .len(),
            4
        );

        let mut outlines = Vec::new();
        for (stat, kind) in STATS_DECOR_SHAPES {
            let out = ctx.run(egui::RawInput::default(), |ctx| {
                let painter = ctx.layer_painter(egui::LayerId::background());
                paint_stats_tile_organic_decor(
                    &painter,
                    tile,
                    tile_r,
                    stat,
                    [Color32::from_gray(32), Color32::WHITE],
                    true,
                );
            });
            let [shape] = out.shapes.as_slice() else {
                panic!("expected one backdrop shape")
            };
            let Shape::Mesh(mesh) = &shape.shape else {
                panic!("expected stats decor mesh")
            };
            assert!(mesh.is_valid());
            let mut outline = Vec::new();
            let mut right_bleed = false;
            let mut bottom_bleed = false;
            for vertex in &mesh.vertices {
                assert!(vertex.pos.y >= tile.top() + tile.height() * 0.16);
                assert!(vertex.pos.x >= tile.left() + tile.width() * 0.50);
                if vertex.color == Color32::TRANSPARENT {
                    outline.push(vertex.pos);
                } else {
                    let sdf =
                        super::super::shapes::rounded_rect_sdf_per_corner(tile, tile_r, vertex.pos);
                    assert!(sdf <= 0.1, "solid decor vertex outside rounded tile: {sdf}");
                    right_bleed |= (vertex.pos.x - tile.right()).abs() < 0.05;
                    bottom_bleed |= (vertex.pos.y - tile.bottom()).abs() < 0.05;
                }
            }
            assert!(
                right_bleed && bottom_bleed,
                "{kind:?} should bleed on both edges"
            );
            assert!(!outline.is_empty());
            assert!(!outlines.contains(&outline));
            outlines.push(outline);
            let solid_area: f32 = mesh
                .triangles()
                .map(|indices| {
                    let [a, b, c] = indices.map(|i| mesh.vertices[i as usize]);
                    if [a, b, c].iter().any(|v| v.color == Color32::TRANSPARENT) {
                        return 0.0;
                    }
                    let ab = b.pos - a.pos;
                    let ac = c.pos - a.pos;
                    (ab.x * ac.y - ab.y * ac.x).abs() * 0.5
                })
                .sum();
            let coverage = solid_area / tile.area();
            assert!(
                (0.05..=0.33).contains(&coverage),
                "stats shape {kind:?} covers {coverage:.3}"
            );
        }
    }

    #[test]
    fn listening_stats_wide_tiles_paint_full_labels_without_corner_icons() {
        let ctx = egui::Context::default();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let palette = generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let card = Rect::from_min_size(pos2(8., 8.), vec2(356., 202.));
        let mut render = |block_decor_level, stats: &ListeningStatsSnapshot| {
            let config = M3eConfig {
                block_decor_level,
                ..Default::default()
            };
            ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    render_stats_widget(
                        ui,
                        card,
                        &config,
                        false,
                        None,
                        &BentoRenderInput {
                            audio: &sample_audio(false, false),
                            dsp: &AudioDspConfig::default(),
                            liked_ids: &HashSet::new(),
                            liked_tracks: &[],
                            history: &[],
                            home_feed: &HomeFeedState::default(),
                            downloads: &DownloadsUiState::default(),
                            artwork: &mut artwork,
                            seek_wheel: &mut SeekWheel::default(),
                            volume_wheel: &mut VolumeWheel::default(),
                            wheel_target_ms: None,
                            queue_drawer_open: false,
                            palette: &palette,
                            lang: AppLanguage::En,
                            is_dark: true,
                            arrive_active: false,
                            listening_stats: stats,
                            window_visible_unminimized: true,
                        },
                        CornerRadius::same(24),
                        BentoSurfaceRole::SurfaceContainerLow,
                    );
                });
            })
        };
        let out = render(M3eBlockDecorLevel::Off, &ListeningStatsSnapshot::default());
        for label in stats_tile_labels(AppLanguage::En, 112.) {
            assert!(
                out.shapes.iter().any(|shape| {
                    matches!(&shape.shape, Shape::Text(text) if text.galley.job.text == label)
                }),
                "missing full label {label}"
            );
        }
        assert!(out
            .shapes
            .iter()
            .all(|shape| { matches!(shape.shape, Shape::Noop | Shape::Rect(_) | Shape::Text(_)) }));
        assert_eq!(
            out.shapes
                .iter()
                .filter(|shape| matches!(shape.shape, Shape::Rect(_)))
                .count(),
            6
        );
        let short = ListeningStatsSnapshot {
            today_seconds: 60,
            last_7d_seconds: 60,
            active_streak_days: 5,
            total_tracks: 1,
            ..Default::default()
        };
        let long = ListeningStatsSnapshot {
            today_seconds: 7_680,
            last_7d_seconds: 7_680,
            active_streak_days: 120,
            total_tracks: 62,
            ..Default::default()
        };
        let meshes = |out: egui::FullOutput| {
            out.shapes
                .into_iter()
                .filter_map(|shape| match shape.shape {
                    Shape::Mesh(mesh) => Some(mesh),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let short_meshes = meshes(render(M3eBlockDecorLevel::Expressive, &short));
        let long_meshes = meshes(render(M3eBlockDecorLevel::Expressive, &long));
        assert_eq!(short_meshes.len(), 4);
        assert_eq!(short_meshes, long_meshes);
    }

    #[test]
    fn seeded_block_decor_selects_distinct_shapes_and_anchors_across_cards() {
        let card = Rect::from_min_size(Pos2::ZERO, vec2(320.0, 180.0));
        let player = resolve_block_decor(card, WIDGET_PLAYER_CONTROLS, 42);
        let picks = resolve_block_decor(card, WIDGET_QUICK_PICKS, 42);
        assert_ne!(player, picks);
        assert_ne!(player, resolve_block_decor(card, WIDGET_PLAYER_CONTROLS, 43));
    }

    #[test]
    fn pixel_clock_keeps_its_grid_orientation_when_edit_toolbar_opens() {
        let palette = generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let audio = sample_audio(false, false);
        let dsp = AudioDspConfig::default();
        let liked_ids = HashSet::new();
        let feed = HomeFeedState::default();
        let downloads = DownloadsUiState::default();
        let stats = ListeningStatsSnapshot::default();
        let mut seek_wheel = SeekWheel::default();
        let mut volume_wheel = VolumeWheel::default();

        for (screen, expected) in [
            (vec2(660.0, 470.0), "m3e_display_black_round"),
            (vec2(1100.0, 470.0), "m3e_display_wide"),
        ] {
            let ctx = egui::Context::default();
            crate::ui::fonts::install_m3e_fonts(
                &ctx,
                false,
                bong::config::M3eFontPairing::default(),
            );
            let mut cfg = M3eConfig {
                clock_style: ClockStyle::Pixel2x2,
                show_clock_widget: true,
                bento_widgets: vec![
                    placement(WIDGET_CLOCK, 0, 0, 4, 3),
                    placement(WIDGET_HERO_ART, 6, 0, 6, 4),
                    placement(WIDGET_PLAYER_CONTROLS, 6, 4, 6, 4),
                ],
                ..M3eConfig::default()
            };
            let mut bento = BentoState::default();
            for edit_mode in [false, true, false] {
                bento.edit_mode = edit_mode;
                let out = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, screen)),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            let input = BentoRenderInput {
                                audio: &audio,
                                dsp: &dsp,
                                liked_ids: &liked_ids,
                                liked_tracks: &[],
                                history: &[],
                                home_feed: &feed,
                                downloads: &downloads,
                                listening_stats: &stats,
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
                            let _ = render_bento_canvas(ui, &mut cfg, &mut bento, input);
                        });
                    },
                );
                let digit_families: HashSet<_> = out
                    .shapes
                    .iter()
                    .filter_map(|cs| match &cs.shape {
                        Shape::Text(t) if t.galley.job.text.chars().all(|c| c.is_ascii_digit()) => {
                            Some(t.galley.job.sections[0].format.font_id.family.clone())
                        }
                        _ => None,
                    })
                    .collect();
                assert_eq!(
                    digit_families,
                    HashSet::from([egui::FontFamily::Name(expected.into())]),
                    "clock families at {screen:?}, edit={edit_mode}"
                );
            }
        }
    }

    #[test]
    fn condensed_split_galleys_emit_normalized_uvs_for_landscape_and_portrait() {
        let palette = generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let cfg = M3eConfig { clock_style: ClockStyle::CondensedSplit, ..M3eConfig::default() };
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let audio = sample_audio(false, false);
        let dsp = AudioDspConfig::default();
        let liked_ids = HashSet::new();
        let feed = HomeFeedState::default();
        let downloads = DownloadsUiState::default();
        let stats = ListeningStatsSnapshot::default();
        let mut seek_wheel = SeekWheel::default();
        let mut volume_wheel = VolumeWheel::default();

        for size in [vec2(320.0, 140.0), vec2(180.0, 260.0)] {
            let ctx = egui::Context::default();
            crate::ui::fonts::install_m3e_fonts(
                &ctx,
                false,
                bong::config::M3eFontPairing::default(),
            );
            let card_rect = Rect::from_min_size(pos2(24.0, 24.0), size);
            let out = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let input = BentoRenderInput {
                        audio: &audio,
                        dsp: &dsp,
                        liked_ids: &liked_ids,
                        liked_tracks: &[],
                        history: &[],
                        home_feed: &feed,
                        downloads: &downloads,
                        listening_stats: &stats,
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
                    let _ = render_clock_widget(
                        ui,
                        card_rect,
                        clock::layout_aspect(card_rect),
                        &cfg,
                        false,
                        &input,
                        CornerRadius::same(24),
                        BentoSurfaceRole::TertiaryContainer,
                    );
                });
            });
            let families: HashSet<_> = out
                .shapes
                .iter()
                .filter_map(|cs| match &cs.shape {
                    Shape::Text(t) => Some(t.galley.job.sections[0].format.font_id.family.clone()),
                    _ => None,
                })
                .collect();
            let wide = clock::layout_aspect(Rect::from_min_size(Pos2::ZERO, size))
                >= clock::LANDSCAPE_ASPECT_THRESHOLD
                && size.x.min(size.y) >= 120.0;
            let expected_hour = if wide {
                "m3e_alarm_wide_hours"
            } else {
                "m3e_alarm_hours"
            };
            for family in [
                egui::FontFamily::Name(expected_hour.into()),
                font_semibold(&ctx, 16.0).family,
            ] {
                assert!(families.contains(&family), "missing {family:?} at {size:?}");
            }
            assert!(!out
                .shapes
                .iter()
                .any(|cs| matches!(&cs.shape, Shape::Mesh(m)
                if m.vertices.iter().any(|v| v.uv != egui::epaint::WHITE_UV))));
        }
    }

    #[test]
    fn note_widget_hides_counter_when_unfocused_has_no_ruled_lines_and_toggles_checklist() {
        let palette = generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let audio = sample_audio(false, false);
        let dsp = AudioDspConfig::default();
        let liked_ids = HashSet::new();
        let feed = HomeFeedState::default();
        let downloads = DownloadsUiState::default();
        let stats = ListeningStatsSnapshot::default();
        let mut seek_wheel = SeekWheel::default();
        let mut volume_wheel = VolumeWheel::default();

        let mut render_note = |ctx: &egui::Context,
                               cfg: &mut M3eConfig,
                               bento: &BentoState,
                               events: Vec<egui::Event>|
         -> (egui::FullOutput, BentoRenderOutput) {
            let card_rect = Rect::from_min_size(pos2(20.0, 20.0), vec2(280.0, 180.0));
            let mut note_out = BentoRenderOutput::default();
            let frame = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let input = BentoRenderInput {
                            audio: &audio,
                            dsp: &dsp,
                            liked_ids: &liked_ids,
                            liked_tracks: &[],
                            history: &[],
                            home_feed: &feed,
                            downloads: &downloads,
                            listening_stats: &stats,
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
                        render_note_widget(
                            ui,
                            card_rect,
                            cfg,
                            bento,
                            &input,
                            CornerRadius::same(24),
                            BentoSurfaceRole::SurfaceContainerHigh,
                            &mut note_out,
                        );
                    });
                },
            );
            (frame, note_out)
        };

        let collect_text = |shapes: &[egui::epaint::ClippedShape]| -> String {
            let mut s = String::new();
            for cs in shapes {
                if let egui::Shape::Text(ts) = &cs.shape {
                    s.push_str(ts.galley.text());
                    s.push('\n');
                }
            }
            s
        };

        // (a) + (b): Plain note unfocused hides counter and emits no horizontal ruled lines.
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let mut cfg = M3eConfig {
            custom_note_text: "Hello world".to_string(),
            ..M3eConfig::default()
        };
        let bento = BentoState::default();
        let (frame, _) = render_note(&ctx, &mut cfg, &bento, vec![]);
        assert!(
            frame.shapes.iter().all(|cs| !matches!(cs.shape, egui::Shape::LineSegment { .. })),
            "note widget must not render ruled notebook hlines"
        );
        assert!(!collect_text(&frame.shapes).contains("chars"), "counter must stay hidden when unfocused");

        // Focusing the text edit by clicking inside the note body shows the character counter.
        let body_click = pos2(120.0, 100.0);
        let mut focused_frame = frame;
        for pressed in [true, false] {
            let (f, _) = render_note(
                &ctx,
                &mut cfg,
                &bento,
                vec![
                    egui::Event::PointerMoved(body_click),
                    egui::Event::PointerButton {
                        pos: body_click,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            focused_frame = f;
        }
        assert!(
            collect_text(&focused_frame.shapes).contains("11 chars"),
            "counter must appear while actively editing"
        );

        // (c): Checklist view toggles `- [ ] ` <-> `- [x] ` when clicking circular checkbox.
        let ctx_cl = egui::Context::default();
        configure_vietnamese_fonts(&ctx_cl);
        let mut cfg_cl = M3eConfig {
            custom_note_text: "- [ ] First item\n- [x] Second item".to_string(),
            ..M3eConfig::default()
        };
        let (cl_frame, _) = render_note(&ctx_cl, &mut cfg_cl, &bento, vec![]);
        let checkbox_center = cl_frame
            .shapes
            .iter()
            .find_map(|cs| match &cs.shape {
                egui::Shape::Circle(c) if (c.radius - 7.0).abs() < 0.2 => Some(c.center),
                _ => None,
            })
            .expect("expected circular checkbox for unchecked checklist item");
        let mut toggled = false;
        for pressed in [true, false] {
            let (_, out) = render_note(
                &ctx_cl,
                &mut cfg_cl,
                &bento,
                vec![
                    egui::Event::PointerMoved(checkbox_center),
                    egui::Event::PointerButton {
                        pos: checkbox_center,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            toggled |= out.config_changed;
        }
        assert!(toggled, "clicking checklist checkbox must mark config_changed");
        assert!(
            cfg_cl.custom_note_text.starts_with("- [x] First item"),
            "expected first item toggled to checked, got {:?}",
            cfg_cl.custom_note_text
        );

        // (d): Edit mode with empty note renders placeholder cleanly.
        let mut cfg_empty = M3eConfig {
            custom_note_text: String::new(),
            ..M3eConfig::default()
        };
        let bento_edit = BentoState {
            edit_mode: true,
            ..BentoState::default()
        };
        let (edit_frame, _) = render_note(&ctx_cl, &mut cfg_empty, &bento_edit, vec![]);
        let expected_hint = m3e_text(AppLanguage::En, M3eTextKey::CustomNotePlaceholder);
        assert!(collect_text(&edit_frame.shapes).contains(expected_hint));
    }

    #[test]
    fn stats_use_compact_localized_labels_and_truncate_to_one_line() {
        for (lang, expected, full_last_week) in [
            (AppLanguage::En, ["Today", "7d", "Streak", "Tracks"], "Last 7 days"),
            (AppLanguage::Vi, ["Nay", "7 ngày", "Chuỗi", "Bài"], "7 ngày qua"),
        ] {
            assert_eq!(stats_tile_labels(lang, 111.9), expected);
            assert_eq!(stats_tile_labels(lang, 112.0)[1], full_last_week);
            let ctx = egui::Context::default();
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                for label in expected {
                    let job = single_line_job(label, FontId::proportional(12.0), Color32::WHITE, 18.0);
                    let galley = ctx.fonts(|fonts| fonts.layout_job(job));
                    assert_eq!(galley.rows.len(), 1);
                }
            });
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
                let roles = solve_bento_surface_roles(&widgets, strategy, None);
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
        let bal = solve_bento_surface_roles(&custom_all_visible, M3eBentoColorStrategy::Balanced, None);
        assert_eq!(bal[WIDGET_PLAYER_CONTROLS], BentoSurfaceRole::SurfaceContainerHigh);
        assert_eq!(bal[WIDGET_CLOCK], BentoSurfaceRole::SecondaryContainer);
        let expr = solve_bento_surface_roles(&custom_all_visible, M3eBentoColorStrategy::Expressive, None);
        assert_eq!(expr[WIDGET_CLOCK], BentoSurfaceRole::PrimaryContainer);

        // Verify 4 Listening Stats tiles use 4 distinct M3E tonal roles with WCAG >= 4.5.
        for is_dark in [true, false] {
            let p = generate_palette(
                DEFAULT_M3E_SEED,
                M3eColorScheme::Expressive,
                M3eContrast::Standard,
                is_dark,
            );
            let tones = stats_tile_tones(&p, is_dark);
            assert_eq!(tones[0].0, p.primary_container);
            assert_ne!(tones[1].0, p.secondary_container);
            assert_ne!(tones[2].0, p.tertiary_container);
            assert_eq!(tones[2].0, p.surface_container_high);
            assert_eq!(tones[3].0, p.surface_container_highest);
            for (bg, fg) in tones {
                assert!(
                    contrast_ratio(fg, bg) >= 4.5,
                    "stats tile text contrast < 4.5 (dark={is_dark})"
                );
            }
        }
    }

    #[test]
    fn recent_carousel_next_page_eases_over_multiple_frames_and_rests() {
        let mut bento = BentoState::default();
        let interval = 1.0 / 85.0;
        bento.page_recent_carousel(120.0, 200.0);
        assert_eq!(bento.recent_scroll_offset, 0.0);
        for _ in 0..5 {
            let previous = bento.recent_scroll_offset;
            assert!(bento.step_recent_carousel_page(interval, 200.0));
            assert!(bento.recent_scroll_offset > previous && bento.recent_scroll_offset < 120.0);
        }
        // The next click pages from the destination even during the first transition.
        bento.page_recent_carousel(120.0, 200.0);
        assert_eq!(bento.recent_scroll_target, Some(200.0));
        for _ in 0..24 {
            let _ = bento.step_recent_carousel_page(interval, 200.0);
        }
        assert_eq!(bento.recent_scroll_target, None);
        assert_eq!(bento.recent_scroll_offset, 200.0);
        assert!(!bento.step_recent_carousel_page(interval, 200.0));
    }

    #[test]
    fn recent_carousel_drag_is_one_to_one_and_only_flings_after_release() {
        let mut bento = BentoState::default();
        let dt = 1.0 / 60.0;
        let max = 400.0;
        for expected in [23.0, 46.0, 69.0] {
            bento.drag_recent_carousel(-23.0, dt, 330.0, max);
            assert!(!bento.step_recent_carousel(dt, max));
            assert_eq!(bento.recent_scroll_offset, expected);
            assert_eq!(bento.recent_scroll_vel, 0.0);
        }
        bento.finish_recent_carousel_drag(true);
        assert!(bento.step_recent_carousel(dt, max));
        assert!(bento.recent_scroll_offset > 69.0);
        while bento.step_recent_carousel(dt, max) {}
        let settled = bento.recent_scroll_offset;
        assert!(!bento.step_recent_carousel(dt, max));
        assert_eq!(bento.recent_scroll_offset, settled);
        assert_eq!(bento.recent_scroll_vel, 0.0);
    }

    #[test]
    fn recent_carousel_shift_wheel_and_horizontal_notches_ease_to_one_stride() {
        let stride = 126.0;
        let dt = 1.0 / 60.0;
        let notch = -crate::ui::wheel::NOTCH_PX;
        for (shift, scroll) in [(true, vec2(0.0, notch)), (false, vec2(notch, 0.0))] {
            let mut bento = BentoState::default();
            let mut input = egui::InputState::default();
            input.modifiers.shift = shift;
            input.smooth_scroll_delta = scroll;
            let delta = take_recent_carousel_wheel(&mut input);
            assert_eq!(input.smooth_scroll_delta, Vec2::ZERO);
            bento.wheel_recent_carousel(delta, stride, 420.0, 500.0);
            assert_eq!(bento.recent_scroll_offset, 0.0);
            assert!(bento.step_recent_carousel(dt, 500.0));
            assert!((0.0..60.0).contains(&bento.recent_scroll_offset));
            while bento.step_recent_carousel(dt, 500.0) {}
            assert!((0.8 * stride..=stride).contains(&bento.recent_scroll_offset));
            assert!(!bento.step_recent_carousel(dt, 500.0));
        }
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
        // Queue is the rightmost utility in this layout.
        let q_pos = btns
            .last()
            .expect("Queue button rect in Player Card")
            .center();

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
    fn up_next_tap_orbits_across_the_join_and_settles() {
        let mut bento = BentoState::default();
        bento.focus_up_next_card();
        for _ in 0..11 {
            assert!(bento.step_up_next_trace(0.05));
        }
        assert!((bento.up_next_trace_progress - 0.55 / 0.56).abs() < 1e-5);
        let before_join = bento.up_next_orbit_phase;

        assert!(bento.step_up_next_trace(0.02));
        assert_eq!(bento.up_next_trace_progress, 1.0);
        assert!(bento.up_next_follow_progress > 0.0);
        assert!(bento.up_next_orbit_phase > before_join + 0.012);
        assert_eq!(bento.up_next_charge, 0.0);
        assert_eq!(bento.up_next_burst_charge, 0.0);
        let at_join = bento.up_next_orbit_phase;
        for _ in 0..3 {
            assert!(bento.step_up_next_trace(0.05));
            assert_eq!(bento.up_next_trace_alpha.value, 1.0);
        }
        assert!(bento.up_next_orbit_phase > at_join + 0.07);
        for _ in 0..2 {
            assert!(bento.step_up_next_trace(0.05));
            assert_eq!(bento.up_next_trace_alpha.value, 1.0);
        }
        assert!(bento.step_up_next_trace(0.03));
        assert!(bento.up_next_trace_alpha.value < 1.0);
        for _ in 0..5 {
            assert!(bento.step_up_next_trace(0.05));
        }
        assert!((0.21..0.25).contains(&(bento.up_next_orbit_phase - 0.56 * 0.62)));
        for _ in 0..30 {
            if !bento.step_up_next_trace(0.05) {
                break;
            }
        }
        assert!(!bento.up_next_trace_active);
        assert!(!bento.step_up_next_trace(0.05));
        assert_eq!(bento.up_next_follow_progress, 0.0);
        assert_eq!(bento.up_next_orbit_phase, 0.0);
        assert_eq!(bento.up_next_trace_alpha.value, 0.0);
    }

    #[test]
    fn up_next_queue_key_and_pointer_charge_until_both_release() {
        let ctx = egui::Context::default();
        let hotkeys = bong::config::HotkeyConfig::default();
        let mut bento = BentoState::default();
        let update_key = |bento: &mut BentoState, pressed: bool| {
            let _ = ctx.run(
                egui::RawInput {
                    events: vec![egui::Event::Key {
                        key: egui::Key::Q,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    }],
                    ..Default::default()
                },
                |ctx| bento.set_up_next_keyboard_held(crate::app::queue_shortcut_held(ctx, &hotkeys)),
            );
        };
        update_key(&mut bento, true);
        for _ in 0..10 {
            assert!(bento.step_up_next_trace(0.05));
        }
        assert!((0.85..1.0).contains(&bento.up_next_trace_progress));
        assert!(bento.up_next_charge > 0.0 && bento.up_next_charge < 0.08);
        assert!(bento.up_next_wave_phase > 0.0);

        bento.set_up_next_pointer_held(true);
        update_key(&mut bento, false);
        assert!(bento.up_next_is_held());
        for _ in 0..35 {
            assert!(bento.step_up_next_trace(0.05));
        }
        assert_eq!(bento.up_next_charge, 1.0);
        assert_eq!(bento.up_next_trace_alpha.value, 1.0);
        assert_eq!(bento.up_next_burst_charge, 0.0);
        let phase = bento.up_next_wave_phase;
        assert!(bento.step_up_next_trace(1.0 / 144.0));
        assert!((bento.up_next_wave_phase - phase).rem_euclid(TAU) > 0.1);

        bento.set_up_next_pointer_held(false);
        assert!(bento.step_up_next_trace(0.05));
        assert_eq!(bento.up_next_burst_charge, 1.0);
        assert_eq!(bento.up_next_charge, 0.0);
        assert!(bento.up_next_burst_progress > 0.0);
        let rect = Rect::from_min_size(pos2(40.0, 40.0), vec2(240.0, 160.0));
        let first = queue_trace_shapes(&bento, rect);
        assert_eq!(first.len(), 17, "the wave echo starts 60 ms after the snap ring");
        assert!(bento.step_up_next_trace(0.05));
        let fragments = queue_trace_shapes(&bento, rect);
        let [shards @ .., Shape::Path(outer), Shape::Path(echo)] = fragments.as_slice() else {
            panic!("expected 16 shards followed by two shockwaves");
        };
        assert_eq!(shards.len(), 16);
        assert!(shards[..12].iter().all(|shape| matches!(shape, Shape::Vec(layers) if layers.len() == 2)));

        let perimeter = QueuePerimeter::new(rect, CornerRadius::same(24)).unwrap();
        for (shape, corner) in shards[12..].iter().zip(perimeter.corner_phases()) {
            let Shape::Vec(layers) = shape else { panic!("expected a corner shard") };
            let Shape::Path(chevron) = &layers[0] else { panic!("expected a corner chevron") };
            let (base, tangent) = perimeter.sample_base(corner);
            assert_eq!(chevron.points.len(), 3);
            assert!((chevron.points[1] - base).dot(tangent).abs() < 0.01);
            assert!(chevron.points[1].distance(base) <= 22.0);
        }
        let outer_bounds = Rect::from_points(&outer.points);
        assert!(outer_bounds.contains_rect(Rect::from_points(&echo.points)));
        assert!(rect.expand(28.0).contains_rect(outer_bounds));
        assert!(outer.stroke.width < echo.stroke.width);
        for band in [outer, echo] {
            assert!(band.closed);
            assert!(matches!(band.stroke.color, egui::epaint::ColorMode::Solid(color) if color.is_opaque()));
            assert_eq!(band.fill, Color32::TRANSPARENT, "shockwaves must never flood the card");
        }

        for _ in 0..7 {
            assert!(bento.step_up_next_trace(0.05));
        }
        assert!(!bento.step_up_next_trace(0.05));
        assert!(!bento.up_next_trace_active);
        assert!(!bento.step_up_next_trace(0.05));
        assert_eq!(
            [bento.up_next_trace_progress, bento.up_next_orbit_phase, bento.up_next_follow_progress,
                bento.up_next_charge, bento.up_next_wave_phase, bento.up_next_burst_progress,
                bento.up_next_burst_charge, bento.up_next_trace_alpha.value],
            [0.0; 8],
        );
    }

    #[test]
    fn up_next_pointer_restarts_an_active_burst() {
        let mut bento = BentoState::default();
        bento.set_up_next_pointer_held(true);
        for _ in 0..20 {
            assert!(bento.step_up_next_trace(0.05));
        }
        let charge = bento.up_next_charge;
        bento.set_up_next_pointer_held(false);
        assert!(bento.step_up_next_trace(0.05));
        assert!(charge >= 0.08);
        assert_eq!(bento.up_next_burst_charge, charge);

        bento.set_up_next_pointer_held(true);
        assert!(bento.up_next_trace_active);
        assert_eq!(bento.up_next_burst_charge, 0.0);
        assert_eq!(bento.up_next_burst_progress, 0.0);
        assert_eq!(bento.up_next_trace_progress, 0.0);
        assert!(bento.step_up_next_trace(0.05));
        assert!((0.0..1.0).contains(&bento.up_next_trace_progress));
    }

    fn queue_trace_shapes(bento: &BentoState, rect: Rect) -> Vec<Shape> {
        let ctx = egui::Context::default();
        let palette = generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        ctx.run(egui::RawInput::default(), |ctx| {
            paint_rounded_rect_perimeter_trace(
                &ctx.layer_painter(egui::LayerId::background()),
                rect,
                CornerRadius::same(24),
                bento,
                &palette,
            );
        })
        .shapes
        .into_iter()
        .map(|clipped| clipped.shape)
        .collect()
    }

    #[test]
    fn up_next_perimeter_closes_on_the_chase_geometry() {
        let rect = Rect::from_min_size(pos2(20.0, 20.0), vec2(240.0, 160.0));
        let mut bento = BentoState::default();
        bento.focus_up_next_card();
        bento.up_next_trace_progress = 0.99;
        bento.up_next_orbit_phase = 0.347;
        let chase = queue_trace_shapes(&bento, rect);
        bento.up_next_trace_progress = 1.0;
        let follow = queue_trace_shapes(&bento, rect);
        let [Shape::Path(chase_halo), Shape::Path(chase_core), Shape::Path(chase_crest)] =
            chase.as_slice()
        else {
            panic!("expected three open chase paths");
        };
        let [Shape::Path(follow_halo), Shape::Path(follow_core), Shape::Path(follow_crest)] =
            follow.as_slice()
        else {
            panic!("expected two closed trace paths and one crest");
        };
        assert!(!chase_halo.closed && !chase_core.closed && !chase_crest.closed);
        assert!(follow_halo.closed && follow_core.closed && !follow_crest.closed);
        assert_eq!(chase_halo.points, chase_core.points);
        assert_eq!(follow_halo.points, follow_core.points);
        assert_ne!(follow_core.points.first(), follow_core.points.last());
        let leading_tip = *chase_crest.points.last().unwrap();
        assert!(follow_core.points.iter().any(|point| point.distance(leading_tip) < 3.0));
    }

    #[test]
    fn up_next_integer_cycle_wave_joins_without_a_seam() {
        let rect = Rect::from_min_size(pos2(20.0, 20.0), vec2(240.0, 160.0));
        let perimeter = QueuePerimeter::new(rect, CornerRadius::same(24)).unwrap();
        assert_eq!(perimeter.wave_count.fract(), 0.0);
        for phase in [0.0, 1.3, 3.9] {
            let start = perimeter.sample_wavy(0.0, 3.4, phase, 6.0);
            let end = perimeter.sample_wavy(1.0, 3.4, phase, 6.0);
            let before_end = perimeter.sample_wavy(1.0 - 1e-7, 3.4, phase, 6.0);
            assert!(start.distance(end) < 1e-3);
            assert!(start.distance(before_end) < 1e-3);
        }
    }

    #[test]
    fn bento_up_next_timestamps_clear_the_scrollbar_and_paint_a_bottom_fade() {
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
        let mut bento = BentoState::default();
        let mut seek_wheel = SeekWheel::default();
        let mut volume_wheel = VolumeWheel::default();
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);

        let cfg = M3eConfig::default();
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
                            BentoSurfaceRole::SurfaceContainerHigh,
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
            (inner_right - dur_right_max - 16.0).abs() < 1.0,
            "duration right {dur_right_max} must align with header at inner_right {inner_right}"
        );
        let has_edge_fade_mesh = out.shapes.iter().any(|cs| match &cs.shape {
            egui::Shape::Mesh(m) => {
                m.vertices.len() == 14
                    && m.vertices.iter().any(|v| v.color == Color32::TRANSPARENT)
                    && m.vertices.iter().any(|v| v.color.a() == 255)
            }
            _ => false,
        });
        assert!(has_edge_fade_mesh, "a scrolling queue should paint a bottom gradient at rest");
    }

    #[test]
    fn queue_row_swaps_the_remove_icon_and_duration_on_hover() {
        let ctx = egui::Context::default();
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), runtime.handle().clone());
        let track = Track {
            id: 1, title: "Queue track".into(), artist: "Queue artist".into(),
            duration_ms: 3_739_000, artwork_url: None, waveform_url: None,
            permalink_url: String::new(), transcodings: Vec::new(),
        };
        let row = Rect::from_min_size(pos2(20.0, 20.0), vec2(300.0, QUEUE_ROW_H));
        for dark in [false, true] {
            let palette = generate_palette(DEFAULT_M3E_SEED, M3eColorScheme::Expressive, M3eContrast::Standard, dark);
            let active = crate::ui::m3e::queue_list::queue_row_colors(&palette, true, false);
            assert_eq!(active, (palette.primary_container, palette.on_primary_container, palette.on_primary_container));
            assert_eq!(crate::ui::m3e::queue_list::queue_row_colors(&palette, false, false).0.a(), 0);
            assert_eq!(crate::ui::m3e::queue_list::queue_row_colors(&palette, false, true).0, palette.surface_container_high);
            let icon = ctx.run(egui::RawInput::default(), |ctx| {
                paint_icon(&ctx.layer_painter(egui::LayerId::background()), IconKey::Close,
                    pos2(row.right() - 21.0, row.center().y), 10.5, palette.on_surface_variant);
            });
            assert!(!icon.shapes.is_empty());
            for hovered in [false, true, false] {
                let frame = ctx.run(egui::RawInput::default(), |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let id = ui.id().with("queue_hover_swap");
                        let (_, remove) = queue_row_responses(ui, row, id, false, true);
                        let _ = paint_queue_track_row(ui, row, &track, false, hovered, CornerRadius::same(8),
                            remove.as_ref(), false, false, false, 1.0, &mut artwork, &palette, id);
                    });
                });
                let has_duration = frame.shapes.iter().any(|entry| matches!(
                    &entry.shape, Shape::Text(text) if text.galley.text() == "1:02:19"
                ));
                let has_remove = frame.shapes.iter().any(|entry| icon.shapes.iter().any(|sample| sample.shape == entry.shape));
                assert_eq!((has_duration, has_remove), (!hovered, hovered));
            }
        }
    }

    #[test]
    fn both_queue_tabs_keep_padded_rows_and_use_conditional_edge_fades() {
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(360.0, 200.0));
        let card_fill = Color32::from_rgb(32, 42, 52);
        for id in ["bento_up_next_scroll", "bento_liked_scroll"] {
            for offset in [0.0, 55.0] {
                let mut clip = Rect::NOTHING;
                let frame = ctx.run(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let mut state = egui::scroll_area::State::default();
                        state.offset.y = offset;
                        state.store(ctx, ui.make_persistent_id(egui::Id::new(id)));
                        let fade = QueueScrollFade::new(card_fill, CornerRadius::same(16));
                        queue_scroll_area(ui, id, fade, QUEUE_LIST_TOP_PAD, true, |content, _row_w| {
                            clip = content.clip_rect();
                            let (_, first) = content.allocate_space(vec2(120.0, QUEUE_ROW_H));
                            assert_eq!(first.top() - clip.top() + offset, QUEUE_LIST_TOP_PAD);
                            content.painter().rect_filled(first, 0, Color32::WHITE);
                            content.allocate_space(vec2(120.0, 500.0));
                        });
                    });
                });
                assert!(frame.shapes.iter().any(|entry| matches!(&entry.shape,
                    Shape::Rect(rect) if rect.fill == Color32::WHITE && rect.rect.height() == QUEUE_ROW_H
                )));
                let caps: Vec<_> = frame.shapes.iter().filter_map(|entry| match &entry.shape {
                    Shape::Rect(rect) if rect.fill == card_fill && rect.rect.height() == 6.0 => Some(rect.rect),
                    _ => None,
                }).collect();
                assert_eq!(caps.len(), 1, "{id}");
                assert_eq!(caps[0].bottom(), clip.bottom() + 2.0);
                assert_eq!(caps[0].top(), clip.bottom() - 4.0);
                let has_top_fade = frame.shapes.iter().any(|entry| matches!(&entry.shape,
                    Shape::Mesh(mesh) if mesh.vertices.len() == 14
                        && mesh.vertices[0].color == card_fill
                        && mesh.vertices[0].pos.y == clip.top() - 2.0
                        && mesh.vertices[2].pos.y == clip.top() + 4.0
                        && mesh.vertices[12].color == Color32::TRANSPARENT
                ));
                assert_eq!(has_top_fade, offset > 0.0, "{id}");
            }
        }
    }

    #[test]
    fn note_converts_direct_and_bulleted_checkbox_triggers_at_the_cursor() {
        for prefix in ["[] ", "[ ] ", "• [] ", "• [ ] "] {
            let mut note = format!("Nhạc\n{prefix}Bài hát\nTối");
            let cursor = "Nhạc\n".chars().count() + prefix.chars().count();
            let next = apply_note_checkbox_prefix(&mut note, cursor);
            assert_eq!(next, Some("Nhạc\n- [ ] ".chars().count()));
            assert_eq!(note, "Nhạc\n- [ ] Bài hát\nTối");
            assert!(matches!(
                parse_note_line(note.lines().nth(1).unwrap()),
                NoteLineKind::Checklist { checked: false, body: "Bài hát" }
            ));
        }
        let mut inline = "text [] ".to_owned();
        let cursor = inline.chars().count();
        assert_eq!(apply_note_checkbox_prefix(&mut inline, cursor), None);
        assert_eq!(inline, "text [] ");
    }

    #[test]
    fn note_auto_bullet_helpers_handle_prefix_enter_shift_enter_and_backspace() {
        // `- ` -> `• `
        let mut dash = "- ".to_string();
        assert_eq!(apply_note_auto_bullet_prefix(&mut dash, 2), Some(2));
        assert_eq!(dash, "\u{2022} ");

        // `* ` -> `• `
        let mut star = "* ".to_string();
        assert_eq!(apply_note_auto_bullet_prefix(&mut star, 2), Some(2));
        assert_eq!(star, "\u{2022} ");

        // Existing checklist prefix `- [ ] ` is preserved and not converted.
        let mut checklist = "- [ ] task".to_string();
        assert_eq!(apply_note_auto_bullet_prefix(&mut checklist, 2), None);
        assert_eq!(checklist, "- [ ] task");

        // Enter on non-empty bullet line inserts `\n• ` continuation.
        let mut cont = "\u{2022} First item\n".to_string();
        let after_nl = cont.chars().count();
        assert_eq!(apply_note_bullet_enter(&mut cont, after_nl, false), Some(after_nl + 2));
        assert_eq!(cont, "\u{2022} First item\n\u{2022} ");

        // Enter on empty bullet line exits bullet formatting cleanly.
        let mut empty_exit = "\u{2022} First\n\u{2022} \n".to_string();
        let exit_cur = empty_exit.chars().count();
        assert_eq!(
            apply_note_bullet_enter(&mut empty_exit, exit_cur, false),
            Some("\u{2022} First\n".chars().count())
        );
        assert_eq!(empty_exit, "\u{2022} First\n");

        // Shift+Enter leaves plain newline without inserting a bullet.
        let mut shift_nl = "\u{2022} First item\n".to_string();
        let shift_cur = shift_nl.chars().count();
        assert_eq!(apply_note_bullet_enter(&mut shift_nl, shift_cur, true), None);
        assert_eq!(shift_nl, "\u{2022} First item\n");

        // Backspace on `• ` removes bullet prefix cleanly; non-prefix backspace is ignored.
        let prev = "\u{2022} ".to_string();
        let mut bs = "\u{2022}".to_string();
        assert_eq!(apply_note_bullet_backspace(&prev, 2, &mut bs, 1), Some(0));
        assert_eq!(bs, "");

        let prev_body = "\u{2022} hi".to_string();
        let mut bs_body = "\u{2022} h".to_string();
        assert_eq!(apply_note_bullet_backspace(&prev_body, 4, &mut bs_body, 3), None);
        assert_eq!(bs_body, "\u{2022} h");
    }

    #[test]
    fn weather_emblem_scales_both_axes_with_the_card_short_side() {
        let ctx = egui::Context::default();
        let small = Rect::from_min_size(Pos2::ZERO, vec2(275.0, 160.0));
        let large = Rect::from_min_size(Pos2::ZERO, vec2(320.0, 550.0));
        assert_eq!(clock_emblem_radius(large), 2.0 * clock_emblem_radius(small));
        for phase in [TimeOfDay::Morning, TimeOfDay::Midday, TimeOfDay::Evening, TimeOfDay::Night] {
            let size = |card| {
                let output = ctx.run(egui::RawInput::default(), |ctx| {
                    paint_clock_emblem(&ctx.layer_painter(egui::LayerId::background()), pos2(80.0, 80.0),
                        clock_emblem_radius(card), phase, Color32::WHITE, true);
                });
                let bounds = output.shapes.iter().fold(Rect::NOTHING, |bounds, shape| {
                    let solid_bounds = match &shape.shape {
                        Shape::Mesh(mesh) => mesh.vertices.iter().filter(|v| v.color == Color32::WHITE)
                            .fold(Rect::NOTHING, |rect, vertex| rect.union(Rect::from_min_size(vertex.pos, Vec2::ZERO))),
                        shape => shape.visual_bounding_rect(),
                    };
                    bounds.union(solid_bounds)
                });
                assert!((bounds.left() - 80.0).abs() < 0.01, "{phase:?}: {bounds:?}");
                bounds.size()
            };
            let difference = size(large) - size(small) * 2.0;
            assert!(difference.length() < 0.01, "{phase:?}: {difference:?}");
        }
    }

    #[test]
    fn clock_widget_keeps_date_greeting_and_face_inside_safe_margins() {
        let palette = generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let audio = sample_audio(false, false);
        let dsp = AudioDspConfig::default();
        let liked_ids = HashSet::new();
        let feed = HomeFeedState::default();
        let downloads = DownloadsUiState::default();
        let stats = ListeningStatsSnapshot::default();
        let mut seek_wheel = SeekWheel::default();
        let mut volume_wheel = VolumeWheel::default();
        let now = local_now();
        let expected_date = format_clock_date(now, AppLanguage::En);
        let expected_greeting = m3e_text(
            AppLanguage::En,
            match TimeOfDay::from_hour(now.hour) {
                TimeOfDay::Morning => M3eTextKey::GoodMorning,
                TimeOfDay::Midday => M3eTextKey::GoodAfternoon,
                TimeOfDay::Evening => M3eTextKey::GoodEvening,
                TimeOfDay::Night => M3eTextKey::GoodNight,
            },
        );

        for (style, size) in [
            (ClockStyle::LeafCookie12, vec2(260.0, 190.0)),
            (ClockStyle::Pixel2x2, vec2(230.0, 230.0)),
            (ClockStyle::ChronoEq, vec2(230.0, 230.0)),
            (ClockStyle::CondensedSplit, vec2(320.0, 140.0)),
            (ClockStyle::CondensedSplit, vec2(160.0, 248.0)),
            (ClockStyle::DualChamber, vec2(320.0, 140.0)),
            (ClockStyle::DualChamber, vec2(160.0, 248.0)),
            (ClockStyle::DualChamber, vec2(205.0, 175.0)),
        ] {
            let card_rect = Rect::from_min_size(pos2(20.0, 20.0), size);
            let cfg = M3eConfig {
                clock_style: style,
                ..M3eConfig::default()
            };
            let ctx = egui::Context::default();
            configure_vietnamese_fonts(&ctx);
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0))),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let input = BentoRenderInput {
                            audio: &audio,
                            dsp: &dsp,
                            liked_ids: &liked_ids,
                            liked_tracks: &[],
                            history: &[],
                            home_feed: &feed,
                            downloads: &downloads,
                            listening_stats: &stats,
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
                        let _ = render_clock_widget(
                            ui,
                            card_rect,
                            clock::layout_aspect(card_rect),
                            &cfg,
                            false,
                            &input,
                            CornerRadius::same(24),
                            BentoSurfaceRole::PrimaryContainer,
                        );
                    });
                },
            );
            let has_text = |needle: &str| -> bool {
                fn walk(shape: &Shape, needle: &str) -> bool {
                    match shape {
                        Shape::Text(ts) => ts.galley.job.text.contains(needle),
                        Shape::Vec(v) => v.iter().any(|s| walk(s, needle)),
                        _ => false,
                    }
                }
                out.shapes.iter().any(|cs| walk(&cs.shape, needle))
            };
            assert!(
                has_text(&expected_date),
                "{style:?} must display formatted date '{expected_date}'"
            );
            assert!(
                has_text(expected_greeting),
                "{style:?} must display greeting '{expected_greeting}'"
            );
            if !clock::is_frameless(style) {
                let glyphs: Vec<_> = out
                    .shapes
                    .iter()
                    .filter_map(|shape| match &shape.shape {
                        Shape::Text(text) => Some((
                            text.galley.job.text.as_str(),
                            text.galley.mesh_bounds.translate(text.pos.to_vec2()),
                        )),
                        _ => None,
                    })
                    .collect();
                let date = glyphs
                    .iter()
                    .find(|(text, _)| *text == expected_date)
                    .unwrap()
                    .1;
                let greeting = glyphs
                    .iter()
                    .find(|(text, _)| *text == expected_greeting)
                    .unwrap()
                    .1;
                let safe = card_rect.shrink2(vec2(16.32, 10.8));
                assert!(safe.contains_rect(date), "{style:?}: date {date:?} outside {safe:?}");
                assert!(safe.contains_rect(greeting), "{style:?}: greeting {greeting:?} outside {safe:?}");
                if clock::condensed_split_tier(card_rect) == clock::CondensedSplitTier::WideLandscape
                    && style == ClockStyle::CondensedSplit
                {
                    assert!((date.left() - greeting.left()).abs() < 0.5);
                    assert!(!out.shapes.iter().any(|entry| matches!(&entry.shape,
                        Shape::Rect(pill) if pill.rect.width() < card_rect.width() && pill.rect.contains_rect(date)
                    )));
                } else {
                    let date_text = out.shapes.iter().find_map(|entry| match &entry.shape {
                        Shape::Text(text) if text.galley.text() == expected_date => Some(text),
                        _ => None,
                    }).unwrap();
                    let pill = out.shapes.iter().find_map(|entry| match &entry.shape {
                        Shape::Rect(rect)
                            if (date.left() - rect.rect.left() - 8.0).abs() < 0.01
                                && rect.rect.contains(date.center()) => Some(rect.rect),
                        _ => None,
                    }).unwrap_or_else(|| panic!("{style:?} missing tight pill around date {date:?}"));
                    assert!((pill.height() - date_text.galley.size().y - 6.0).abs() < 0.01);
                    assert!((pill.right() - date.right() - 8.0).abs() < 0.01);
                    if style == ClockStyle::DualChamber && size == vec2(205.0, 175.0) {
                        assert!(!date_text.galley.elided);
                        assert!(date_text.galley.job.sections[0].format.font_id.size >= 13.5);
                    }
                }
                for &(text, bounds) in &glyphs {
                    if text != expected_date && text != expected_greeting {
                        if style == ClockStyle::CondensedSplit
                            && clock::condensed_split_tier(card_rect) == clock::CondensedSplitTier::WideLandscape
                        {
                            assert!(
                                bounds.right() < date.left().min(greeting.left()),
                                "{style:?} wide 2-col at {size:?}: {text} at {bounds:?}, date {date:?}, greeting {greeting:?}"
                            );
                        } else {
                            assert!(bounds.top() > date.bottom() && bounds.bottom() < greeting.top(),
                                "{style:?} at {size:?}: {text} at {bounds:?}, date {date:?}, greeting {greeting:?}");
                        }
                    }
                }
            }
            let card_bg_rects: Vec<Rect> = out
                .shapes
                .iter()
                .filter_map(|cs| match &cs.shape {
                    Shape::Rect(rs)
                        if (rs.rect.width() - card_rect.width()).abs() < 1.0
                            && (rs.rect.height() - card_rect.height()).abs() < 1.0
                            && rs.fill != Color32::TRANSPARENT =>
                    {
                        Some(rs.rect)
                    }
                    _ => None,
                })
                .collect();
            if clock::is_frameless(style) {
                assert!(
                    card_bg_rects.is_empty(),
                    "{style:?} must render frameless without outer card box"
                );
            } else {
                assert_eq!(
                    card_bg_rects.len(),
                    1,
                    "{style:?} must paint exactly one full-bleed card rect"
                );
            }
        }
    }

    #[test]
    fn edit_mode_exits_on_escape_and_paints_aligned_resize_grips_only_for_hovered_widget() {
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let palette = generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let canvas = Rect::from_min_size(pos2(24.0, 24.0), vec2(720.0, 480.0));
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 560.0));
        let w0 = M3eWidgetPlacement { id: WIDGET_CLOCK.to_owned(), col: 0, row: 0, w: 4, h: 4, visible: true };
        let w1 = M3eWidgetPlacement { id: WIDGET_STATS.to_owned(), col: 6, row: 0, w: 4, h: 4, visible: true };
        let rect0 = grid_cell_rect(canvas, &w0);
        let mut cfg = M3eConfig { bento_widgets: vec![w0.clone(), w1], ..M3eConfig::default() };
        let mut bento = BentoState { edit_mode: true, ..BentoState::default() };

        let collect_grips = |shapes: &[egui::epaint::ClippedShape]| -> Vec<Pos2> {
            shapes
                .iter()
                .filter_map(|cs| match &cs.shape {
                    Shape::Circle(c) if (c.radius - 6.0).abs() < 0.1 => Some(c.center),
                    _ => None,
                })
                .collect()
        };

        // 1) Pointer away from all tiles: zero resize grips painted.
        let mut out = BentoRenderOutput::default();
        let frame_away = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                events: vec![egui::Event::PointerMoved(pos2(790.0, 550.0))],
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    render_dot_grid_edit_overlays(ui, canvas, CornerRadius::same(24), &mut cfg, &mut bento, &palette, &mut out);
                });
            },
        );
        assert!(collect_grips(&frame_away.shapes).is_empty(), "must not paint grips when no widget is hovered");

        // 2) Pointer at tile center (far from all edges/corners): zero grips painted.
        let frame_center = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                events: vec![egui::Event::PointerMoved(rect0.center())],
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    render_dot_grid_edit_overlays(ui, canvas, CornerRadius::same(24), &mut cfg, &mut bento, &palette, &mut out);
                });
            },
        );
        assert!(
            collect_grips(&frame_center.shapes).is_empty(),
            "hovering the center of a tile must hide all 8 resize handles"
        );

        // 3) Per-handle proximity hover: moving near each handle reveals at most 1 matching grip.
        for handle in ResizeHandle::ALL {
            let expected = handle.grip_center(rect0);
            let probe = expected.lerp(rect0.center(), 0.05);
            let frame_handle = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events: vec![egui::Event::PointerMoved(probe)],
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        render_dot_grid_edit_overlays(ui, canvas, CornerRadius::same(24), &mut cfg, &mut bento, &palette, &mut out);
                    });
                },
            );
            let grips = collect_grips(&frame_handle.shapes);
            assert_eq!(
                grips.len(),
                1,
                "per-handle proximity hover near {handle:?} must reveal exactly 1 handle, got {}",
                grips.len()
            );
            assert!(
                (grips[0] - expected).length() < 0.1,
                "expected single grip at {expected:?} for {handle:?}, got {:?}",
                grips[0]
            );
        }

        // 4) Key::Escape exits Edit Mode cleanly and cancels any active drag/resize preview.
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let audio = sample_audio(false, false);
        let dsp = AudioDspConfig::default();
        let liked_ids = HashSet::new();
        let feed = HomeFeedState::default();
        let downloads = DownloadsUiState::default();
        let stats = ListeningStatsSnapshot::default();
        let mut seek_wheel = SeekWheel::default();
        let mut volume_wheel = VolumeWheel::default();
        bento.edit_drag = Some(EditDrag::Resize {
            widget_idx: 0,
            handle: ResizeHandle::BottomRight,
            press_origin: rect0.right_bottom(),
            preview: w0,
            reflow_preview: None,
        });
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                events: vec![egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: Some(egui::Key::Escape),
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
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
                            home_feed: &feed,
                            downloads: &downloads,
                            listening_stats: &stats,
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
                        },
                    );
                });
            },
        );
        assert!(!bento.edit_mode, "Key::Escape must exit Bento Edit Mode");
        assert!(bento.edit_drag.is_none(), "Key::Escape must clear active drag/resize preview");
    }

    #[test]
    fn listening_stats_compacts_flush_to_row_zero_and_player_has_mini_player_button() {
        let mut widgets = vec![
            placement(WIDGET_HERO_ART, 0, 0, 6, 4),
            placement(WIDGET_PLAYER_CONTROLS, 0, 4, 6, 4),
            placement(WIDGET_STATS, 6, 3, 6, 2),
        ];
        compact_vertical_gaps(&mut widgets);
        let hero = widgets.iter().find(|w| w.id == WIDGET_HERO_ART).unwrap();
        let stats = widgets.iter().find(|w| w.id == WIDGET_STATS).unwrap();
        assert_eq!(stats.row, 0, "Listening Stats must compact upward when space above is empty");
        let canvas = Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 760.0));
        assert_eq!(
            grid_cell_rect(canvas, stats).top(),
            grid_cell_rect(canvas, hero).top()
        );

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
        let stats_snap = ListeningStatsSnapshot::default();
        let cfg = M3eConfig::default();
        let mut bento = BentoState::default();
        let mut seek_wheel = SeekWheel::default();
        let mut volume_wheel = VolumeWheel::default();
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let card_r = CornerRadius::same(28);
        let role = BentoSurfaceRole::SurfaceContainer;

        let mut render_player = |card_rect, t: f64, events: Vec<egui::Event>| {
            let mut out = BentoRenderOutput::default();
            let full = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900.0, 360.0))),
                    time: Some(t),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        render_player_card(
                            ui,
                            card_rect,
                            4,
                            &cfg,
                            &mut bento,
                            &mut BentoRenderInput {
                                audio: &audio,
                                dsp: &dsp,
                                liked_ids: &liked_ids,
                                liked_tracks: &[],
                                history: &[],
                                home_feed: &home_feed,
                                downloads: &downloads,
                                listening_stats: &stats_snap,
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
                            },
                            card_r,
                            role,
                            &mut out,
                        );
                    });
                },
            );
            (out, full)
        };

        for (index, (size, button_dim)) in [
            (vec2(520.0, 240.0), 34.0_f32),
            (vec2(560.0, 150.0), 30.0),
        ].into_iter().enumerate() {
            let card_rect = Rect::from_min_size(pos2(20.0, 20.0), size);
            let t = 0.016 + index as f64 * 0.064;
            let (_, frame) = render_player(card_rect, t, Vec::new());
            let mut utility: Vec<_> = frame.shapes.iter().filter_map(|entry| match &entry.shape {
                Shape::Rect(button)
                    if button.fill == palette.surface_container_high
                        && (button.rect.size() - Vec2::splat(button_dim)).length() < 0.5
                        && button.rect.center().x > card_rect.center().x =>
                {
                    Some(button.rect)
                }
                _ => None,
            }).collect();
            utility.sort_by(|a, b| a.left().total_cmp(&b.left()));
            let [mini, queue] = utility.as_slice() else {
                panic!("expected only Mini Player and Queue on the right for {size:?}, got {utility:?}");
            };
            assert!(mini.right() < queue.left());
            assert_eq!(mini.center().y, queue.center().y);
            assert!(mini.center().y > card_rect.center().y);
            if button_dim == 30.0 {
                assert!(frame.shapes.iter().any(|entry| matches!(&entry.shape, Shape::Text(text)
                    if text.galley.text().ends_with('%')
                        && text.pos.x + text.galley.size().x < mini.left()
                        && (text.pos.y + text.galley.size().y * 0.5 - mini.center().y).abs() < 2.0
                )), "wide volume must be inline immediately before Mini Player");
            }
            let click_pos = mini.center();
            let mut triggered = false;
            for (phase, pressed) in [true, false].into_iter().enumerate() {
                let (out, _) = render_player(card_rect, t + 0.016 * (phase + 1) as f64, vec![
                    egui::Event::PointerMoved(click_pos),
                    egui::Event::PointerButton {
                        pos: click_pos, button: egui::PointerButton::Primary, pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ]);
                triggered |= out.player_actions.toggle_mini_player;
                assert!(!out.player_actions.toggle_now_playing && !out.player_actions.toggle_queue_drawer);
            }
            assert!(triggered, "inline Mini Player button in {size:?} must toggle Mini Player");
        }

        for (index, (size, button_dim)) in [
            (vec2(520.0, 240.0), 34_u8),
            (vec2(560.0, 150.0), 30),
            (vec2(310.0, 280.0), 28),
        ]
        .into_iter()
        .enumerate()
        {
            let card_rect = Rect::from_min_size(pos2(20.0, 20.0), size);
            let time = 0.3 + index as f64 * 0.5;
            let (_, frame) = render_player(card_rect, time, vec![egui::Event::PointerGone]);
            let full = button_dim / 2;
            let find = |corner_radius| {
                frame
                    .shapes
                    .iter()
                    .find_map(|entry| match &entry.shape {
                        Shape::Rect(button)
                            if button.fill == palette.surface_container_high
                                && button.corner_radius == corner_radius
                                && button.rect.size() == Vec2::splat(f32::from(button_dim)) =>
                        {
                            Some(button.rect)
                        }
                        _ => None,
                    })
                    .expect("connected action segment")
            };
            let like = find(CornerRadius {
                nw: full,
                ne: 6,
                sw: full,
                se: 6,
            });
            let more = find(CornerRadius {
                nw: 6,
                ne: full,
                sw: 6,
                se: full,
            });
            assert_eq!(more.left() - like.right(), 2.0);
            assert_eq!(more.top(), like.top());

            let click = |pos, pressed| {
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ]
            };
            let _ = render_player(card_rect, time + 0.016, click(more.center(), true));
            let (out, _) = render_player(card_rect, time + 0.032, click(more.center(), false));
            assert!(!out.player_actions.toggle_now_playing);
            let mut settled = egui::FullOutput::default();
            for frame in 3..=16 {
                settled = render_player(card_rect, time + f64::from(frame) * 0.016, Vec::new()).1;
            }
            let text = collect_text(&settled.shapes);
            for action in [
                "Play next",
                "Add to queue",
                "Go to artist",
                "Copy link",
                "Open on SoundCloud",
                "Download",
            ] {
                assert!(
                    text.contains(action),
                    "missing {action} in the {size:?} Vibe menu"
                );
            }
            assert!(
                settled
                    .shapes
                    .iter()
                    .any(|entry| matches!(&entry.shape, Shape::Rect(button)
                        if button.rect == more && button.corner_radius == CornerRadius::same(full)
                            && button.fill.is_opaque()
                    )),
                "the open More button must settle into a full pill"
            );
            let play_next = settled
                .shapes
                .iter()
                .find_map(|entry| match &entry.shape {
                    Shape::Text(text) if text.galley.text() == "Play next" => {
                        Some(text.pos + text.galley.size() * 0.5)
                    }
                    _ => None,
                })
                .expect("Play next menu item");
            let _ = render_player(card_rect, time + 0.272, click(play_next, true));
            let (out, _) = render_player(card_rect, time + 0.288, click(play_next, false));
            assert_eq!(
                out.view_actions.play_next.as_ref().map(|track| track.id),
                Some(77)
            );
        }
    }

    #[test]
    fn multi_role_bento_emits_distinct_primary_secondary_tertiary_for_rainbow_and_fruit_salad() {
        let all_widgets = vec![
            placement(WIDGET_HERO_ART, 0, 0, 4, 4),
            placement(WIDGET_PLAYER_CONTROLS, 0, 4, 5, 4),
            placement(WIDGET_QUICK_PICKS, 4, 0, 4, 2),
            placement(WIDGET_CLOCK, 4, 2, 4, 2),
            placement(WIDGET_UP_NEXT, 8, 0, 4, 5),
            placement(WIDGET_STATS, 5, 4, 3, 4),
            placement(WIDGET_HEATMAP, 8, 5, 4, 2),
            placement(WIDGET_NOTE, 8, 7, 4, 1),
        ];
        let bal = solve_bento_surface_roles(&all_widgets, M3eBentoColorStrategy::Balanced, None);
        assert_eq!(bal[WIDGET_CLOCK], BentoSurfaceRole::SecondaryContainer);
        assert_eq!(bal[WIDGET_NOTE], BentoSurfaceRole::TertiaryContainer);

        for scheme in [M3eColorScheme::Rainbow, M3eColorScheme::FruitSalad] {
            for is_dark in [true, false] {
                let p = generate_palette([110, 92, 224], scheme, M3eContrast::Standard, is_dark);
                let clock_bg = bal[WIDGET_CLOCK].resolve(&p).0;
                let note_bg = bal[WIDGET_NOTE].resolve(&p).0;
                let stats_tones = stats_tile_tones(&p, is_dark);
                let primary_bg = stats_tones[0].0;
                assert_ne!(
                    primary_bg, clock_bg,
                    "{scheme:?} (dark={is_dark}): primary and secondary roles must be distinct"
                );
                assert_ne!(
                    clock_bg, note_bg,
                    "{scheme:?} (dark={is_dark}): secondary and tertiary roles must be distinct"
                );
                assert_ne!(
                    primary_bg, note_bg,
                    "{scheme:?} (dark={is_dark}): primary and tertiary roles must be distinct"
                );
                for (bg, fg) in stats_tones {
                    let decor = stats_tile_decor_fill(bg, fg, is_dark);
                    assert_ne!(decor, bg, "stats organic decor must be visibly distinct from tile bg");
                    assert!(
                        contrast_ratio(fg, decor) >= 4.5,
                        "stats text contrast over organic decor must remain >= 4.5 for {scheme:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn light_bento_cards_and_stats_decor_use_clear_tonal_colors() {
        use super::super::color::{M3eColorPreset, palette_for_preset};

        let widgets = [
            placement(WIDGET_PLAYER_CONTROLS, 0, 0, 4, 3),
            placement(WIDGET_QUICK_PICKS, 4, 0, 4, 3),
            placement(WIDGET_UP_NEXT, 8, 0, 4, 3),
            placement(WIDGET_HEATMAP, 0, 3, 6, 3),
            placement(WIDGET_STATS, 6, 3, 6, 3),
        ];
        for preset in [M3eColorPreset::Indigo, M3eColorPreset::OceanBlue, M3eColorPreset::Emerald, M3eColorPreset::Coral] {
            let palette = palette_for_preset(preset, M3eColorScheme::Expressive, M3eContrast::Standard, false);
            assert_eq!(palette.surface_container_lowest, Color32::WHITE);
            assert!(contrast_ratio(palette.surface_container_low, palette.surface_container_highest) >= 1.15);
            for strategy in [M3eBentoColorStrategy::Balanced, M3eBentoColorStrategy::Expressive, M3eBentoColorStrategy::CalmTonal] {
                let roles = solve_bento_surface_roles(&widgets, strategy, Some(&palette));
                for (id, role) in roles {
                    let (fill, ink, _) = role.resolve(&palette);
                    assert!(is_light_card_fill(fill), "{preset:?} {id} used {fill:?}");
                    assert!(contrast_ratio(ink, fill) >= 4.5);
                }
            }
            for (bg, fg) in stats_tile_tones(&palette, false) {
                let decor = stats_tile_decor_fill(bg, fg, false);
                let separation = contrast_ratio(decor, bg);
                assert!(separation >= 1.60, "{preset:?} decor separation {separation:.2}");
                assert!(contrast_ratio(fg, decor) >= 4.5);
            }
        }
    }

    #[test]
    fn narrow_heatmap_header_separates_title_and_streak_in_both_languages() {
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let palette = generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        for (lang, title) in [
            (AppLanguage::En, "Activity"),
            (AppLanguage::Vi, "Hoạt động"),
        ] {
            for edit_inset in [0.0, 26.0] {
                let out = ctx.run(egui::RawInput::default(), |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        paint_heatmap_header(
                            ui,
                            164.0,
                            edit_inset,
                            lang,
                            5,
                            palette.on_surface,
                            &palette,
                        );
                    });
                });
                let title_rect = out
                    .shapes
                    .iter()
                    .find_map(|cs| match &cs.shape {
                        Shape::Text(text) if text.galley.job.text == title => Some(
                            text.galley
                                .mesh_bounds
                                .translate(text.pos.to_vec2())
                                .intersect(cs.clip_rect),
                        ),
                        _ => None,
                    })
                    .expect("compact heatmap title");
                let pill = out
                    .shapes
                    .iter()
                    .find_map(|cs| match &cs.shape {
                        Shape::Rect(rect) if rect.fill == palette.primary_container => {
                            Some(rect.rect)
                        }
                        _ => None,
                    })
                    .expect("streak pill");
                assert!(title_rect.is_positive() && pill.left() - title_rect.right() >= 8.0);
            }
        }
    }

    #[test]
    fn persisted_heatmap_ranges_still_round_trip() {
        for range in [HeatmapRange::W4, HeatmapRange::W8, HeatmapRange::W16] {
            let config = M3eConfig { heatmap_range: range, ..Default::default() };
            let saved = serde_json::to_string(&config).unwrap();
            assert_eq!(serde_json::from_str::<M3eConfig>(&saved).unwrap().heatmap_range, range);
        }
        assert_eq!(serde_json::from_str::<M3eConfig>("{}").unwrap().heatmap_range, HeatmapRange::W16);
    }

    #[test]
    fn heatmap_fits_complete_fixed_size_weeks_in_three_row_cards() {
        let radius = 32.0;
        for (canvas_w, cols, expected_weeks) in [(812.0, 2, 4), (912.0, 6, 20), (1232.0, 12, 52)] {
            let canvas_h = heatmap_min_canvas_height(canvas_w, CornerRadius::same(32));
            let canvas = Rect::from_min_size(Pos2::ZERO, vec2(canvas_w, canvas_h));
            let card = grid_cell_rect(canvas, &placement(WIDGET_HEATMAP, 0, 0, cols, 3));
            let inner = card.shrink2(vec2(optical_safe_pad_x(radius), optical_safe_pad_y(radius)));
            let avail = Rect::from_min_max(
                inner.min + vec2(0.0, BENTO_HEADER_H + HEATMAP_HEADER_GAP),
                inner.max,
            );
            let (grid, weeks) = heatmap_grid(avail);
            assert_eq!(weeks, expected_weeks);
            assert!(avail.height() >= 155.0);
            assert!(avail.contains_rect(grid));
            assert_eq!(grid.center(), avail.center());
            let cells: Vec<_> = heatmap_cells(grid, weeks).collect();
            assert_eq!(cells.len(), weeks * 7);
            assert_eq!(cells[0].union(*cells.last().unwrap()), grid);
            for (index, cell) in cells.iter().enumerate() {
                assert_eq!(cell.size(), vec2(16.0, 16.0));
                assert_eq!(
                    cell.min - grid.min,
                    vec2((index / 7) as f32 * 20.0, (index % 7) as f32 * 20.0),
                );
            }
        }
    }

    #[test]
    fn saved_heatmaps_grow_to_three_rows_without_resetting_other_widgets() {
        assert_eq!(widget_bounds(WIDGET_HEATMAP).min_h, 3);
        assert_eq!(default_widget_size(WIDGET_HEATMAP), (6, 3));
        for old_h in [1, 2] {
            let hero = placement(WIDGET_HERO_ART, 0, 0, 4, 4);
            let player = placement(WIDGET_PLAYER_CONTROLS, 8, 5, 4, 3);
            let mut config = M3eConfig {
                bento_widgets: vec![
                    hero.clone(),
                    player.clone(),
                    placement(WIDGET_HEATMAP, 8, 5 - old_h, 4, old_h),
                ],
                show_heatmap_widget: true,
                show_queue_widget: false,
                show_recent_widget: false,
                ..Default::default()
            };
            ensure_valid_widgets(&mut config);
            assert!(config.bento_widgets.contains(&hero));
            assert!(config.bento_widgets.contains(&player));
            let idx = config.bento_widgets.iter().position(|w| w.id == WIDGET_HEATMAP).unwrap();
            let heatmap = &config.bento_widgets[idx];
            assert!(heatmap.visible);
            assert_eq!(heatmap.h, 3);
            assert!(!overlaps_other(&config.bento_widgets, idx, heatmap));
        }
    }

    #[test]
    fn heatmap_weeks_run_monday_to_sunday_with_current_week_last() {
        let current_monday = days_from_civil(2026, 12, 28);
        for weeks in [4, 10, 52] {
            for weekday in 0..7 {
                let first_day = heatmap_first_day(current_monday + weekday, weeks);
                assert_eq!((first_day + 3).rem_euclid(7), 0);
                assert_eq!(civil_from_days(first_day + (weeks * 7 - 1) as i64), (2027, 1, 3));
            }
        }
    }

    #[test]
    fn ensure_valid_widgets_preserves_user_placed_lower_row_widgets() {
        let mut cfg = M3eConfig {
            show_stats_widget: true,
            show_queue_widget: false,
            show_recent_widget: false,
            ..Default::default()
        };
        cfg.bento_widgets = vec![
            placement(WIDGET_HERO_ART, 0, 0, 6, 4),
            placement(WIDGET_PLAYER_CONTROLS, 0, 4, 6, 4),
            placement(WIDGET_STATS, 6, 4, 6, 2),
        ];
        ensure_valid_widgets(&mut cfg);
        let stats = cfg
            .bento_widgets
            .iter()
            .find(|w| w.id == WIDGET_STATS)
            .expect("stats placement");
        assert!(stats.visible);
        assert_eq!(stats.row, 4, "ensure_valid_widgets must not pull lower-row widgets back to row 0");
        assert_eq!(stats.col, 6);
    }

    #[test]
    fn listening_stats_tiles_keep_identical_rects_in_edit_and_done_modes() {
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let palette = generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let mut cfg = M3eConfig {
            show_stats_widget: true,
            show_queue_widget: false,
            show_recent_widget: false,
            ..Default::default()
        };
        cfg.bento_widgets = vec![
            placement(WIDGET_HERO_ART, 0, 0, 6, 4),
            placement(WIDGET_PLAYER_CONTROLS, 0, 4, 6, 4),
            placement(WIDGET_STATS, 6, 0, 6, 3),
        ];
        let stats_snap = ListeningStatsSnapshot::default();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(980.0, 620.0));
        let card_r = card_corner_radius(&cfg);

        let stage = screen.shrink2(vec2(BENTO_OUTER_MARGIN_X, BENTO_OUTER_MARGIN_Y));
        let canvas = bento_canvas_rect(stage);
        let placement_stats = cfg.bento_widgets.iter().find(|w| w.id == WIDGET_STATS).unwrap();
        let stats_cell = grid_cell_rect(canvas, placement_stats);
        assert_eq!(stats_grid_dims(stats_cell, card_r), (2, 2));

        let mut tile_layout = |edit_mode: bool| {
            let mut bento = BentoState {
                edit_mode,
                ..Default::default()
            };
            let audio = sample_audio(false, false);
            let dsp = AudioDspConfig::default();
            let liked_ids = HashSet::new();
            let home_feed = HomeFeedState::default();
            let downloads = DownloadsUiState::default();
            let mut seek_wheel = SeekWheel::default();
            let mut volume_wheel = VolumeWheel::default();
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ctx, |ui| {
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
                                    listening_stats: &stats_snap,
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
                                },
                            );
                        });
                },
            );
            let tones = stats_tile_tones(&palette, true);
            let mut tile_rects = Vec::new();
            for cs in &out.shapes {
                if let Shape::Rect(rs) = &cs.shape {
                    if stats_cell.contains_rect(rs.rect)
                        && rs.rect.width() < stats_cell.width() - 20.0
                        && tones.iter().any(|(bg, _)| *bg == rs.fill)
                        && rs.rect.width() > 40.0
                        && rs.rect.height() > 24.0
                    {
                        tile_rects.push(rs.rect);
                    }
                }
            }
            assert_eq!(tile_rects.len(), 4, "expected 4 stats tiles (edit_mode={edit_mode})");
            tile_rects
        };

        assert_eq!(tile_layout(false), tile_layout(true));
    }

    #[test]
    fn hero_art_zone_emits_no_block_decor_and_allows_unclipped_shadow() {
        let ctx = egui::Context::default();
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let palette = generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let config = M3eConfig {
            block_decor_level: M3eBlockDecorLevel::Expressive,
            block_decor_seed: 42,
            ..M3eConfig::default()
        };
        let mut bento = BentoState::default();
        let audio = sample_audio(false, false);
        let dsp = AudioDspConfig::default();
        let liked_ids = HashSet::new();
        let liked_tracks = Vec::new();
        let history = Vec::new();
        let home_feed = HomeFeedState::default();
        let downloads = DownloadsUiState::default();
        let stats = ListeningStatsSnapshot::default();
        let mut seek_wheel = SeekWheel::default();
        let mut volume_wheel = VolumeWheel::default();
        let mut out = BentoRenderOutput::default();
        let placement = placement(WIDGET_HERO_ART, 0, 0, 6, 4);
        let zone = Rect::from_min_size(pos2(40.0, 40.0), vec2(320.0, 280.0));
        let mut run_disc = |level: M3eBlockDecorLevel| {
            let cfg = M3eConfig {
                block_decor_level: level,
                block_decor_seed: 42,
                ..M3eConfig::default()
            };
            let mut input = BentoRenderInput {
                audio: &audio,
                dsp: &dsp,
                liked_ids: &liked_ids,
                liked_tracks: &liked_tracks,
                history: &history,
                home_feed: &home_feed,
                downloads: &downloads,
                listening_stats: &stats,
                artwork: &mut artwork,
                seek_wheel: &mut seek_wheel,
                volume_wheel: &mut volume_wheel,
                wheel_target_ms: None,
                queue_drawer_open: false,
                palette: &palette,
                lang: AppLanguage::En,
                is_dark: true,
                arrive_active: false,
                window_visible_unminimized: true,
            };
            let frame = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(600.0, 500.0))),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        render_living_album_disc(
                            ui, zone, [placement.w, placement.h], &cfg, &mut bento, &mut input, &mut out,
                        );
                    });
                },
            );
            frame.shapes.iter().filter(|cs| matches!(cs.shape, Shape::Mesh(_))).count()
        };
        let off_meshes = run_disc(M3eBlockDecorLevel::Off);
        let expr_meshes = run_disc(M3eBlockDecorLevel::Expressive);
        let _ = config;
        assert_eq!(
            expr_meshes, off_meshes,
            "WIDGET_HERO_ART must emit zero block decor meshes (off={off_meshes}, expressive={expr_meshes})"
        );
    }

    #[test]
    fn heatmap_hover_uses_tonal_fill_with_zero_rect_stroke() {
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let palette = generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let cfg = M3eConfig { heatmap_range: HeatmapRange::W16, ..Default::default() };
        let audio = sample_audio(false, false);
        let dsp = AudioDspConfig::default();
        let liked_ids = HashSet::new();
        let liked_tracks = Vec::new();
        let history = Vec::new();
        let home_feed = HomeFeedState::default();
        let downloads = DownloadsUiState::default();
        let stats = ListeningStatsSnapshot::default();
        let mut seek_wheel = SeekWheel::default();
        let mut volume_wheel = VolumeWheel::default();
        let zone = Rect::from_min_size(pos2(20.0, 20.0), vec2(440.0, 220.0));
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(600.0, 400.0));

        let mut run = |hover: Option<Pos2>| {
            let input = BentoRenderInput {
                audio: &audio,
                dsp: &dsp,
                liked_ids: &liked_ids,
                liked_tracks: &liked_tracks,
                history: &history,
                home_feed: &home_feed,
                downloads: &downloads,
                listening_stats: &stats,
                artwork: &mut artwork,
                seek_wheel: &mut seek_wheel,
                volume_wheel: &mut volume_wheel,
                wheel_target_ms: None,
                queue_drawer_open: false,
                palette: &palette,
                lang: AppLanguage::En,
                is_dark: true,
                arrive_active: false,
                window_visible_unminimized: true,
            };
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events: hover.into_iter().map(egui::Event::PointerMoved).collect(),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        render_heatmap_widget(
                            ui,
                            zone,
                            &cfg,
                            false,
                            None,
                            &input,
                            CornerRadius::same(20),
                            BentoSurfaceRole::SurfaceContainerLow,
                        );
                    });
                },
            )
        };

        let idle_frame = run(None);
        assert!(!idle_frame.shapes.iter().any(|entry| {
            matches!(&entry.shape, Shape::Text(text)
                if matches!(text.galley.job.text.as_str(), "Listened" | "Active days" | "Peak day"))
        }));
        let cells: Vec<_> = idle_frame
            .shapes
            .iter()
            .filter_map(|cs| match &cs.shape {
                Shape::Rect(rs)
                    if zone.contains_rect(rs.rect)
                        && rs.rect.size() == vec2(16.0, 16.0)
                        && rs.corner_radius == CornerRadius::same(4) =>
                {
                    assert!(cs.clip_rect.contains_rect(rs.rect));
                    Some((rs.rect, rs.fill))
                }
                _ => None,
            })
            .collect();
        assert_eq!(cells.len(), 20 * 7);
        let (cell_rect, idle_fill) = cells[0];
        let grid = cell_rect.union(cells.last().unwrap().0);
        assert_eq!(grid.size(), vec2(396.0, 136.0));
        assert_eq!(grid.center().x, zone.center().x);

        let hover_frame = run(Some(cell_rect.center()));
        let mut saw_cell = false;
        for cs in &hover_frame.shapes {
            if let Shape::Rect(rs) = &cs.shape {
                if (rs.rect.min - cell_rect.min).length() < 0.5
                    && (rs.rect.max - cell_rect.max).length() < 0.5
                {
                    assert_eq!(
                        rs.stroke.width, 0.0,
                        "hovered heatmap cell must emit zero rect_stroke (Rule D)"
                    );
                    assert_eq!(
                        rs.fill,
                        mix_rgb(idle_fill, palette.on_surface, 0.14),
                        "hovered heatmap cell must apply tonal hover fill"
                    );
                    saw_cell = true;
                }
            }
        }
        assert!(saw_cell, "expected hovered heatmap cell fill shape");
    }
}
