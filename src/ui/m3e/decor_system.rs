//! Wave UI-2c.3 App-Wide Block Decor System & Pure-Tonal Player Surface Helpers.
//!
//! - `Default` mode: curated canonical corner shapes across cards + 4 smooth cubic-Bézier
//!   semantic representational M3E vector icons on Listening Stats tiles (`Today` Headphones,
//!   `Week` Audio Waveform, `Streak` Flame, `Tracks` Music Note).
//! - `Random` mode: deterministic `(block_decor_seed, block_id)` hashing selects BOTH a
//!   randomized `M3eShapeKind` AND a randomized `BlockDecorAnchor` (`TopRight`, `BottomRight`,
//!   `TopLeft`, `BottomLeft`, `EdgeMid`) with safe text-contrast opacity.
//! - Pure-tonal `AlbumArtTonal` backdrop painter shared by Focus View & Mini Player
//!   (zero blur shaders, strict D3D11 UNORM colors).

use std::sync::OnceLock;

use bong::config::{AppLanguage, BlockDecorMode, M3eConfig, PlayerSurfaceBgMode};
use egui::{Color32, CornerRadius, Painter, Pos2, Rect, Shape, pos2, vec2};

use crate::ui::artwork::{ArtworkCache, oklch_to_color, rgb_to_oklch};
use crate::ui::color::{mix_rgb, unorm_tint};
use crate::ui::i18n::tr;
use crate::ui::m3e::art_geometry::{AA_FEATHER_PX, PathSegment, Polygon, rounded_rect, sample_path};
use crate::ui::m3e::color::{M3ePalette, contrast_ratio, extract_dominant_seed};
use crate::ui::m3e::shapes::{M3eShapeKind, paint_rounded_clipped_shape_rotated};

/// Curated smooth cubic `MaterialShape` pool used in `BlockDecorMode::Random`.
pub const BLOCK_DECOR_SHAPE_POOL: [M3eShapeKind; 16] = [
    M3eShapeKind::Cookie4,
    M3eShapeKind::Cookie6Sided,
    M3eShapeKind::Cookie7,
    M3eShapeKind::Cookie9,
    M3eShapeKind::Cookie12,
    M3eShapeKind::Clover4,
    M3eShapeKind::Clover8,
    M3eShapeKind::SoftBurst,
    M3eShapeKind::Flower,
    M3eShapeKind::ClamShell,
    M3eShapeKind::Arch,
    M3eShapeKind::Puffy,
    M3eShapeKind::PuffyDiamond,
    M3eShapeKind::Sunny,
    M3eShapeKind::Pill,
    M3eShapeKind::Oval,
];

/// Anchor positions selectable across both curated defaults and `BlockDecorMode::Random`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BlockDecorAnchor {
    TopRight,
    BottomRight,
    TopLeft,
    BottomLeft,
    EdgeMid,
}

impl BlockDecorAnchor {
    pub const ALL: [Self; 5] = [
        Self::TopRight,
        Self::BottomRight,
        Self::TopLeft,
        Self::BottomLeft,
        Self::EdgeMid,
    ];

    /// Normalized `(x, y)` center inside a host rect for oversized corner/edge bleed.
    pub const fn normalized_center(self, flip_edge_left: bool) -> (f32, f32) {
        match self {
            Self::TopRight => (0.86, 0.16),
            Self::BottomRight => (0.86, 0.84),
            Self::TopLeft => (0.14, 0.16),
            Self::BottomLeft => (0.14, 0.84),
            Self::EdgeMid => {
                if flip_edge_left {
                    (0.08, 0.50)
                } else {
                    (0.92, 0.50)
                }
            }
        }
    }

    /// Returns `true` when the anchor sits on the primary reading edge (attenuates decor alpha).
    pub const fn is_text_side(self) -> bool {
        matches!(self, Self::TopLeft | Self::BottomLeft)
    }
}

/// Resolved geometry and contrast scaling for a single decorated block.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResolvedBlockDecor {
    pub shape: M3eShapeKind,
    pub anchor: BlockDecorAnchor,
    pub rect: Rect,
    pub rotation_rad: f32,
    pub alpha_scale: f32,
}

/// Semantic categories for the 4 Listening Stats tiles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StatsDecorKind {
    Today,
    Week,
    Streak,
    Tracks,
}

impl StatsDecorKind {
    pub const fn block_id(self) -> &'static str {
        match self {
            Self::Today => "stats_today",
            Self::Week => "stats_week",
            Self::Streak => "stats_streak",
            Self::Tracks => "stats_tracks",
        }
    }

    pub const fn index(self) -> usize {
        match self {
            Self::Today => 0,
            Self::Week => 1,
            Self::Streak => 2,
            Self::Tracks => 3,
        }
    }
}

/// Bumps `config.block_decor_seed` (avoiding `0` after wrap) and switches mode to `Random`.
pub fn reroll_block_decor(config: &mut M3eConfig) {
    let next = config.block_decor_seed.wrapping_add(1);
    config.block_decor_seed = if next == 0 { 1 } else { next };
    config.block_decor_mode = BlockDecorMode::Random;
}

#[inline]
fn fnv1a_block_seed(block_id: &str, seed: u64) -> u64 {
    let mut h = 0xCBF2_9CE4_8422_2325_u64 ^ seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    for b in block_id.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01B3);
    }
    h
}

#[inline]
fn splitmix_next(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

#[inline]
fn splitmix_f32(state: &mut u64) -> f32 {
    ((splitmix_next(state) >> 40) as f32) / ((1u32 << 24) as f32)
}

/// Resolves the shape, anchor, rect, rotation, and text-safe opacity multiplier for any block.
pub fn resolve_block_decor(
    card_rect: Rect,
    block_id: &str,
    mode: BlockDecorMode,
    seed: u64,
    default_shape: M3eShapeKind,
    default_anchor: BlockDecorAnchor,
    default_rot: f32,
) -> ResolvedBlockDecor {
    let min_dim = card_rect.width().min(card_rect.height());
    let max_dim = card_rect.width().max(card_rect.height());
    match mode {
        BlockDecorMode::Default => {
            let dim_w = (max_dim * 0.58).clamp(112.0, max_dim * 0.72);
            let dim_h = (min_dim * 0.66).clamp(92.0, min_dim * 0.78);
            let (nx, ny) = default_anchor.normalized_center(false);
            let cx = card_rect.left() + card_rect.width() * nx;
            let cy = card_rect.top() + card_rect.height() * ny;
            ResolvedBlockDecor {
                shape: default_shape,
                anchor: default_anchor,
                rect: Rect::from_center_size(pos2(cx, cy), vec2(dim_w, dim_h)),
                rotation_rad: default_rot,
                alpha_scale: 1.0,
            }
        }
        BlockDecorMode::Random => {
            let mut rng = fnv1a_block_seed(block_id, seed);
            let shape = BLOCK_DECOR_SHAPE_POOL
                [(splitmix_next(&mut rng) as usize) % BLOCK_DECOR_SHAPE_POOL.len()];
            let anchor = BlockDecorAnchor::ALL
                [(splitmix_next(&mut rng) as usize) % BlockDecorAnchor::ALL.len()];
            let flip_edge_left = (splitmix_next(&mut rng) & 1) == 1;
            let scale = 0.54 + splitmix_f32(&mut rng) * 0.16;
            let dim_w = (max_dim * scale).clamp(112.0, max_dim * 0.72);
            let dim_h = (min_dim * (scale + 0.08)).clamp(92.0, min_dim * 0.78);
            let rot = (splitmix_f32(&mut rng) - 0.5) * 0.72;
            let (nx, ny) = anchor.normalized_center(flip_edge_left);
            let cx = card_rect.left() + card_rect.width() * nx;
            let cy = card_rect.top() + card_rect.height() * ny;
            let alpha_scale = if anchor.is_text_side() { 0.72 } else { 1.0 };
            ResolvedBlockDecor {
                shape,
                anchor,
                rect: Rect::from_center_size(pos2(cx, cy), vec2(dim_w, dim_h)),
                rotation_rad: rot,
                alpha_scale,
            }
        }
    }
}

/// Paints a resolved block decor shape clipped strictly to `(card_rect, card_r)`.
pub fn paint_resolved_block_decor(
    painter: &Painter,
    card_rect: Rect,
    card_r: CornerRadius,
    resolved: ResolvedBlockDecor,
    ink: Color32,
    base_alpha: f32,
) {
    let alpha = (base_alpha * resolved.alpha_scale).clamp(0.0, 0.14);
    if alpha <= 0.005 {
        return;
    }
    paint_rounded_clipped_shape_rotated(
        painter,
        resolved.rect,
        resolved.shape,
        resolved.rotation_rad,
        card_rect,
        card_r,
        unorm_tint(ink, alpha),
    );
}

/// Resolves the 3 clipped playbar decor meshes, preserving exact palette tint roles
/// (`primary 0.065`, `tertiary 0.055`, `secondary 0.05`).
pub fn resolve_playbar_decor_specs(
    left_host: Rect,
    right_host: Rect,
    mode: BlockDecorMode,
    seed: u64,
    palette: &M3ePalette,
) -> [(M3eShapeKind, Rect, f32, Color32, Rect); 3] {
    let canonical = [
        (
            M3eShapeKind::SoftBurst,
            Rect::from_center_size(
                pos2(left_host.left() + 68.0, left_host.bottom() - 8.0),
                vec2(92.0, 92.0),
            ),
            0.22_f32,
            unorm_tint(palette.primary, 0.065),
            left_host,
        ),
        (
            M3eShapeKind::Cookie9,
            Rect::from_center_size(
                pos2(right_host.right() - 62.0, right_host.top() + 10.0),
                vec2(88.0, 88.0),
            ),
            -0.31_f32,
            unorm_tint(palette.tertiary, 0.055),
            right_host,
        ),
        (
            M3eShapeKind::Clover4,
            Rect::from_center_size(
                pos2(right_host.left() + 92.0, right_host.bottom() - 6.0),
                vec2(70.0, 70.0),
            ),
            0.44_f32,
            unorm_tint(palette.secondary, 0.05),
            right_host,
        ),
    ];

    if mode == BlockDecorMode::Default {
        return canonical;
    }

    let specs = [
        ("playbar_0", left_host, 92.0_f32, canonical[0].3),
        ("playbar_1", right_host, 88.0_f32, canonical[1].3),
        ("playbar_2", right_host, 70.0_f32, canonical[2].3),
    ];

    specs.map(|(block_id, host, size, color)| {
        let mut rng = fnv1a_block_seed(block_id, seed);
        let shape = BLOCK_DECOR_SHAPE_POOL
            [(splitmix_next(&mut rng) as usize) % BLOCK_DECOR_SHAPE_POOL.len()];
        let anchor =
            BlockDecorAnchor::ALL[(splitmix_next(&mut rng) as usize) % BlockDecorAnchor::ALL.len()];
        let flip_edge_left = (splitmix_next(&mut rng) & 1) == 1;
        let (nx, ny) = anchor.normalized_center(flip_edge_left);
        let rot = (splitmix_f32(&mut rng) - 0.5) * 1.1;
        let center = pos2(
            host.left() + (host.width() * nx).clamp(28.0, (host.width() - 28.0).max(28.0)),
            host.top() + host.height() * ny,
        );
        (
            shape,
            Rect::from_center_size(center, vec2(size, size)),
            rot,
            color,
            host,
        )
    })
}

/// Picks a subtle tonal backdrop decor fill that strictly preserves `>= 4.5:1` contrast under `tile_fg`.
pub fn stats_tile_decor_fill(tile_bg: Color32, tile_fg: Color32, is_dark: bool) -> Color32 {
    let target_pole = if is_dark { Color32::WHITE } else { Color32::BLACK };
    for factor in [0.15_f32, 0.11, 0.08, 0.05] {
        let candidate = mix_rgb(tile_bg, tile_fg, factor);
        if contrast_ratio(tile_fg, candidate) >= 4.5 {
            return candidate;
        }
    }
    let alt = mix_rgb(tile_bg, target_pole, 0.08);
    if contrast_ratio(tile_fg, alt) >= 4.5 {
        alt
    } else {
        mix_rgb(
            tile_bg,
            if is_dark {
                Color32::BLACK
            } else {
                Color32::WHITE
            },
            0.10,
        )
    }
}

fn build_semantic_stats_polygons() -> [(Polygon, Rect); 4] {
    use PathSegment::Cubic;

    // 0: Today — Rounded sculptural Headphones (headband arch + twin plump earcups)
    let headphones = sample_path(
        [0.50, 0.05],
        &[
            Cubic([0.78, 0.05], [0.92, 0.24], [0.92, 0.49]),
            Cubic([0.96, 0.54], [0.98, 0.62], [0.98, 0.72]),
            Cubic([0.98, 0.88], [0.89, 0.96], [0.76, 0.95]),
            Cubic([0.66, 0.94], [0.60, 0.86], [0.60, 0.72]),
            Cubic([0.60, 0.61], [0.64, 0.53], [0.73, 0.51]),
            Cubic([0.73, 0.34], [0.64, 0.23], [0.50, 0.23]),
            Cubic([0.36, 0.23], [0.27, 0.34], [0.27, 0.51]),
            Cubic([0.36, 0.53], [0.40, 0.61], [0.40, 0.72]),
            Cubic([0.40, 0.86], [0.34, 0.94], [0.24, 0.95]),
            Cubic([0.11, 0.96], [0.02, 0.88], [0.02, 0.72]),
            Cubic([0.02, 0.62], [0.04, 0.54], [0.08, 0.49]),
            Cubic([0.08, 0.24], [0.22, 0.05], [0.50, 0.05]),
        ],
    );

    // 1: Week — Smooth 3-peak organic Audio Waveform / Rhythm Ribbon
    let waveform = sample_path(
        [0.03, 0.50],
        &[
            Cubic([0.03, 0.36], [0.10, 0.24], [0.19, 0.24]),
            Cubic([0.27, 0.24], [0.29, 0.40], [0.35, 0.40]),
            Cubic([0.40, 0.40], [0.41, 0.04], [0.50, 0.04]),
            Cubic([0.59, 0.04], [0.60, 0.40], [0.65, 0.40]),
            Cubic([0.71, 0.40], [0.73, 0.24], [0.81, 0.24]),
            Cubic([0.90, 0.24], [0.97, 0.36], [0.97, 0.50]),
            Cubic([0.97, 0.64], [0.90, 0.76], [0.81, 0.76]),
            Cubic([0.73, 0.76], [0.71, 0.60], [0.65, 0.60]),
            Cubic([0.60, 0.60], [0.59, 0.96], [0.50, 0.96]),
            Cubic([0.41, 0.96], [0.40, 0.60], [0.35, 0.60]),
            Cubic([0.29, 0.60], [0.27, 0.76], [0.19, 0.76]),
            Cubic([0.10, 0.76], [0.03, 0.64], [0.03, 0.50]),
        ],
    );

    // 2: Streak — Sculptural rounded M3E Flame / Spark
    let flame = sample_path(
        [0.54, 0.04],
        &[
            Cubic([0.67, 0.16], [0.76, 0.31], [0.77, 0.44]),
            Cubic([0.82, 0.39], [0.86, 0.34], [0.88, 0.40]),
            Cubic([0.94, 0.54], [0.92, 0.74], [0.78, 0.87]),
            Cubic([0.67, 0.96], [0.39, 0.98], [0.24, 0.87]),
            Cubic([0.08, 0.75], [0.06, 0.52], [0.19, 0.36]),
            Cubic([0.29, 0.23], [0.41, 0.14], [0.54, 0.04]),
        ],
    );

    // 3: Tracks — Rounded sculptural Eighth Music Note (oval notehead + stem + flowing flag)
    let music_note = sample_path(
        [0.48, 0.06],
        &[
            Cubic([0.59, 0.03], [0.70, 0.14], [0.81, 0.22]),
            Cubic([0.92, 0.30], [0.94, 0.46], [0.82, 0.48]),
            Cubic([0.74, 0.49], [0.66, 0.41], [0.58, 0.35]),
            Cubic([0.58, 0.49], [0.58, 0.62], [0.58, 0.72]),
            Cubic([0.58, 0.88], [0.41, 0.97], [0.23, 0.95]),
            Cubic([0.09, 0.93], [0.04, 0.82], [0.07, 0.70]),
            Cubic([0.11, 0.57], [0.27, 0.52], [0.43, 0.58]),
            Cubic([0.43, 0.43], [0.43, 0.25], [0.43, 0.14]),
            Cubic([0.43, 0.09], [0.45, 0.07], [0.48, 0.06]),
        ],
    );

    [headphones, waveform, flame, music_note].map(|pts| {
        let bounds = Rect::from_points(&pts);
        (Polygon::new(pts), bounds)
    })
}

/// Paints a Listening Stats tile's oversized rounded-clipped vector decor in either:
/// - `BlockDecorMode::Default`: smooth semantic cubic-Bézier icon (Headphones / Waveform / Flame / Note)
/// - `BlockDecorMode::Random`: deterministic `(seed, block_id)` shape + anchor across all 5 anchors.
#[allow(clippy::too_many_arguments)]
pub fn paint_stats_tile_decor(
    painter: &Painter,
    tile_rect: Rect,
    tile_r: CornerRadius,
    stat: StatsDecorKind,
    [tile_bg, tile_fg]: [Color32; 2],
    is_dark: bool,
    mode: BlockDecorMode,
    seed: u64,
) {
    let available = tile_rect.width() * 0.48;
    if available < 8.0 || tile_rect.height() < 24.0 {
        return;
    }
    let clip = rounded_rect(
        tile_rect,
        [tile_r.nw, tile_r.ne, tile_r.se, tile_r.sw].map(f32::from),
    );
    let fill = stats_tile_decor_fill(tile_bg, tile_fg, is_dark);

    match mode {
        BlockDecorMode::Default => {
            static SEMANTIC_POLYS: OnceLock<[(Polygon, Rect); 4]> = OnceLock::new();
            let polys = SEMANTIC_POLYS.get_or_init(build_semantic_stats_polygons);
            let (polygon, bounds) = &polys[stat.index()];
            let h = tile_rect.height();
            let left = tile_rect.right() - available;
            let right = tile_rect.right() + available * 0.27;
            let bottom = tile_rect.bottom() + (available * 0.23).min(h * 0.11);
            let ceiling = tile_rect.top() + h * 0.16 + 2.0 * AA_FEATHER_PX;
            let scale = ((right - left) / bounds.width()).min((bottom - ceiling) / bounds.height());
            let origin = pos2(right, bottom) - bounds.max.to_vec2() * scale;
            let mesh = polygon.mesh(|p| origin + p.to_vec2() * scale, &clip, fill);
            painter.add(Shape::mesh(mesh));
        }
        BlockDecorMode::Random => {
            let mut rng = fnv1a_block_seed(stat.block_id(), seed);
            let kind = BLOCK_DECOR_SHAPE_POOL
                [(splitmix_next(&mut rng) as usize) % BLOCK_DECOR_SHAPE_POOL.len()];
            let anchor = BlockDecorAnchor::ALL
                [(splitmix_next(&mut rng) as usize) % BlockDecorAnchor::ALL.len()];
            let flip_edge_left = (splitmix_next(&mut rng) & 1) == 1;
            let rot = (splitmix_f32(&mut rng) - 0.5) * 0.9;
            let (nx, ny) = anchor.normalized_center(flip_edge_left);

            let points: Vec<Pos2> = kind
                .polygon()
                .points
                .iter()
                .map(|&[x, y]| pos2(x, y))
                .collect();
            let raw_bounds = Rect::from_points(&points);
            let poly = Polygon::new(points);
            let raw_center = raw_bounds.center();
            let target_dim = (tile_rect.width().min(tile_rect.height()) * 0.86)
                .clamp(24.0, available * 1.18);
            let scale = target_dim / raw_bounds.width().max(raw_bounds.height()).max(0.01);
            let (sin_r, cos_r) = rot.sin_cos();
            let anchor_pos = pos2(
                tile_rect.left() + tile_rect.width() * nx,
                tile_rect.top() + tile_rect.height() * ny,
            );
            let fill = if anchor.is_text_side() {
                stats_tile_decor_fill(tile_bg, mix_rgb(tile_bg, tile_fg, 0.72), is_dark)
            } else {
                fill
            };
            let mesh = poly.mesh(
                |p| {
                    let d = (p - raw_center) * scale;
                    pos2(
                        anchor_pos.x + d.x * cos_r - d.y * sin_r,
                        anchor_pos.y + d.x * sin_r + d.y * cos_r,
                    )
                },
                &clip,
                fill,
            );
            painter.add(Shape::mesh(mesh));
        }
    }
}

/// Extracts the dominant cover seed RGB from `ArtworkCache` using MCU quantization, falling back
/// to the cached accent color if only that is available.
pub fn extract_cover_seed_from_artwork(artwork: &ArtworkCache, cover_url: &str) -> Option<[u8; 3]> {
    if let Some(small) = artwork.small_image(cover_url) {
        let w = small.size[0] as u32;
        let h = small.size[1] as u32;
        if w > 0 && h > 0 && !small.pixels.is_empty() {
            let mut rgba = Vec::with_capacity(small.pixels.len() * 4);
            for px in &small.pixels {
                rgba.extend_from_slice(&[px.r(), px.g(), px.b(), px.a()]);
            }
            return Some(extract_dominant_seed(&rgba, w, h));
        }
    }
    artwork
        .accent_color(cover_url)
        .map(|c| [c.r(), c.g(), c.b()])
}

/// Returns `true` when `color` falls in a muddy skin-tone / desaturated brown range in OKLCH space.
pub(crate) fn is_muddy_brown_tone(color: Color32) -> bool {
    let (l, c, h_raw) = rgb_to_oklch(color.r(), color.g(), color.b());
    let h = h_raw.rem_euclid(360.0);
    (20.0..=75.0).contains(&h) && ((c < 0.14 && l < 0.62) || c < 0.085)
}

/// Filters out muddy brown / near-neutral album-art tones, shifting or falling back cleanly
/// to a harmonious tonal container role while preserving zero-blur D3D11 UNORM safety.
pub(crate) fn sanitize_album_wave_tone(
    candidate: Color32,
    fallback: Color32,
    is_dark: bool,
) -> Color32 {
    let (l, c, h_raw) = rgb_to_oklch(candidate.r(), candidate.g(), candidate.b());
    if !is_muddy_brown_tone(candidate) && c >= 0.025 {
        return candidate;
    }
    let (fl, fc, fh_raw) = rgb_to_oklch(fallback.r(), fallback.g(), fallback.b());
    if !is_muddy_brown_tone(fallback) && fc >= 0.03 {
        let target_l = if is_dark { fl.clamp(0.28, 0.56) } else { fl.clamp(0.62, 0.86) };
        return oklch_to_color(target_l, fc.max(0.08), fh_raw.rem_euclid(360.0));
    }
    // Shift away from the muddy warm-brown band into a crisp cool-violet/indigo tonal wave.
    let base_h = if (20.0..=75.0).contains(&h_raw.rem_euclid(360.0)) {
        265.0
    } else {
        fh_raw.rem_euclid(360.0)
    };
    let target_l = if is_dark {
        l.clamp(0.32, 0.56)
    } else {
        l.clamp(0.64, 0.84)
    };
    oklch_to_color(target_l, c.clamp(0.09, 0.16), base_h)
}

/// Pure-tonal dynamic album-art backdrop built from layered M3E Expressive curved wave ribbons
/// over an opaque `surface_container_low` base + readability scrim (zero blur, UNORM-safe).
/// Supports both Focus View (`!horizontal`) and Mini Player (`horizontal`).
pub fn paint_album_art_tonal_backdrop(
    painter: &Painter,
    rect: Rect,
    rounding: CornerRadius,
    art_palette: &M3ePalette,
    is_dark: bool,
    horizontal: bool,
) {
    if !rect.is_positive() {
        return;
    }
    let clipped = painter.with_clip_rect(rect);
    clipped.rect_filled(rect, rounding, art_palette.surface_container_low);

    let wave_primary = sanitize_album_wave_tone(
        art_palette.primary_container,
        art_palette.primary,
        is_dark,
    );
    let wave_secondary = sanitize_album_wave_tone(
        art_palette.secondary_container,
        art_palette.primary_container,
        is_dark,
    );
    let wave_accent = sanitize_album_wave_tone(
        art_palette.primary,
        art_palette.secondary_container,
        is_dark,
    );

    let clip = rounded_rect(
        rect,
        [rounding.nw, rounding.ne, rounding.se, rounding.sw].map(f32::from),
    );
    let w = rect.width();
    let h = rect.height();
    let pt = |nx: f32, ny: f32| [rect.left() + nx * w, rect.top() + ny * h];
    use PathSegment::{Cubic, Line};

    let (waves, alphas): ([Polygon; 3], [f32; 3]) = if horizontal {
        (
            [
                // Upper sweeping ribbon
                Polygon::new(sample_path(
                    pt(-0.04, 0.36),
                    &[
                        Cubic(pt(0.24, 0.08), pt(0.56, 0.56), pt(1.04, 0.16)),
                        Line(pt(1.04, -0.04)),
                        Line(pt(-0.04, -0.04)),
                    ],
                )),
                // Mid flowing aurora band
                Polygon::new(sample_path(
                    pt(-0.04, 0.68),
                    &[
                        Cubic(pt(0.28, 0.34), pt(0.62, 0.86), pt(1.04, 0.44)),
                        Line(pt(1.04, 1.04)),
                        Line(pt(-0.04, 1.04)),
                    ],
                )),
                // Lower soft crest wave
                Polygon::new(sample_path(
                    pt(0.18, 1.04),
                    &[
                        Cubic(pt(0.42, 0.66), pt(0.76, 0.92), pt(1.04, 0.62)),
                        Line(pt(1.04, 1.04)),
                    ],
                )),
            ],
            if is_dark { [0.34, 0.24, 0.18] } else { [0.28, 0.20, 0.15] },
        )
    } else {
        (
            [
                // Upper-right sweeping organic aurora
                Polygon::new(sample_path(
                    pt(-0.04, 0.24),
                    &[
                        Cubic(pt(0.22, 0.46), pt(0.56, 0.06), pt(1.04, 0.34)),
                        Line(pt(1.04, -0.04)),
                        Line(pt(-0.04, -0.04)),
                    ],
                )),
                // Mid-canvas flowing ribbon
                Polygon::new(sample_path(
                    pt(-0.04, 0.66),
                    &[
                        Cubic(pt(0.26, 0.34), pt(0.64, 0.78), pt(1.04, 0.48)),
                        Line(pt(1.04, 1.04)),
                        Line(pt(-0.04, 1.04)),
                    ],
                )),
                // Lower grounded tonal hill wave
                Polygon::new(sample_path(
                    pt(-0.04, 0.84),
                    &[
                        Cubic(pt(0.32, 0.56), pt(0.68, 0.98), pt(1.04, 0.70)),
                        Line(pt(1.04, 1.04)),
                        Line(pt(-0.04, 1.04)),
                    ],
                )),
            ],
            if is_dark { [0.36, 0.24, 0.18] } else { [0.30, 0.20, 0.14] },
        )
    };

    let colors = [wave_primary, wave_secondary, wave_accent];
    for ((poly, col), alpha) in waves.into_iter().zip(colors).zip(alphas) {
        let mesh = poly.mesh(|p| p, &clip, unorm_tint(col, alpha));
        clipped.add(Shape::mesh(mesh));
    }

    // Subtle tonal readability scrim so text stays >= 4.5:1 and controls >= 3:1.
    let scrim_alpha = if is_dark { 0.20 } else { 0.14 };
    clipped.rect_filled(
        rect,
        rounding,
        unorm_tint(art_palette.surface_container_low, scrim_alpha),
    );
}

/// Short localized label for `PlayerSurfaceBgMode` pills and segmented buttons.
pub fn bg_mode_short_label(lang: AppLanguage, mode: PlayerSurfaceBgMode) -> &'static str {
    match mode {
        PlayerSurfaceBgMode::AppBackdrop => tr(lang, "Họa tiết", "App Backdrop"),
        PlayerSurfaceBgMode::AlbumArtTonal => tr(lang, "Bìa nhạc", "Album Art"),
        PlayerSurfaceBgMode::Theme => tr(lang, "Giao diện", "Theme"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::m3e::color::generate_palette;
    use crate::ui::m3e::shapes::rounded_rect_sdf_per_corner;
    use bong::config::{DEFAULT_M3E_SEED, M3eColorScheme, M3eContrast};
    use std::collections::HashSet;

    fn sample_palette(is_dark: bool) -> M3ePalette {
        generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            is_dark,
        )
    }

    #[test]
    fn resolve_block_decor_is_deterministic_and_varies_both_shape_and_anchor_across_seeds() {
        let card = Rect::from_min_size(Pos2::ZERO, vec2(320.0, 180.0));
        let a = resolve_block_decor(
            card,
            "player_controls",
            BlockDecorMode::Random,
            7,
            M3eShapeKind::Cookie9,
            BlockDecorAnchor::BottomRight,
            0.2,
        );
        let b = resolve_block_decor(
            card,
            "player_controls",
            BlockDecorMode::Random,
            7,
            M3eShapeKind::Cookie9,
            BlockDecorAnchor::BottomRight,
            0.2,
        );
        assert_eq!(a, b);

        let mut shapes = HashSet::new();
        let mut anchors = HashSet::new();
        for seed in 0..80_u64 {
            let r = resolve_block_decor(
                card,
                "player_controls",
                BlockDecorMode::Random,
                seed,
                M3eShapeKind::Cookie9,
                BlockDecorAnchor::BottomRight,
                0.2,
            );
            shapes.insert(r.shape);
            anchors.insert(r.anchor);
            if r.anchor.is_text_side() {
                assert!(r.alpha_scale < 1.0);
            } else {
                assert_eq!(r.alpha_scale, 1.0);
            }
        }
        assert!(shapes.len() >= 8, "expected wide shape variety, got {}", shapes.len());
        assert_eq!(
            anchors.len(),
            BlockDecorAnchor::ALL.len(),
            "expected all 5 anchors across seeds, got {anchors:?}"
        );

        let def = resolve_block_decor(
            card,
            "player_controls",
            BlockDecorMode::Default,
            999,
            M3eShapeKind::Cookie9,
            BlockDecorAnchor::BottomRight,
            0.2,
        );
        assert_eq!(def.shape, M3eShapeKind::Cookie9);
        assert_eq!(def.anchor, BlockDecorAnchor::BottomRight);
        assert_eq!(def.rotation_rad, 0.2);
    }

    #[test]
    fn reroll_block_decor_switches_to_random_and_advances_seed() {
        let mut cfg = M3eConfig::default();
        assert_eq!(cfg.block_decor_mode, BlockDecorMode::Default);
        assert_eq!(cfg.block_decor_seed, 0);
        reroll_block_decor(&mut cfg);
        assert_eq!(cfg.block_decor_mode, BlockDecorMode::Random);
        assert_eq!(cfg.block_decor_seed, 1);

        cfg.block_decor_seed = u64::MAX;
        reroll_block_decor(&mut cfg);
        assert_eq!(cfg.block_decor_mode, BlockDecorMode::Random);
        assert_eq!(cfg.block_decor_seed, 1);
    }

    #[test]
    fn stats_default_semantic_silhouettes_are_valid_clipped_and_contrast_safe() {
        let ctx = egui::Context::default();
        let tile = Rect::from_min_size(pos2(12.0, 12.0), vec2(160.0, 82.0));
        let tile_r = CornerRadius::same(16);
        let tile_bg = Color32::from_gray(32);
        let tile_fg = Color32::WHITE;
        let fill = stats_tile_decor_fill(tile_bg, tile_fg, true);
        assert!(contrast_ratio(tile_fg, fill) >= 4.5);

        let kinds = [
            StatsDecorKind::Today,
            StatsDecorKind::Week,
            StatsDecorKind::Streak,
            StatsDecorKind::Tracks,
        ];
        let mut meshes = Vec::new();
        for kind in kinds {
            let out = ctx.run(egui::RawInput::default(), |ctx| {
                let painter = ctx.layer_painter(egui::LayerId::background());
                paint_stats_tile_decor(
                    &painter,
                    tile,
                    tile_r,
                    kind,
                    [tile_bg, tile_fg],
                    true,
                    BlockDecorMode::Default,
                    0,
                );
            });
            let [shape] = out.shapes.as_slice() else {
                panic!("expected 1 mesh for {kind:?}");
            };
            let Shape::Mesh(mesh) = &shape.shape else {
                panic!("expected Mesh for {kind:?}");
            };
            assert!(mesh.is_valid() && !mesh.indices.is_empty());
            let mut right_bleed = false;
            let mut bottom_bleed = false;
            for v in &mesh.vertices {
                assert!(v.pos.is_finite());
                assert!(v.pos.y >= tile.top() + tile.height() * 0.16);
                assert!(v.pos.x >= tile.left() + tile.width() * 0.50);
                if v.color != Color32::TRANSPARENT {
                    let sdf = rounded_rect_sdf_per_corner(tile, tile_r, v.pos);
                    assert!(sdf <= 0.1, "{kind:?} vertex outside rounded rect: {sdf}");
                    right_bleed |= (v.pos.x - tile.right()).abs() < 0.05;
                    bottom_bleed |= (v.pos.y - tile.bottom()).abs() < 0.05;
                }
            }
            assert!(right_bleed && bottom_bleed, "{kind:?} should bleed right & bottom");
            meshes.push(mesh.clone());
        }
        for i in 0..meshes.len() {
            for j in (i + 1)..meshes.len() {
                assert_ne!(meshes[i], meshes[j], "semantic icons must be distinct");
            }
        }
    }

    #[test]
    fn stats_random_mode_varies_meshes_across_seeds_and_stays_inside_clip() {
        let ctx = egui::Context::default();
        let tile = Rect::from_min_size(pos2(0.0, 0.0), vec2(160.0, 82.0));
        let tile_r = CornerRadius::same(16);
        let tile_bg = Color32::from_gray(28);
        let tile_fg = Color32::WHITE;
        let mut signatures = HashSet::new();

        for seed in 1..=16_u64 {
            let out = ctx.run(egui::RawInput::default(), |ctx| {
                let painter = ctx.layer_painter(egui::LayerId::background());
                paint_stats_tile_decor(
                    &painter,
                    tile,
                    tile_r,
                    StatsDecorKind::Streak,
                    [tile_bg, tile_fg],
                    true,
                    BlockDecorMode::Random,
                    seed,
                );
            });
            let [shape] = out.shapes.as_slice() else {
                panic!("expected 1 mesh in random mode");
            };
            let Shape::Mesh(mesh) = &shape.shape else {
                panic!("expected Mesh in random mode");
            };
            assert!(mesh.is_valid() && !mesh.indices.is_empty());
            for v in &mesh.vertices {
                assert!(v.pos.is_finite());
                if v.color != Color32::TRANSPARENT {
                    let sdf = rounded_rect_sdf_per_corner(tile, tile_r, v.pos);
                    assert!(sdf <= 0.1, "random vertex outside clip: {sdf}");
                    assert!(
                        contrast_ratio(tile_fg, v.color) >= 4.5,
                        "random stats fill must keep >= 4.5:1 contrast"
                    );
                }
            }
            let first = mesh.vertices[0].pos;
            signatures.insert((first.x.round() as i32, first.y.round() as i32));
        }
        assert!(signatures.len() >= 6, "expected varied stats positions across seeds");
    }

    #[test]
    fn playbar_decor_specs_preserve_colors_and_vary_in_random_mode() {
        let pal = sample_palette(true);
        let left = Rect::from_min_size(pos2(0.0, 0.0), vec2(420.0, 74.0));
        let right = Rect::from_min_size(pos2(440.0, 0.0), vec2(620.0, 74.0));
        let def = resolve_playbar_decor_specs(left, right, BlockDecorMode::Default, 0, &pal);
        assert_eq!(def[0].0, M3eShapeKind::SoftBurst);
        assert_eq!(def[1].0, M3eShapeKind::Cookie9);
        assert_eq!(def[2].0, M3eShapeKind::Clover4);
        assert_eq!(def[0].3, unorm_tint(pal.primary, 0.065));
        assert_eq!(def[1].3, unorm_tint(pal.tertiary, 0.055));
        assert_eq!(def[2].3, unorm_tint(pal.secondary, 0.05));

        let mut seen = HashSet::new();
        for seed in 1..20_u64 {
            let r = resolve_playbar_decor_specs(left, right, BlockDecorMode::Random, seed, &pal);
            assert_eq!(r[0].3, def[0].3);
            assert_eq!(r[1].3, def[1].3);
            assert_eq!(r[2].3, def[2].3);
            seen.insert((r[0].0, r[0].1.center().x.round() as i32));
        }
        assert!(seen.len() >= 8);
    }

    #[test]
    fn album_art_tonal_backdrop_paints_opaque_base_without_blur() {
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(400.0, 120.0));
        for is_dark in [true, false] {
            let pal = sample_palette(is_dark);
            let out = ctx.run(egui::RawInput::default(), |ctx| {
                let painter = ctx.layer_painter(egui::LayerId::background());
                paint_album_art_tonal_backdrop(
                    &painter,
                    rect,
                    CornerRadius::same(10),
                    &pal,
                    is_dark,
                    true,
                );
            });
            assert!(out.shapes.iter().any(|cs| {
                matches!(&cs.shape, Shape::Rect(r) if r.fill == pal.surface_container_low && r.fill.a() == 255)
            }));
            let mesh_count = out
                .shapes
                .iter()
                .filter(|cs| matches!(&cs.shape, Shape::Mesh(_)))
                .count();
            assert!(
                mesh_count >= 3,
                "expected >= 3 layered wave meshes, got {mesh_count}"
            );
        }
    }

    #[test]
    fn album_art_tonal_filter_rejects_muddy_brown_and_keeps_layered_waves_clipped() {
        let fallback = Color32::from_rgb(80, 110, 210);
        for brown in [
            Color32::from_rgb(0x7A, 0x55, 0x3B),
            Color32::from_rgb(0x8C, 0x62, 0x48),
            Color32::from_rgb(0x6E, 0x4D, 0x38),
        ] {
            assert!(is_muddy_brown_tone(brown), "{brown:?} should be detected as muddy brown");
            let sanitized = sanitize_album_wave_tone(brown, fallback, true);
            assert!(
                !is_muddy_brown_tone(sanitized),
                "sanitized tone {sanitized:?} must not stay muddy brown"
            );
        }

        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(364.0, 116.0));
        let rounding = CornerRadius::same(24);
        let pal = generate_palette(
            [0x7A, 0x55, 0x3B],
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        for horizontal in [false, true] {
            let out = ctx.run(egui::RawInput::default(), |ctx| {
                let painter = ctx.layer_painter(egui::LayerId::background());
                paint_album_art_tonal_backdrop(&painter, rect, rounding, &pal, true, horizontal);
            });
            let meshes: Vec<_> = out
                .shapes
                .iter()
                .filter_map(|cs| match &cs.shape {
                    Shape::Mesh(m) => Some(m),
                    _ => None,
                })
                .collect();
            assert!(meshes.len() >= 3, "horizontal={horizontal}: expected >= 3 wave meshes");
            for m in meshes {
                for v in &m.vertices {
                    let sdf = rounded_rect_sdf_per_corner(rect, rounding, v.pos);
                    assert!(sdf <= 2.5, "wave vertex {:?} leaked past rounding (sdf={sdf})", v.pos);
                }
            }
        }
    }
}
