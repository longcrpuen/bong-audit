//! Wave UI-2c.3 App-Wide Block Decor System & Pure-Tonal Player Surface Helpers.
//!
//! Non-Stats blocks use the shared seed for their shape and anchor. Listening Stats
//! uses semantic icons in Default mode and seeded shared shapes in Random mode.
//!
//! - Pure-tonal `AlbumArtTonal` backdrop painter shared by Focus View & Mini Player
//!   (zero blur shaders, strict D3D11 UNORM colors).

use std::{cell::RefCell, sync::OnceLock};

use bong::config::{AppLanguage, BlockDecorMode, M3eConfig, PlayerSurfaceBgMode};
use egui::{Color32, CornerRadius, Mesh, Painter, Pos2, Rect, Shape, Vec2, pos2, vec2};

use crate::ui::artwork::{ArtworkCache, oklch_to_color, rgb_to_oklch};
use crate::ui::color::{mix_rgb, unorm_tint};
use crate::ui::i18n::tr;
use crate::ui::m3e::art_geometry::{AA_FEATHER_PX, PathSegment, Polygon, rounded_rect, sample_path};
use crate::ui::m3e::color::{M3ePalette, contrast_ratio, extract_dominant_seed};
use crate::ui::m3e::shapes::{
    BoundedMeshLru, SculptedPlaybarCacheKey, clip_sculpted_wave_decor,
    paint_opaque_hct_backdrop, paint_rounded_clipped_polygon_rotated,
    paint_rounded_clipped_shape_rotated, M3eShapeKind, OFFICIAL_M3E_SHAPES, SHAPE_POINTS,
    ShapePolygon, polygon_lod_points,
};

/// Seeded anchor positions for oversized decorative shapes.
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

/// Advances the shared seed, preserving the Listening Stats decor mode.
pub fn reroll_block_decor(config: &mut M3eConfig) {
    let next = config.block_decor_seed.wrapping_add(1);
    config.block_decor_seed = if next == 0 { 1 } else { next };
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

/// Resolves seeded decorative geometry for a non-Stats block.
pub fn resolve_block_decor(card_rect: Rect, block_id: &str, seed: u64) -> ResolvedBlockDecor {
    let min_dim = card_rect.width().min(card_rect.height());
    let mut rng = fnv1a_block_seed(block_id, seed);
    let shape = OFFICIAL_M3E_SHAPES
        [(splitmix_next(&mut rng) % OFFICIAL_M3E_SHAPES.len() as u64) as usize];
    let anchor = BlockDecorAnchor::ALL
        [(splitmix_next(&mut rng) as usize) % BlockDecorAnchor::ALL.len()];
    let flip_edge_left = (splitmix_next(&mut rng) & 1) == 1;
    let side = (min_dim * (0.64 + splitmix_f32(&mut rng) * 0.22))
        .max(96.0)
        .min(min_dim * 0.90);
    let rotation_rad = (splitmix_f32(&mut rng) - 0.5) * 0.72;
    let (nx, ny) = anchor.normalized_center(flip_edge_left);
    let center = card_rect.min + card_rect.size() * vec2(nx, ny);
    let alpha_scale = if anchor.is_text_side() { 0.72 } else { 1.0 };
    ResolvedBlockDecor {
        shape,
        anchor,
        rect: Rect::from_center_size(center, Vec2::splat(side)),
        rotation_rad,
        alpha_scale,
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
    let alpha = (base_alpha * resolved.alpha_scale).clamp(0.0, 0.18);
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

fn distinct_decor_shapes(rng0: &mut u64, rng1: &mut u64) -> [M3eShapeKind; 2] {
    let idx0 = (splitmix_next(rng0) % OFFICIAL_M3E_SHAPES.len() as u64) as usize;
    let raw_idx1 = (splitmix_next(rng1) % (OFFICIAL_M3E_SHAPES.len() - 1) as u64) as usize;
    let idx1 = if raw_idx1 >= idx0 { raw_idx1 + 1 } else { raw_idx1 };
    [OFFICIAL_M3E_SHAPES[idx0], OFFICIAL_M3E_SHAPES[idx1]]
}

fn resolve_home_hero_decor(card_rect: Rect, seed: u64) -> [ResolvedBlockDecor; 2] {
    let mut top_rng = fnv1a_block_seed("home_hero_top_right", seed);
    let mut bottom_rng = fnv1a_block_seed("home_hero_bottom_left", seed);
    let [top, bottom] = distinct_decor_shapes(&mut top_rng, &mut bottom_rng);
    [
        (
            top,
            BlockDecorAnchor::TopRight,
            card_rect.right_top() + vec2(-48.0, 24.0),
            168.0,
            top_rng,
        ),
        (
            bottom,
            BlockDecorAnchor::BottomLeft,
            card_rect.left_bottom() + vec2(62.0, -8.0),
            124.0,
            bottom_rng,
        ),
    ]
    .map(|(shape, anchor, center, size, mut rng)| ResolvedBlockDecor {
        shape,
        anchor,
        rect: Rect::from_center_size(center, Vec2::splat(size)),
        rotation_rad: (splitmix_f32(&mut rng) - 0.5) * 0.72,
        alpha_scale: 1.0,
    })
}

pub(super) fn paint_home_hero_decor(
    painter: &Painter,
    card_rect: Rect,
    card_r: CornerRadius,
    palette: &M3ePalette,
    seed: u64,
    decor_morph: Option<(u64, f32)>,
) {
    let current = resolve_home_hero_decor(card_rect, seed);
    let previous = decor_morph
        .filter(|&(prev_seed, t)| prev_seed != seed && t < 0.999)
        .map(|(prev_seed, t)| (resolve_home_hero_decor(card_rect, prev_seed), t));
    for (i, (ink, alpha)) in [(palette.primary, 0.14), (palette.on_primary_container, 0.05)]
        .into_iter()
        .enumerate()
    {
        if let Some((from, t)) = previous {
            paint_morphed_block_decor(painter, card_rect, card_r, from[i], current[i], t, ink, alpha);
        } else {
            paint_resolved_block_decor(painter, card_rect, card_r, current[i], ink, alpha);
        }
    }
}

/// Resolves 2 distinct low-contrast geometric shapes inside the Playbar container,
/// driven by the shared `block_decor_seed`. Zero sine waves.
pub fn resolve_playbar_decor(bar_rect: Rect, seed: u64) -> [ResolvedBlockDecor; 2] {
    let h = bar_rect.height().max(48.0);
    let mut rng0 = fnv1a_block_seed("playbar_decor_0", seed);
    let mut rng1 = fnv1a_block_seed("playbar_decor_1", seed);
    let [shape0, shape1] = distinct_decor_shapes(&mut rng0, &mut rng1);

    let make = |rng: &mut u64, shape, nx_min: f32, nx_max: f32| {
        let nx = nx_min + splitmix_f32(rng) * (nx_max - nx_min);
        let ny = 0.16 + splitmix_f32(rng) * 0.68;
        let dim = h * (0.95 + splitmix_f32(rng) * 0.40);
        let rot = (splitmix_f32(rng) - 0.5) * 0.85;
        let center = bar_rect.min + bar_rect.size() * vec2(nx, ny);
        ResolvedBlockDecor {
            shape,
            anchor: BlockDecorAnchor::EdgeMid,
            rect: Rect::from_center_size(center, Vec2::splat(dim)),
            rotation_rad: rot,
            alpha_scale: 1.0,
        }
    };
    [
        make(&mut rng0, shape0, 0.10, 0.34),
        make(&mut rng1, shape1, 0.66, 0.92),
    ]
}

/// Paints 2 subtle random Playbar background decor shapes clipped to `(bar_rect, bar_r)`.
#[cfg(test)]
pub fn paint_playbar_decor(
    painter: &Painter,
    bar_rect: Rect,
    bar_r: CornerRadius,
    seed: u64,
    ink: Color32,
    base_alpha: f32,
) {
    for d in resolve_playbar_decor(bar_rect, seed) {
        paint_resolved_block_decor(painter, bar_rect, bar_r, d, ink, base_alpha);
    }
}

/// Morphs the 2 Playbar background decor shapes smoothly from `prev_seed` to `seed`.
#[allow(clippy::too_many_arguments)]
pub fn paint_playbar_decor_morphed(
    painter: &Painter,
    bar_rect: Rect,
    bar_r: CornerRadius,
    prev_seed: Option<u64>,
    seed: u64,
    t: f32,
    ink: Color32,
    base_alpha: f32,
) {
    let curr = resolve_playbar_decor(bar_rect, seed);
    if let Some(ps) = prev_seed.filter(|&ps| ps != seed && t < 0.999) {
        let prev = resolve_playbar_decor(bar_rect, ps);
        for i in 0..2 {
            paint_morphed_block_decor(painter, bar_rect, bar_r, prev[i], curr[i], t, ink, base_alpha);
        }
    } else {
        for d in curr {
            paint_resolved_block_decor(painter, bar_rect, bar_r, d, ink, base_alpha);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct SculptedDecorKey {
    wave: SculptedPlaybarCacheKey,
    seed: u64,
    prev_seed: Option<u64>,
    morph_q: u8,
}

impl SculptedDecorKey {
    fn new(wave: SculptedPlaybarCacheKey, seed: u64, prev_seed: Option<u64>, t: f32) -> Self {
        let morph_q = (t.clamp(0.0, 1.0) * 64.0).round() as u8;
        let prev_seed = prev_seed.filter(|&prev| prev != seed && morph_q < 64);
        Self { wave, seed, prev_seed, morph_q: if prev_seed.is_some() { morph_q } else { 64 } }
    }

    fn build(self) -> [Mesh; 2] {
        let size = self.wave.size();
        let rect = Rect::from_min_size(Pos2::ZERO, size);
        let edge = self.wave.top_edge();
        // Start at the first full strip inside the rounded tips.
        let top_edge = &edge[1..edge.len() - 1];
        let current = resolve_playbar_decor(rect, self.seed);
        let previous = self.prev_seed.map(|seed| resolve_playbar_decor(rect, seed));
        let t = f32::from(self.morph_q) / 64.0;
        std::array::from_fn(|i| {
            let to = current[i];
            let Some(from) = previous.map(|decor| decor[i]) else {
                return clip_sculpted_wave_decor(
                    to.rect, to.shape.polygon(), to.rotation_rad, top_edge, size.y,
                );
            };
            let shape = ShapePolygon::lerp(from.shape, to.shape, t);
            let rect = Rect::from_center_size(
                from.rect.center().lerp(to.rect.center(), t),
                egui::lerp(from.rect.size()..=to.rect.size(), t),
            );
            let rotation = egui::lerp(from.rotation_rad..=to.rotation_rad, t);
            clip_sculpted_wave_decor(rect, &shape, rotation, top_edge, size.y)
        })
    }
}

thread_local! {
    static SCULPTED_DECOR_LRU: RefCell<BoundedMeshLru<SculptedDecorKey, 16, [Mesh; 2]>> =
        RefCell::new(BoundedMeshLru::new());
}

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_sculpted_playbar_decor(
    painter: &Painter,
    rect: Rect,
    wave: SculptedPlaybarCacheKey,
    prev_seed: Option<u64>,
    seed: u64,
    t: f32,
    ink: Color32,
    alpha: f32,
) {
    if !wave.visible() {
        return;
    }
    let key = SculptedDecorKey::new(wave, seed, prev_seed, t);
    SCULPTED_DECOR_LRU.with(|cache| {
        for mesh in cache.borrow_mut().get_or_build(key, || key.build()) {
            if mesh.is_empty() {
                continue;
            }
            let mut mesh = mesh.clone();
            mesh.translate(rect.min.to_vec2());
            for vertex in &mut mesh.vertices {
                vertex.color = unorm_tint(ink, alpha * f32::from(vertex.color.a()) / 255.0);
            }
            painter.add(Shape::mesh(mesh));
        }
    });
}

/// Morphs a block decor shape, position, size, and rotation from `from` to `to` using `ShapePolygon::lerp`.
#[allow(clippy::too_many_arguments)]
pub fn paint_morphed_block_decor(
    painter: &Painter,
    card_rect: Rect,
    card_r: CornerRadius,
    from: ResolvedBlockDecor,
    to: ResolvedBlockDecor,
    t: f32,
    ink: Color32,
    base_alpha: f32,
) {
    let t = t.clamp(0.0, 1.0);
    if t >= 0.999 || from == to {
        paint_resolved_block_decor(painter, card_rect, card_r, to, ink, base_alpha);
        return;
    }
    let alpha_scale = egui::lerp(from.alpha_scale..=to.alpha_scale, t);
    let alpha = (base_alpha * alpha_scale).clamp(0.0, 0.18);
    if alpha <= 0.005 {
        return;
    }
    let center = pos2(
        egui::lerp(from.rect.center().x..=to.rect.center().x, t),
        egui::lerp(from.rect.center().y..=to.rect.center().y, t),
    );
    let size = vec2(
        egui::lerp(from.rect.width()..=to.rect.width(), t),
        egui::lerp(from.rect.height()..=to.rect.height(), t),
    );
    let rot = egui::lerp(from.rotation_rad..=to.rotation_rad, t);
    let poly = ShapePolygon::lerp(from.shape, to.shape, t);
    paint_rounded_clipped_polygon_rotated(
        painter,
        Rect::from_center_size(center, size),
        &poly,
        rot,
        card_rect,
        card_r,
        unorm_tint(ink, alpha),
    );
}

/// Picks a subtle tonal backdrop decor fill that strictly preserves `>= 4.5:1` contrast under `tile_fg`.
pub fn stats_tile_decor_fill(tile_bg: Color32, tile_fg: Color32, is_dark: bool) -> Color32 {
    if !is_dark {
        let (lightness, chroma, hue) = rgb_to_oklch(tile_bg.r(), tile_bg.g(), tile_bg.b());
        for factor in [0.28_f32, 0.24, 0.20, 0.16] {
            let candidate = oklch_to_color(lightness * (1.0 - 0.70 * factor), chroma * 1.12, hue);
            if contrast_ratio(tile_fg, candidate) >= 4.5 {
                return candidate;
            }
        }
        return tile_bg;
    }

    for factor in [0.15_f32, 0.11, 0.08, 0.05] {
        let candidate = mix_rgb(tile_bg, tile_fg, factor);
        if contrast_ratio(tile_fg, candidate) >= 4.5 {
            return candidate;
        }
    }
    let alt = mix_rgb(tile_bg, Color32::WHITE, 0.08);
    if contrast_ratio(tile_fg, alt) >= 4.5 {
        alt
    } else {
        mix_rgb(tile_bg, Color32::BLACK, 0.10)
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

fn stats_decor_budget(tile: Rect) -> Vec2 {
    tile.size() * vec2(0.48, 0.80)
}

fn stats_random_shape(seed: u64, stat: StatsDecorKind) -> M3eShapeKind {
    // Take this tile's position in a seeded partial Fisher–Yates shuffle.
    let mut shapes = OFFICIAL_M3E_SHAPES;
    let mut rng = seed;
    let index = stat.index();
    for i in 0..=index {
        let j = i + (splitmix_next(&mut rng) % (shapes.len() - i) as u64) as usize;
        shapes.swap(i, j);
    }
    shapes[index]
}

/// Paints a Listening Stats tile's rounded-clipped vector decor in either:
/// - `BlockDecorMode::Default`: sleek semantic cubic-Bézier icon (Headphones / Waveform / Flame / Note)
/// - `BlockDecorMode::Random`: a seeded permutation assigns each tile a different shape.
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
    let budget = stats_decor_budget(tile_rect);
    if budget.x < 8.0 || tile_rect.height() < 24.0 {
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
            let scale = (budget / bounds.size()).min_elem();
            let bleed = bounds.size().min_elem() * scale * 0.10;
            let origin = tile_rect.right_bottom() + vec2(bleed, bleed) - bounds.max.to_vec2() * scale;
            let mesh = polygon.mesh(|p| origin + p.to_vec2() * scale, &clip, fill);
            painter.add(Shape::mesh(mesh));
        }
        BlockDecorMode::Random => {
            let (kind, rect, rot) = stats_random_pose(tile_rect, budget, stat, seed);
            static POLYGONS: [[OnceLock<Polygon>; M3eShapeKind::ALL.len()]; 3] =
                [const { [const { OnceLock::new() }; M3eShapeKind::ALL.len()] }; 3];
            let stride = SHAPE_POINTS / polygon_lod_points(budget.max_elem());
            let poly = POLYGONS[stride.trailing_zeros() as usize][kind as usize].get_or_init(|| {
                Polygon::new(
                    kind.polygon()
                        .points
                        .iter()
                        .step_by(stride)
                        .map(|&[x, y]| pos2(x, y))
                        .collect(),
                )
            });
            let (sin_r, cos_r) = rot.sin_cos();
            let scale = rect.width() * 0.5;
            let origin = rect.center();
            let mesh = poly.mesh(
                |p| origin + vec2(p.x * cos_r - p.y * sin_r, p.x * sin_r + p.y * cos_r) * scale,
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

fn stats_random_pose(tile_rect: Rect, budget: Vec2, stat: StatsDecorKind, seed: u64) -> (M3eShapeKind, Rect, f32) {
    const STATS_SAFE_ANCHORS: [BlockDecorAnchor; 2] = [
        BlockDecorAnchor::TopRight,
        BlockDecorAnchor::BottomRight,
    ];
    let mut rng = fnv1a_block_seed(stat.block_id(), seed);
    let kind = stats_random_shape(seed, stat);
    let anchor = STATS_SAFE_ANCHORS
        [(splitmix_next(&mut rng) as usize) % STATS_SAFE_ANCHORS.len()];
    let rot = (splitmix_f32(&mut rng) - 0.5) * 0.9;
    let (nx, ny) = anchor.normalized_center(false);

    let (sin_r, cos_r) = rot.sin_cos();
    let rotate = |p: Pos2| pos2(p.x * cos_r - p.y * sin_r, p.x * sin_r + p.y * cos_r);
    let stride = SHAPE_POINTS / polygon_lod_points(budget.max_elem());
    let bounds = kind
        .polygon()
        .points
        .iter()
        .step_by(stride)
        .map(|&[x, y]| rotate(pos2(x, y)))
        .fold(Rect::NOTHING, |mut bounds, p| {
            bounds.extend_with(p);
            bounds
        });
    let scale = (budget / bounds.size()).min_elem();
    let half_size = bounds.size() * (scale * 0.5);
    let safe_left = tile_rect.left() + tile_rect.width() * 0.56 + AA_FEATHER_PX;
    let anchor_pos = pos2(
        (tile_rect.left() + tile_rect.width() * nx).max(safe_left + half_size.x),
        (tile_rect.top() + tile_rect.height() * ny).clamp(
            tile_rect.top() + half_size.y * 0.8,
            tile_rect.bottom() - half_size.y * 0.8,
        ),
    );
    let origin = anchor_pos - bounds.center().to_vec2() * scale;
    (kind, Rect::from_center_size(origin, Vec2::splat(scale * 2.0)), rot)
}

/// Morphs a Listening Stats tile's Random-mode decor between `prev_seed` and `seed` using `ShapePolygon::lerp`.
#[allow(clippy::too_many_arguments)]
pub fn paint_stats_tile_decor_morphed(
    painter: &Painter,
    tile_rect: Rect,
    tile_r: CornerRadius,
    stat: StatsDecorKind,
    [tile_bg, tile_fg]: [Color32; 2],
    is_dark: bool,
    mode: BlockDecorMode,
    prev_seed: Option<u64>,
    seed: u64,
    t: f32,
) {
    let t = t.clamp(0.0, 1.0);
    if mode == BlockDecorMode::Random {
        if let Some(ps) = prev_seed.filter(|&ps| ps != seed && t < 0.999) {
            let budget = stats_decor_budget(tile_rect);
            if budget.x >= 8.0 && tile_rect.height() >= 24.0 {
                let (old_kind, old_rect, old_rot) = stats_random_pose(tile_rect, budget, stat, ps);
                let (new_kind, new_rect, new_rot) = stats_random_pose(tile_rect, budget, stat, seed);
                let center = pos2(
                    egui::lerp(old_rect.center().x..=new_rect.center().x, t),
                    egui::lerp(old_rect.center().y..=new_rect.center().y, t),
                );
                let size = vec2(
                    egui::lerp(old_rect.width()..=new_rect.width(), t),
                    egui::lerp(old_rect.height()..=new_rect.height(), t),
                );
                let rot = egui::lerp(old_rot..=new_rot, t);
                let poly = ShapePolygon::lerp(old_kind, new_kind, t);
                let fill = stats_tile_decor_fill(tile_bg, tile_fg, is_dark);
                paint_rounded_clipped_polygon_rotated(
                    painter,
                    Rect::from_center_size(center, size),
                    &poly,
                    rot,
                    tile_rect,
                    tile_r,
                    fill,
                );
                return;
            }
        }
    }
    paint_stats_tile_decor(painter, tile_rect, tile_r, stat, [tile_bg, tile_fg], is_dark, mode, seed);
}

/// Deterministic seed from `(primary, secondary, tertiary, horizontal)` for opaque HCT album art backdrop.
pub fn album_art_backdrop_seed(art_palette: &M3ePalette, horizontal: bool) -> u64 {
    let mut h = 0xCBF2_9CE4_8422_2325_u64;
    for c in [art_palette.primary, art_palette.secondary, art_palette.tertiary] {
        for b in c.to_array() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01B3);
        }
    }
    if horizontal {
        h ^= 0xA5A5_5A5A_1234_5678;
    }
    if h == 0 { 1 } else { h }
}

/// 100% opaque HCT Bản 1 album-art backdrop shared by Focus View (`!horizontal`)
/// and Mini Player (`horizontal`). Zero semi-transparent fills, zero scrim, zero blur.
pub fn paint_album_art_tonal_backdrop(
    painter: &Painter,
    rect: Rect,
    rounding: CornerRadius,
    art_palette: &M3ePalette,
    _is_dark: bool,
    horizontal: bool,
) {
    let seed = album_art_backdrop_seed(art_palette, horizontal);
    paint_opaque_hct_backdrop(painter, rect, rounding, art_palette, seed);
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
    #[test]
    fn sculpted_decor_vertices_stay_inside_the_ribbon_through_morph_and_breath() {
        use super::*;

        for width in [320.0, 600.25, 800.0, 1120.0] {
            for (playing, phase) in [(false, 0.0), (true, std::f32::consts::FRAC_PI_2)] {
                let wave = SculptedPlaybarCacheKey::new(vec2(width, 90.0), playing, phase);
                let top = wave.top_edge();
                for seed in 1..=6 {
                    for t in [0.0, 0.5, 1.0] {
                        for mesh in SculptedDecorKey::new(wave, seed, Some(seed + 1), t).build() {
                            assert!(mesh.is_valid() && !mesh.is_empty());
                            for v in mesh.vertices {
                                let right = top.partition_point(|p| p.x <= v.pos.x).clamp(1, top.len() - 1);
                                let (a, b) = (top[right - 1], top[right]);
                                let frac = ((v.pos.x - a.x) / (b.x - a.x)).clamp(0.0, 1.0);
                                let upper = egui::lerp(a.y..=b.y, frac);
                                assert!((0.0..=wave.size().x).contains(&v.pos.x), "{:?}", v.pos);
                                assert!(v.pos.y > upper && v.pos.y < wave.size().y - upper, "{:?}", v.pos);
                            }
                        }
                    }
                }
            }
        }
    }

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
        let a = resolve_block_decor(card, "player_controls", 7);
        let b = resolve_block_decor(card, "player_controls", 7);
        assert_eq!(a, b);

        let mut shapes = HashSet::new();
        let mut anchors = HashSet::new();
        for seed in 0..80_u64 {
            let r = resolve_block_decor(card, "player_controls", seed);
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

        let compact = Rect::from_min_size(Pos2::ZERO, vec2(120.0, 54.0));
        let decor = resolve_block_decor(compact, "heatmap", 7);
        assert!(decor.rect.is_positive());
        assert!(decor.rect.height() <= compact.height());
    }

    #[test]
    fn block_decor_keeps_square_bounds_across_card_aspect_ratios() {
        for size in [vec2(600.0, 140.0), vec2(240.0, 240.0), vec2(180.0, 420.0)] {
            let card = Rect::from_min_size(Pos2::ZERO, size);
            let resolved = resolve_block_decor(card, "heatmap", 3);
            assert_eq!(resolved.rect.width(), resolved.rect.height());
        }
    }

    #[test]
    fn reroll_block_decor_advances_seed_and_preserves_stats_mode() {
        let mut cfg = M3eConfig::default();
        assert_eq!(cfg.block_decor_mode, BlockDecorMode::Default);
        assert_eq!(cfg.block_decor_seed, 0);
        reroll_block_decor(&mut cfg);
        assert_eq!(cfg.block_decor_mode, BlockDecorMode::Default);
        assert_eq!(cfg.block_decor_seed, 1);

        cfg.block_decor_mode = BlockDecorMode::Random;
        cfg.block_decor_seed = u64::MAX;
        reroll_block_decor(&mut cfg);
        assert_eq!(cfg.block_decor_mode, BlockDecorMode::Random);
        assert_eq!(cfg.block_decor_seed, 1);
    }

    #[test]
    fn stats_decor_budget_is_identical_for_all_four_equal_tiles() {
        for tile_size in [vec2(100.0, 90.0), vec2(230.0, 82.0), vec2(360.0, 150.0)] {
            let tile = Rect::from_min_size(Pos2::ZERO, tile_size);
            for source_size in [vec2(0.92, 0.98), vec2(0.88, 0.61), vec2(0.65, 1.08)] {
                let budget = stats_decor_budget(tile);
                let fit = source_size * (budget / source_size).min_elem();
                assert!((fit.x / source_size.x - fit.y / source_size.y).abs() < 1e-5);
                let width_share = fit.x / tile.width();
                let height_share = fit.y / tile.height();
                assert!(width_share <= 0.48001 && height_share <= 0.80001);
                assert!((width_share - 0.48).abs() < 1e-5 || (height_share - 0.80).abs() < 1e-5);
            }
            for offset in [Vec2::ZERO, vec2(8.0, 0.0), vec2(0.0, 8.0), vec2(8.0, 8.0)] {
                assert_eq!(stats_decor_budget(tile.translate(offset)), stats_decor_budget(tile));
            }
        }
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
            assert!(mesh.vertices.iter().any(|v| v.color == Color32::TRANSPARENT));
            let mut right_bleed = false;
            let mut bottom_bleed = false;
            for v in &mesh.vertices {
                assert!(v.pos.is_finite());
                assert!(v.pos.y >= tile.top() + tile.height() * 0.18);
                assert!(v.pos.x >= tile.left() + tile.width() * 0.56);
                let sdf = rounded_rect_sdf_per_corner(tile, tile_r, v.pos);
                assert!(sdf <= 1e-3, "{kind:?} vertex outside rounded rect: {sdf}");
                if v.color != Color32::TRANSPARENT {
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
    fn stats_random_shape_is_unique_across_tiles_and_reaches_the_entire_catalog() {
        let stats = [
            StatsDecorKind::Today,
            StatsDecorKind::Week,
            StatsDecorKind::Streak,
            StatsDecorKind::Tracks,
        ];
        let mut seen = HashSet::new();
        for seed in (0..1024).chain([u64::MAX - 1, u64::MAX]) {
            let shapes = stats.map(|stat| stats_random_shape(seed, stat));
            assert_eq!(
                shapes.into_iter().collect::<HashSet<_>>().len(),
                stats.len(),
                "seed {seed}"
            );
            assert_eq!(shapes, stats.map(|stat| stats_random_shape(seed, stat)));
            seen.extend(shapes);
        }
        assert_eq!(seen, OFFICIAL_M3E_SHAPES.into_iter().collect());
    }

    #[test]
    fn stats_random_mode_varies_meshes_across_seeds_and_stays_strictly_right_side() {
        let ctx = egui::Context::default();
        let tile_r = CornerRadius::same(16);
        let tile_bg = Color32::from_gray(28);
        let tile_fg = Color32::WHITE;
        let mut saw_top_right = false;
        let mut saw_bottom_right = false;
        let mut signatures = HashSet::new();

        for size in [vec2(180.0, 72.0), vec2(160.0, 82.0), vec2(130.0, 58.0)] {
            let tile = Rect::from_min_size(pos2(0.0, 0.0), size);
            for kind in [
                StatsDecorKind::Today,
                StatsDecorKind::Week,
                StatsDecorKind::Streak,
                StatsDecorKind::Tracks,
            ] {
                for seed in 1..=64_u64 {
                    let out = ctx.run(egui::RawInput::default(), |ctx| {
                        let painter = ctx.layer_painter(egui::LayerId::background());
                        paint_stats_tile_decor(
                            &painter,
                            tile,
                            tile_r,
                            kind,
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
                    let mut sum_y = 0.0_f32;
                    for v in &mesh.vertices {
                        assert!(v.pos.is_finite());
                        assert!(
                            v.pos.x >= tile.left() + tile.width() * 0.56 - 0.01,
                            "random stats decor vertex {v:?} entered the label lane of {tile:?}"
                        );
                        sum_y += v.pos.y;
                        if v.color != Color32::TRANSPARENT {
                            let sdf = rounded_rect_sdf_per_corner(tile, tile_r, v.pos);
                            assert!(sdf <= 0.1, "random vertex outside clip: {sdf}");
                            assert!(
                                contrast_ratio(tile_fg, v.color) >= 4.5,
                                "random stats fill must keep >= 4.5:1 contrast"
                            );
                        }
                    }
                    let avg_y = sum_y / mesh.vertices.len() as f32;
                    if avg_y < tile.center().y {
                        saw_top_right = true;
                    } else {
                        saw_bottom_right = true;
                    }
                    if kind == StatsDecorKind::Streak && size == vec2(160.0, 82.0) {
                        let first = mesh.vertices[0].pos;
                        signatures.insert((first.x.round() as i32, first.y.round() as i32));
                    }
                }
            }
        }
        assert!(saw_top_right && saw_bottom_right, "expected both TopRight and BottomRight anchors");
        assert!(signatures.len() >= 6, "expected varied stats positions across seeds");
    }

    #[test]
    fn morphed_block_and_stats_decor_emit_valid_clipped_meshes() {
        let ctx = egui::Context::default();
        let pal = sample_palette(true);
        let card = Rect::from_min_size(pos2(20.0, 20.0), vec2(260.0, 140.0));
        let card_r = CornerRadius::same(24);
        let from = resolve_block_decor(card, "test_block", 1);
        let to = resolve_block_decor(card, "test_block", 2);
        for t in [0.0_f32, 0.5, 1.0] {
            let out = ctx.run(egui::RawInput::default(), |ctx| {
                let p = ctx.layer_painter(egui::LayerId::background());
                paint_morphed_block_decor(&p, card, card_r, from, to, t, pal.primary, 0.10);
                paint_stats_tile_decor_morphed(
                    &p,
                    card,
                    card_r,
                    StatsDecorKind::Today,
                    [pal.primary_container, pal.on_primary_container],
                    true,
                    BlockDecorMode::Random,
                    Some(1),
                    2,
                    t,
                );
            });
            let mesh_count = out
                .shapes
                .iter()
                .filter(|cs| matches!(&cs.shape, Shape::Mesh(m) if !m.indices.is_empty()))
                .count();
            assert_eq!(mesh_count, 2, "t={t}: expected 2 morphed decor meshes");
        }
    }

    #[test]
    fn album_art_tonal_backdrop_paints_opaque_base_without_blur() {
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(400.0, 120.0));
        for is_dark in [true, false] {
            let pal = sample_palette(is_dark);
            let expected_base = crate::ui::m3e::shapes::opaque_backdrop_base(&pal, is_dark);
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
                matches!(&cs.shape, Shape::Rect(r) if r.fill == expected_base && r.fill.a() == 255)
            }));
            let mesh_count = out
                .shapes
                .iter()
                .filter(|cs| matches!(&cs.shape, Shape::Mesh(_)))
                .count();
            assert!(
                mesh_count >= 7,
                "expected >= 7 opaque Bản 1 wave/shape meshes, got {mesh_count}"
            );
        }
    }

    #[test]
    fn playbar_decor_restores_two_distinct_clipped_shapes_and_morphs() {
        let ctx = egui::Context::default();
        let pal = sample_palette(true);
        let bar = Rect::from_min_size(pos2(16.0, 600.0), vec2(1200.0, 84.0));
        let bar_r = CornerRadius::same(28);
        let a = resolve_playbar_decor(bar, 3);
        let b = resolve_playbar_decor(bar, 3);
        assert_eq!(a, b);
        for decor in a {
            assert!((decor.rect.width() - decor.rect.height()).abs() < 0.0001);
        }
        assert_ne!(a[0].shape, a[1].shape, "playbar decor shapes must be distinct");
        let c = resolve_playbar_decor(bar, 4);
        assert_ne!(a, c, "rerolling seed must change playbar decor");

        for (prev, t) in [(None, 1.0_f32), (Some(3), 0.5)] {
            let out = ctx.run(egui::RawInput::default(), |ctx| {
                let p = ctx.layer_painter(egui::LayerId::background());
                if prev.is_none() {
                    paint_playbar_decor(&p, bar, bar_r, 4, pal.primary, 0.08);
                } else {
                    paint_playbar_decor_morphed(&p, bar, bar_r, prev, 4, t, pal.primary, 0.08);
                }
            });
            let meshes: Vec<_> = out
                .shapes
                .iter()
                .filter_map(|cs| match &cs.shape {
                    Shape::Mesh(m) if !m.indices.is_empty() => Some(m),
                    _ => None,
                })
                .collect();
            assert_eq!(meshes.len(), 2, "expected 2 playbar decor meshes");
            for m in meshes {
                for v in &m.vertices {
                    let sdf = rounded_rect_sdf_per_corner(bar, bar_r, v.pos);
                    assert!(sdf <= 1.0, "playbar decor vertex leaked past rounded bar: {sdf}");
                }
            }
        }
    }

    #[test]
    fn album_art_tonal_filter_rejects_muddy_brown_and_keeps_layered_waves_clipped() {
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(364.0, 116.0));
        let rounding = CornerRadius::same(24);
        let pal = generate_palette(
            [0x7A, 0x55, 0x3B],
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let base = crate::ui::m3e::shapes::opaque_backdrop_base(&pal, true);
        let (_, base_chroma, _) = crate::ui::artwork::rgb_to_oklch(base.r(), base.g(), base.b());
        assert!(base_chroma <= 0.016, "brown seed must resolve to low-chroma base, got {base_chroma}");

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
            assert!(meshes.len() >= 7, "horizontal={horizontal}: expected >= 7 opaque meshes");
            for m in meshes {
                for v in &m.vertices {
                    assert!(
                        v.color.a() == 255 || v.color == Color32::TRANSPARENT,
                        "album art backdrop must be 100% opaque, got {:?}",
                        v.color
                    );
                    let sdf = rounded_rect_sdf_per_corner(rect, rounding, v.pos);
                    assert!(sdf <= 2.5, "wave vertex {:?} leaked past rounding (sdf={sdf})", v.pos);
                }
            }
        }
    }
}
