//! Curated Android 16 Material 3 Expressive (M3E) 160-point resampled shape engine (Wave UI-1d).
//!
//! Every shape is precomputed once into a static 160-point unit polygon with:
//! - Zero sharp corners
//! - Consistent clockwise screen-space winding (`signed_area > 0`)
//! - Aligned 12 o'clock starting phase (`index 0` at `-PI / 2`)
//! - Uniform arc-length vertex spacing for twist-free morphing with zero per-frame allocations

use std::f32::consts::{FRAC_PI_2, PI, TAU};
use std::sync::OnceLock;

use bong::config::{M3eBackdropDashMode, M3eBackdropPreset, M3eMotionPreset};
use egui::epaint::{Vertex, WHITE_UV};
use egui::{Color32, Mesh, Painter, Pos2, Rect, Shape, Stroke, TextureId, Vec2, pos2, vec2};

use crate::ui::color::unorm_tint;
use crate::ui::m3e::color::M3ePalette;
use crate::ui::m3e::motion::{Spring1D, SpringSpec};

/// Fixed vertex count for every resampled M3E polygon.
pub const SHAPE_POINTS: usize = 160;
pub const BACKDROP_MIN_GAP_PX: f32 = 28.0;
pub const DASH_OUTER_HALO_SCALE: f32 = 1.075;
pub const DASH_EXACT_CONTOUR_SCALE: f32 = 1.0;

const DENSE_SAMPLES: usize = 1024;
const SHAPE_COUNT: usize = 22;
const FEATHER_PX: f32 = 1.25;

/// Curated set of 22 smooth Android 16 Material 3 Expressive shapes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(usize)]
pub enum M3eShapeKind {
    Circle = 0,
    Squircle = 1,
    Cookie4 = 2,
    Cookie7 = 3,
    #[default]
    Cookie9 = 4,
    Cookie12 = 5,
    Clover4 = 6,
    Clover8 = 7,
    SoftBurst = 8,
    Sunny = 9,
    Pentagon = 10,
    Hexagon = 11,
    Pill = 12,
    Oval = 13,
    Arch = 14,
    Flower = 15,
    ClamShell = 16,
    Slanted = 17,
    Gem = 18,
    Diamond = 19,
    Puffy = 20,
    VerySunny = 21,
}

impl M3eShapeKind {
    /// All 22 supported M3E shapes in discriminant order.
    pub const ALL: &'static [Self] = &[
        Self::Circle,
        Self::Squircle,
        Self::Cookie4,
        Self::Cookie7,
        Self::Cookie9,
        Self::Cookie12,
        Self::Clover4,
        Self::Clover8,
        Self::SoftBurst,
        Self::Sunny,
        Self::Pentagon,
        Self::Hexagon,
        Self::Pill,
        Self::Oval,
        Self::Arch,
        Self::Flower,
        Self::ClamShell,
        Self::Slanted,
        Self::Gem,
        Self::Diamond,
        Self::Puffy,
        Self::VerySunny,
    ];

    /// Curated album art shape subset shown in Settings.
    pub const ALBUM_PICKER_SHAPES: &'static [Self] = &[
        Self::Cookie9,
        Self::Circle,
        Self::Squircle,
        Self::Clover4,
        Self::Cookie7,
        Self::SoftBurst,
        Self::Flower,
        Self::Arch,
    ];

    /// Display badge name used in the Living Album Disc status pill.
    #[inline]
    pub const fn badge_name(self) -> &'static str {
        match self {
            Self::Circle => "CIRCLE",
            Self::Squircle => "SQUIRCLE",
            Self::Cookie4 => "COOKIE 4",
            Self::Cookie7 => "COOKIE 7",
            Self::Cookie9 => "COOKIE 9",
            Self::Cookie12 => "COOKIE 12",
            Self::Clover4 => "CLOVER 4",
            Self::Clover8 => "CLOVER 8",
            Self::SoftBurst => "SOFT BURST",
            Self::Sunny => "SUNNY",
            Self::Pentagon => "PENTAGON",
            Self::Hexagon => "HEXAGON",
            Self::Pill => "PILL",
            Self::Oval => "OVAL",
            Self::Arch => "ARCH",
            Self::Flower => "FLOWER",
            Self::ClamShell => "CLAM SHELL",
            Self::Slanted => "SLANTED",
            Self::Gem => "GEM",
            Self::Diamond => "DIAMOND",
            Self::Puffy => "PUFFY",
            Self::VerySunny => "VERY SUNNY",
        }
    }

    /// Canonical snake_case identifier persisted in `M3eConfig::album_shape`.
    #[inline]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Circle => "circle",
            Self::Squircle => "squircle",
            Self::Cookie4 => "cookie_4",
            Self::Cookie7 => "cookie_7",
            Self::Cookie9 => "cookie_9",
            Self::Cookie12 => "cookie_12",
            Self::Clover4 => "clover_4",
            Self::Clover8 => "clover_8",
            Self::SoftBurst => "soft_burst",
            Self::Sunny => "sunny",
            Self::Pentagon => "pentagon",
            Self::Hexagon => "hexagon",
            Self::Pill => "pill",
            Self::Oval => "oval",
            Self::Arch => "arch",
            Self::Flower => "flower",
            Self::ClamShell => "clam_shell",
            Self::Slanted => "slanted",
            Self::Gem => "gem",
            Self::Diamond => "diamond",
            Self::Puffy => "puffy",
            Self::VerySunny => "very_sunny",
        }
    }

    /// Parses a shape identifier case-insensitively, falling back to `Cookie9`.
    pub fn from_id(id: &str) -> Self {
        match id.trim().to_ascii_lowercase().as_str() {
            "circle" => Self::Circle,
            "squircle" => Self::Squircle,
            "cookie_4" => Self::Cookie4,
            "cookie_7" => Self::Cookie7,
            "cookie_9" => Self::Cookie9,
            "cookie_12" => Self::Cookie12,
            "clover_4" => Self::Clover4,
            "clover_8" => Self::Clover8,
            "soft_burst" => Self::SoftBurst,
            "sunny" => Self::Sunny,
            "pentagon" => Self::Pentagon,
            "hexagon" => Self::Hexagon,
            "pill" => Self::Pill,
            "oval" => Self::Oval,
            "arch" => Self::Arch,
            "flower" => Self::Flower,
            "clam_shell" => Self::ClamShell,
            "slanted" => Self::Slanted,
            "gem" => Self::Gem,
            "diamond" => Self::Diamond,
            "puffy" => Self::Puffy,
            "very_sunny" => Self::VerySunny,
            _ => Self::Cookie9,
        }
    }

    /// Returns the precomputed, arc-length-uniform 160-point unit polygon for this shape.
    #[inline]
    pub fn polygon(self) -> &'static ShapePolygon {
        &cached_polygons()[self as usize]
    }
}

/// 160-point unit polygon centered at `(0.0, 0.0)` with radius `<= 1.0`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShapePolygon {
    pub points: [[f32; 2]; SHAPE_POINTS],
}

impl ShapePolygon {
    /// Signed shoelace area (`> 0` for clockwise screen-space winding where `+y` is down).
    pub fn signed_area(&self) -> f32 {
        let mut sum = 0.0_f32;
        for i in 0..SHAPE_POINTS {
            let [x0, y0] = self.points[i];
            let [x1, y1] = self.points[(i + 1) % SHAPE_POINTS];
            sum += x0 * y1 - x1 * y0;
        }
        0.5 * sum
    }
}

/// Smoothly morphs between two phase-aligned 160-point polygons with zero heap allocations.
/// Supports spring overshoot (`t` safely clamped to `-0.15..=1.15`).
pub fn morph_shapes(a: &ShapePolygon, b: &ShapePolygon, t: f32) -> ShapePolygon {
    if !t.is_finite() {
        return *a;
    }
    let t = t.clamp(-0.15, 1.15);
    if t == 0.0 {
        return *a;
    }
    if t == 1.0 {
        return *b;
    }

    let mut points = [[0.0_f32; 2]; SHAPE_POINTS];
    for (i, dst) in points.iter_mut().enumerate() {
        let [ax, ay] = a.points[i];
        let [bx, by] = b.points[i];
        dst[0] = ax + (bx - ax) * t;
        dst[1] = ay + (by - ay) * t;
    }
    ShapePolygon { points }
}

/// Event-driven M3E morph cycle used for upright album art while playing.
pub const PLAYING_DISC_MORPH_SHAPES: [M3eShapeKind; 7] = [
    M3eShapeKind::Cookie9,
    M3eShapeKind::ClamShell,
    M3eShapeKind::Puffy,
    M3eShapeKind::Flower,
    M3eShapeKind::Clover8,
    M3eShapeKind::SoftBurst,
    M3eShapeKind::Cookie12,
];

/// Returns the arithmetic vertex centroid of a 160-point polygon.
pub fn polygon_centroid(poly: &ShapePolygon) -> [f32; 2] {
    let mut sx = 0.0_f32;
    let mut sy = 0.0_f32;
    for &[x, y] in &poly.points {
        sx += x;
        sy += y;
    }
    let inv = 1.0 / SHAPE_POINTS as f32;
    [sx * inv, sy * inv]
}

/// Rotates a `ShapePolygon` clockwise around `(0.0, 0.0)` by `angle_rad` without heap allocation.
pub fn rotate_polygon(poly: &ShapePolygon, angle_rad: f32) -> ShapePolygon {
    if !angle_rad.is_finite() || angle_rad == 0.0 {
        return *poly;
    }
    let (sin_a, cos_a) = angle_rad.sin_cos();
    let mut points = [[0.0_f32; 2]; SHAPE_POINTS];
    for (i, dst) in points.iter_mut().enumerate() {
        let [x, y] = poly.points[i];
        dst[0] = x * cos_a - y * sin_a;
        dst[1] = x * sin_a + y * cos_a;
    }
    ShapePolygon { points }
}

/// Paints a soft UNORM-safe silhouette shadow offset behind a morphed shape.
pub fn paint_shape_shadow(
    painter: &Painter,
    rect: Rect,
    poly: &ShapePolygon,
    offset: Vec2,
    color: Color32,
) {
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    paint_morphed_artwork(
        painter,
        rect.translate(offset),
        poly,
        None,
        color,
        Color32::WHITE,
    );
}

/// Walks a closed world-space polyline and paints crisp dashed segments.
fn paint_dashed_closed_loop(
    painter: &Painter,
    pts: &[Pos2],
    dash_px: f32,
    gap_px: f32,
    stroke: Stroke,
) {
    let n = pts.len();
    if n < 2 || dash_px <= 0.5 || gap_px <= 0.0 || stroke.width <= 0.0 {
        return;
    }
    let period = dash_px + gap_px;
    let mut dist = 0.0_f32;
    let mut active_seg: Vec<Pos2> = Vec::with_capacity(16);

    for i in 0..n {
        let p0 = pts[i];
        let p1 = pts[(i + 1) % n];
        let edge = p1 - p0;
        let len = edge.length();
        if !len.is_finite() || len <= 1e-4 {
            continue;
        }
        let mut s = 0.0_f32;
        while s < len - 1e-4 {
            let phase = (dist + s).rem_euclid(period);
            if phase < dash_px {
                let rem_dash = dash_px - phase;
                let step = rem_dash.min(len - s);
                let a = p0 + edge * (s / len);
                let b = p0 + edge * ((s + step) / len);
                if active_seg.is_empty() {
                    active_seg.push(a);
                }
                active_seg.push(b);
                s += step;
                if (dist + s).rem_euclid(period) >= dash_px - 1e-3 {
                    if active_seg.len() >= 2 {
                        painter.add(Shape::line(std::mem::take(&mut active_seg), stroke));
                    } else {
                        active_seg.clear();
                    }
                }
            } else {
                if active_seg.len() >= 2 {
                    painter.add(Shape::line(std::mem::take(&mut active_seg), stroke));
                } else {
                    active_seg.clear();
                }
                let rem_gap = period - phase;
                let step = rem_gap.min(len - s);
                s += step;
            }
        }
        dist += len;
    }
    if active_seg.len() >= 2 {
        painter.add(Shape::line(active_seg, stroke));
    }
}

/// Paints a dashed perimeter stroke around any 160-point `ShapePolygon` inside `rect`.
#[allow(dead_code)]
pub fn paint_dashed_polygon_stroke(
    painter: &Painter,
    rect: Rect,
    poly: &ShapePolygon,
    dash_px: f32,
    gap_px: f32,
    stroke: Stroke,
) {
    if rect.width() <= 1.0 || rect.height() <= 1.0 {
        return;
    }
    let c = rect.center();
    let hw = rect.width() * 0.5;
    let hh = rect.height() * 0.5;
    let world: Vec<Pos2> = poly
        .points
        .iter()
        .map(|&[x, y]| pos2(c.x + x * hw, c.y + y * hh))
        .collect();
    paint_dashed_closed_loop(painter, &world, dash_px, gap_px, stroke);
}

/// Paints a dashed rounded-rectangle outline (used for `Sửa & Ghim` Edit Mode).
#[allow(dead_code)]
pub fn paint_dashed_rect_stroke(
    painter: &Painter,
    rect: Rect,
    radius: f32,
    dash_px: f32,
    gap_px: f32,
    stroke: Stroke,
) {
    if rect.width() <= 2.0 || rect.height() <= 2.0 {
        return;
    }
    let r = radius.clamp(0.0, rect.width().min(rect.height()) * 0.5);
    let mut pts = Vec::with_capacity(64);
    let corner_steps = 8usize;
    let push_corner = |pts: &mut Vec<Pos2>, center: Pos2, a0: f32, a1: f32| {
        for s in 0..=corner_steps {
            let a = a0 + (a1 - a0) * (s as f32 / corner_steps as f32);
            pts.push(pos2(center.x + r * a.cos(), center.y + r * a.sin()));
        }
    };
    push_corner(&mut pts, pos2(rect.right() - r, rect.top() + r), -FRAC_PI_2, 0.0);
    push_corner(&mut pts, pos2(rect.right() - r, rect.bottom() - r), 0.0, FRAC_PI_2);
    push_corner(&mut pts, pos2(rect.left() + r, rect.bottom() - r), FRAC_PI_2, PI);
    push_corner(&mut pts, pos2(rect.left() + r, rect.top() + r), PI, PI + FRAC_PI_2);
    paint_dashed_closed_loop(painter, &pts, dash_px, gap_px, stroke);
}

/// A single deterministic shape placed in the Zero-Overlap M3E backdrop composition.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BackdropShapeInstance {
    pub kind: M3eShapeKind,
    pub center: Pos2,
    pub radius: f32,
    pub rotation_rad: f32,
    pub tone_slot: u8,
    pub dashed: bool,
}

#[derive(Clone, Copy)]
struct SplitMix64(u64);

impl SplitMix64 {
    fn new(seed: u64) -> Self {
        Self(seed ^ 0x9E37_79B9_7F4A_7C15)
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn next_f32(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32) / ((1u32 << 24) as f32)
    }

    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.next_f32()
    }
}

const BACKDROP_ORGANIC_SHAPES: [M3eShapeKind; 11] = [
    M3eShapeKind::Arch,
    M3eShapeKind::ClamShell,
    M3eShapeKind::Puffy,
    M3eShapeKind::Cookie7,
    M3eShapeKind::Cookie9,
    M3eShapeKind::Cookie12,
    M3eShapeKind::Clover4,
    M3eShapeKind::Clover8,
    M3eShapeKind::Flower,
    M3eShapeKind::Squircle,
    M3eShapeKind::Circle,
];

const BACKDROP_TENSION_SHAPES: [M3eShapeKind; 7] = [
    M3eShapeKind::Slanted,
    M3eShapeKind::Gem,
    M3eShapeKind::Pentagon,
    M3eShapeKind::Diamond,
    M3eShapeKind::Pill,
    M3eShapeKind::SoftBurst,
    M3eShapeKind::VerySunny,
];

/// Computes the exact world-space dashed polyline vertices for a backdrop shape from the
/// exact same 160-point polygon vertices at either `1.0×` or `1.075×` scale.
pub fn dashed_contour_vertices(
    center: Pos2,
    radius: f32,
    poly: &ShapePolygon,
    dash_mode: M3eBackdropDashMode,
) -> [Pos2; SHAPE_POINTS] {
    let scale = match dash_mode {
        M3eBackdropDashMode::OuterHalo => DASH_OUTER_HALO_SCALE,
        M3eBackdropDashMode::ExactContour => DASH_EXACT_CONTOUR_SCALE,
    };
    let r = radius.max(0.0) * scale;
    let mut out = [Pos2::ZERO; SHAPE_POINTS];
    for (i, &[px, py]) in poly.points.iter().enumerate() {
        out[i] = pos2(center.x + px * r, center.y + py * r);
    }
    out
}

fn can_place_backdrop_shape(
    placed: &[BackdropShapeInstance],
    center: Pos2,
    radius: f32,
    dashed: bool,
) -> bool {
    let eff_r = if dashed {
        radius * DASH_OUTER_HALO_SCALE
    } else {
        radius
    };
    placed.iter().all(|other| {
        let other_eff = if other.dashed {
            other.radius * DASH_OUTER_HALO_SCALE
        } else {
            other.radius
        };
        let min_dist = eff_r + other_eff + BACKDROP_MIN_GAP_PX + 0.5;
        center.distance(other.center) >= min_dist
    })
}

/// Deterministically generates non-overlapping perimeter M3E backdrop shapes while keeping
/// the central UI stage quiet (`Center Quiet Zone`).
pub fn generate_backdrop_composition(
    viewport_rect: Rect,
    preset: M3eBackdropPreset,
    seed: u64,
) -> Vec<BackdropShapeInstance> {
    if preset == M3eBackdropPreset::Clean
        || viewport_rect.width() <= 1.0
        || viewport_rect.height() <= 1.0
    {
        return Vec::new();
    }

    let w = viewport_rect.width();
    let h = viewport_rect.height();
    let min_dim = w.min(h);

    let preset_salt: u64 = match preset {
        M3eBackdropPreset::Editorial => 0x1111_2222_3333_4444,
        M3eBackdropPreset::Tension => 0x5555_6666_7777_8888,
        M3eBackdropPreset::Gallery => 0x9999_AAAA_BBBB_CCCC,
        M3eBackdropPreset::Minimal => 0xDDDD_EEEE_FFFF_0000,
        M3eBackdropPreset::Clean => 0,
    };
    let mut rng = SplitMix64::new(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ preset_salt);

    // Perimeter anchor zones surrounding the calm Center Quiet Zone.
    let anchor_specs: &[(f32, f32, f32, bool, u8)] = match preset {
        M3eBackdropPreset::Editorial => &[
            (0.08, 0.16, 0.24, false, 0),
            (0.92, 0.18, 0.22, false, 1),
            (0.91, 0.88, 0.27, true, 2),
            (0.09, 0.85, 0.16, false, 1),
            (0.42, 0.12, 0.055, false, 4),
            (0.64, 0.12, 0.062, true, 3),
            (0.05, 0.50, 0.075, false, 3),
            (0.50, 0.91, 0.068, false, 0),
            (0.75, 0.60, 0.045, false, 4),
        ],
        M3eBackdropPreset::Tension => &[
            (0.09, 0.16, 0.22, true, 1),
            (0.91, 0.17, 0.21, false, 0),
            (0.90, 0.86, 0.25, true, 2),
            (0.10, 0.84, 0.18, false, 3),
            (0.35, 0.11, 0.065, false, 4),
            (0.66, 0.13, 0.060, true, 1),
            (0.95, 0.51, 0.070, false, 4),
            (0.05, 0.49, 0.068, true, 2),
            (0.48, 0.90, 0.064, false, 3),
        ],
        M3eBackdropPreset::Gallery => &[
            (0.07, 0.14, 0.20, false, 0),
            (0.93, 0.15, 0.20, true, 1),
            (0.92, 0.86, 0.22, false, 2),
            (0.08, 0.86, 0.19, true, 0),
            (0.30, 0.10, 0.055, false, 3),
            (0.52, 0.09, 0.050, false, 4),
            (0.72, 0.10, 0.055, true, 2),
            (0.95, 0.50, 0.070, false, 3),
            (0.05, 0.50, 0.070, false, 4),
            (0.34, 0.91, 0.056, true, 1),
            (0.64, 0.91, 0.056, false, 3),
        ],
        M3eBackdropPreset::Minimal => &[
            (0.09, 0.18, 0.22, false, 0),
            (0.91, 0.84, 0.24, true, 2),
            (0.90, 0.16, 0.12, false, 1),
            (0.11, 0.84, 0.11, false, 4),
        ],
        M3eBackdropPreset::Clean => &[],
    };

    let mut placed = Vec::with_capacity(anchor_specs.len());
    for (slot_idx, &(nx, ny, r_frac, dashed, tone_slot)) in anchor_specs.iter().enumerate() {
        let pick_tension = match preset {
            M3eBackdropPreset::Tension => slot_idx % 2 == 0,
            M3eBackdropPreset::Gallery => slot_idx % 3 == 1,
            _ => slot_idx >= 4 && slot_idx % 2 == 0,
        };
        let kind = if pick_tension {
            BACKDROP_TENSION_SHAPES[(rng.next_u64() as usize) % BACKDROP_TENSION_SHAPES.len()]
        } else {
            BACKDROP_ORGANIC_SHAPES[(rng.next_u64() as usize) % BACKDROP_ORGANIC_SHAPES.len()]
        };

        let base_r = (min_dim * r_frac).clamp(20.0, min_dim * 0.36);
        let rot = rng.range(-0.55, 0.55);

        for attempt in 0..8usize {
            let jitter_scale = if attempt == 0 { 0.02 } else { 0.045 };
            let jx = rng.range(-jitter_scale, jitter_scale) * w;
            let jy = rng.range(-jitter_scale, jitter_scale) * h;
            let r_scale = 1.0 - (attempt as f32) * 0.07;
            let r = (base_r * r_scale).max(16.0);
            let center = pos2(
                viewport_rect.left() + (nx * w + jx).clamp(0.0, w),
                viewport_rect.top() + (ny * h + jy).clamp(0.0, h),
            );
            if can_place_backdrop_shape(&placed, center, r, dashed) {
                placed.push(BackdropShapeInstance {
                    kind,
                    center,
                    radius: r,
                    rotation_rad: rot,
                    tone_slot,
                    dashed,
                });
                break;
            }
        }
    }

    placed
}

/// Paints the deterministic Zero-Overlap M3E Expressive Backdrop across all 5 presets
/// (`Editorial`, `Tension`, `Gallery`, `Minimal`, `Clean`) with exact `1.0×` or `1.075×`
/// dashed contours derived directly from each shape's 160-point vertices.
pub fn paint_m3e_backdrop(
    painter: &Painter,
    viewport_rect: Rect,
    palette: &M3ePalette,
    preset: M3eBackdropPreset,
    dash_mode: M3eBackdropDashMode,
    seed: u64,
) {
    if viewport_rect.width() <= 1.0 || viewport_rect.height() <= 1.0 {
        return;
    }
    let clipped = painter.with_clip_rect(viewport_rect);
    clipped.rect_filled(viewport_rect, egui::CornerRadius::ZERO, palette.bg_base);

    let instances = generate_backdrop_composition(viewport_rect, preset, seed);
    for inst in instances {
        let poly = rotate_polygon(inst.kind.polygon(), inst.rotation_rad);
        let rect = Rect::from_center_size(inst.center, Vec2::splat(inst.radius * 2.0));
        let fill = match inst.tone_slot {
            0 => unorm_tint(palette.bg_pastel, 0.88),
            1 => unorm_tint(palette.bg_lobe, 0.90),
            2 => unorm_tint(palette.bg_scallop, 0.92),
            3 => unorm_tint(palette.bg_doodle, 0.78),
            _ => unorm_tint(palette.bg_doodle_2, 0.82),
        };
        paint_morphed_artwork(&clipped, rect, &poly, None, fill, Color32::WHITE);
        if inst.dashed {
            let pts = dashed_contour_vertices(inst.center, inst.radius, &poly, dash_mode);
            let dash_px = (inst.radius * 0.085).clamp(6.0, 10.0);
            paint_dashed_closed_loop(
                &clipped,
                &pts,
                dash_px,
                dash_px,
                Stroke::new(2.0_f32, unorm_tint(palette.bg_dash, 0.72)),
            );
        }
    }
}

/// Compatibility wrapper painting the default `Editorial` + `OuterHalo` M3E backdrop.
pub fn paint_m3e_collage_backdrop(painter: &Painter, viewport_rect: Rect, palette: &M3ePalette) {
    paint_m3e_backdrop(
        painter,
        viewport_rect,
        palette,
        M3eBackdropPreset::Editorial,
        M3eBackdropDashMode::OuterHalo,
        0,
    );
}

/// Persistent spring state for a hover-morphing tile (`Squircle` at rest -> `target` on hover).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HoverMorphTileState {
    pub hover_spring: Spring1D,
}

impl Default for HoverMorphTileState {
    fn default() -> Self {
        Self {
            hover_spring: Spring1D::new(0.0, SpringSpec::default()),
        }
    }
}

impl HoverMorphTileState {
    pub fn step(&mut self, hovered: bool, motion: M3eMotionPreset, dt_secs: f32) -> bool {
        self.hover_spring.set_spec(SpringSpec::from_preset(motion));
        self.hover_spring.set_target(if hovered { 1.0 } else { 0.0 });
        self.hover_spring.step(dt_secs)
    }
}

/// Paints a square cover tile that rests in `Squircle` and spring-morphs into `target_shape`
/// on hover with subtle scale-up and a centered `tertiary` circular play badge pop-in.
#[allow(clippy::too_many_arguments)]
pub fn paint_hover_morph_tile(
    painter: &Painter,
    rect: Rect,
    rest_shape: M3eShapeKind,
    target_shape: M3eShapeKind,
    t: f32,
    tex_id: Option<TextureId>,
    fallback_fill: Color32,
    palette: &M3ePalette,
) {
    if rect.width() <= 1.0 || rect.height() <= 1.0 {
        return;
    }
    let t_clamped = t.clamp(0.0, 1.0);
    let scale = 1.0 + 0.055 * t.clamp(-0.08, 1.12);
    let draw_rect = Rect::from_center_size(rect.center(), rect.size() * scale);
    let poly = morph_shapes(rest_shape.polygon(), target_shape.polygon(), t);

    paint_morphed_artwork(
        painter,
        draw_rect,
        &poly,
        tex_id,
        fallback_fill,
        Color32::WHITE,
    );

    if t_clamped > 0.04 {
        let dim = draw_rect.width().min(draw_rect.height());
        let badge_r = (dim * 0.21).clamp(11.0, 22.0) * (0.65 + 0.35 * t_clamped);
        let badge_bg = unorm_tint(palette.tertiary, 0.94 * t_clamped);
        let badge_fg = unorm_tint(palette.on_tertiary, t_clamped);
        painter.circle_filled(draw_rect.center(), badge_r, badge_bg);

        let tri_r = badge_r * 0.44;
        let ox = tri_r * 0.14;
        let c = draw_rect.center();
        painter.add(Shape::convex_polygon(
            vec![
                pos2(c.x - tri_r * 0.72 + ox, c.y - tri_r),
                pos2(c.x + tri_r + ox, c.y),
                pos2(c.x - tri_r * 0.72 + ox, c.y + tri_r),
            ],
            badge_fg,
            Stroke::NONE,
        ));
    }
}

/// Paints a morphed M3E shape as a triangle-fan `egui::Mesh` with a `1.25 px` anti-aliased
/// perimeter feather ring inside `rect`.
///
/// Maps UV `(0.5, 0.5)` at center and `(0.5 + x * 0.5, 0.5 + y * 0.5)` on the perimeter
/// when `texture_id` is `Some`, or fills with `fallback_fill` when `texture_id` is `None`.
pub fn paint_morphed_artwork(
    painter: &Painter,
    rect: Rect,
    poly: &ShapePolygon,
    texture_id: Option<TextureId>,
    fallback_fill: Color32,
    tint: Color32,
) {
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }

    let center = rect.center();
    let half_w = rect.width() * 0.5;
    let half_h = rect.height() * 0.5;

    let (mut mesh, color, textured) = match texture_id {
        Some(tex) => (Mesh::with_texture(tex), tint, true),
        None => (Mesh::default(), fallback_fill, false),
    };

    mesh.vertices.reserve(1 + 2 * SHAPE_POINTS);
    mesh.indices.reserve(3 * SHAPE_POINTS * 3);

    mesh.vertices.push(Vertex {
        pos: center,
        uv: if textured { pos2(0.5, 0.5) } else { WHITE_UV },
        color,
    });

    let mut inner_pos = [Pos2::ZERO; SHAPE_POINTS];
    let mut inner_uv = [WHITE_UV; SHAPE_POINTS];

    for (i, &[px, py]) in poly.points.iter().enumerate() {
        let pos = pos2(center.x + px * half_w, center.y + py * half_h);
        let uv = if textured {
            pos2(
                (0.5 + px * 0.5).clamp(0.0, 1.0),
                (0.5 + py * 0.5).clamp(0.0, 1.0),
            )
        } else {
            WHITE_UV
        };
        inner_pos[i] = pos;
        inner_uv[i] = uv;
        mesh.vertices.push(Vertex { pos, uv, color });
    }

    let norm_or_zero = |v: Vec2| -> Vec2 {
        let len = v.length();
        if len > 1e-6 { v / len } else { Vec2::ZERO }
    };

    for i in 0..SHAPE_POINTS {
        let p_prev = inner_pos[(i + SHAPE_POINTS - 1) % SHAPE_POINTS];
        let p_curr = inner_pos[i];
        let p_next = inner_pos[(i + 1) % SHAPE_POINTS];
        let e0 = p_curr - p_prev;
        let e1 = p_next - p_curr;
        // Clockwise screen-space (+y down) outward edge normal is (dy, -dx).
        let n0 = norm_or_zero(vec2(e0.y, -e0.x));
        let n1 = norm_or_zero(vec2(e1.y, -e1.x));
        let mut n = norm_or_zero(n0 + n1);
        if n == Vec2::ZERO {
            n = norm_or_zero(p_curr - center);
        }
        mesh.vertices.push(Vertex {
            pos: p_curr + n * FEATHER_PX,
            uv: inner_uv[i],
            color: Color32::TRANSPARENT,
        });
    }

    for i in 0..SHAPE_POINTS {
        let next_i = (i + 1) % SHAPE_POINTS;
        let curr = (1 + i) as u32;
        let next = (1 + next_i) as u32;
        let outer_curr = (1 + SHAPE_POINTS + i) as u32;
        let outer_next = (1 + SHAPE_POINTS + next_i) as u32;
        mesh.indices.extend_from_slice(&[0, curr, next]);
        mesh.indices.extend_from_slice(&[curr, outer_curr, outer_next]);
        mesh.indices.extend_from_slice(&[curr, outer_next, next]);
    }

    painter.add(Shape::mesh(mesh));
}

/// Paints 3 purely static organic M3E background blobs (`Cookie9`, `Clover4`, `Flower`)
/// using low-alpha `unorm_tint` tonal washes when custom wallpaper is off.
///
/// Zero animation, zero timers, and zero repaint requests.
pub fn paint_static_organic_blobs(painter: &Painter, bounds: Rect, palette: &M3ePalette) {
    paint_m3e_collage_backdrop(painter, bounds, palette);
}

fn cached_polygons() -> &'static [ShapePolygon; SHAPE_COUNT] {
    static CACHE: OnceLock<[ShapePolygon; SHAPE_COUNT]> = OnceLock::new();
    CACHE.get_or_init(|| {
        let mut out = [ShapePolygon {
            points: [[0.0; 2]; SHAPE_POINTS],
        }; SHAPE_COUNT];
        for &kind in M3eShapeKind::ALL {
            out[kind as usize] = build_shape_polygon(kind);
        }
        out
    })
}

fn build_shape_polygon(kind: M3eShapeKind) -> ShapePolygon {
    match kind {
        M3eShapeKind::Circle => resample_uniform(&sample_polar(|_| 1.0)),
        M3eShapeKind::Squircle => resample_uniform(&sample_polar(|phi| {
            let (s, c) = phi.sin_cos();
            let denom = (s.abs().powi(4) + c.abs().powi(4)).powf(0.25);
            1.0 / denom.max(1e-4)
        })),
        M3eShapeKind::Cookie4 => resample_uniform(&sample_polar(|phi| {
            0.87 + 0.125 * (4.0 * phi).cos() + 0.015 * (8.0 * phi).cos()
        })),
        M3eShapeKind::Cookie7 => resample_uniform(&sample_polar(|phi| {
            0.90 + 0.095 * (7.0 * phi).cos() + 0.010 * (14.0 * phi).cos()
        })),
        M3eShapeKind::Cookie9 => resample_uniform(&sample_polar(|phi| {
            0.91 + 0.085 * (9.0 * phi).cos() + 0.008 * (18.0 * phi).cos()
        })),
        M3eShapeKind::Cookie12 => resample_uniform(&sample_polar(|phi| {
            0.925 + 0.070 * (12.0 * phi).cos() + 0.006 * (24.0 * phi).cos()
        })),
        M3eShapeKind::Clover4 => resample_uniform(&sample_polar(|phi| {
            0.78 - 0.20 * (4.0 * phi).cos() + 0.03 * (8.0 * phi).cos()
        })),
        M3eShapeKind::Clover8 => resample_uniform(&sample_polar(|phi| {
            0.82 + 0.165 * (8.0 * phi).cos() - 0.025 * (16.0 * phi).cos()
        })),
        M3eShapeKind::SoftBurst => resample_uniform(&sample_polar(|phi| {
            0.84 + 0.145 * (10.0 * phi).cos() + 0.025 * (20.0 * phi).cos()
        })),
        M3eShapeKind::Sunny => resample_uniform(&sample_polar(|phi| {
            0.83 + 0.155 * (8.0 * phi).cos() + 0.032 * (16.0 * phi).cos()
        })),
        M3eShapeKind::Pentagon => resample_uniform(&sample_rounded_ngon(5, 0.28)),
        M3eShapeKind::Hexagon => resample_uniform(&sample_rounded_ngon(6, 0.25)),
        M3eShapeKind::Pill => resample_uniform(&sample_pill(1.0, 0.58)),
        M3eShapeKind::Oval => resample_uniform(&sample_oval(1.0, 0.72)),
        M3eShapeKind::Arch => resample_uniform(&sample_arch()),
        M3eShapeKind::Flower => resample_uniform(&sample_polar(|phi| {
            0.80 + 0.19 * (6.0 * phi).cos() - 0.02 * (12.0 * phi).cos()
        })),
        M3eShapeKind::ClamShell => resample_uniform(&sample_polar(|phi| {
            0.80 - 0.14 * (2.0 * phi).cos() + 0.06 * (4.0 * phi).cos() + 0.03 * (6.0 * phi).cos()
        })),
        M3eShapeKind::Slanted => resample_uniform(&sample_slanted_rect()),
        M3eShapeKind::Gem => resample_uniform(&scale_xy(&sample_rounded_ngon(6, 0.14), 0.86, 1.0)),
        M3eShapeKind::Diamond => {
            resample_uniform(&scale_xy(&sample_rounded_ngon(4, 0.18), 0.82, 1.0))
        }
        M3eShapeKind::Puffy => resample_uniform(&sample_polar(|phi| {
            0.84 - 0.13 * (4.0 * phi).cos() + 0.035 * (2.0 * phi).cos()
        })),
        M3eShapeKind::VerySunny => resample_uniform(&sample_polar(|phi| {
            0.82 + 0.165 * (12.0 * phi).cos() + 0.035 * (24.0 * phi).cos()
        })),
    }
}

fn scale_xy(pts: &[[f32; 2]], sx: f32, sy: f32) -> Vec<[f32; 2]> {
    pts.iter().map(|&[x, y]| [x * sx, y * sy]).collect()
}

/// Samples a sheared rounded rectangle point-symmetric about `(0, 0)`, rotated to keep
/// vertex 0 strictly on the 12 o'clock `-Y` axis.
fn sample_slanted_rect() -> Vec<[f32; 2]> {
    let base = sample_rounded_ngon(4, 0.22);
    let mut sheared: Vec<[f32; 2]> = base
        .iter()
        .map(|&[x, y]| {
            let rx = (x - y) * 0.707_106_77;
            let ry = (x + y) * 0.707_106_77;
            [rx * 1.05 - ry * 0.26, ry * 0.84]
        })
        .collect();
    // Re-index to the exact ray intersection with the -Y axis (x ~ 0, y < 0).
    let start_idx = sheared
        .iter()
        .enumerate()
        .filter(|(_, [_, y])| *y < 0.0)
        .min_by(|(_, [ax, _]), (_, [bx, _])| ax.abs().total_cmp(&bx.abs()))
        .map(|(i, _)| i)
        .unwrap_or(0);
    sheared.rotate_left(start_idx);
    sheared[0][0] = 0.0;
    sheared
}

/// Samples a smooth clockwise polar curve with `phi = 0` at 12 o'clock (`-PI / 2`).
fn sample_polar(radius_fn: impl Fn(f32) -> f32) -> [[f32; 2]; DENSE_SAMPLES] {
    let mut raw = [[0.0_f32; 2]; DENSE_SAMPLES];
    for (i, dst) in raw.iter_mut().enumerate() {
        let phi = (i as f32 / DENSE_SAMPLES as f32) * TAU;
        let r = radius_fn(phi).max(0.05);
        let (s, c) = phi.sin_cos();
        // phi=0 -> (0, -r) at 12 o'clock; increasing phi sweeps clockwise in screen space.
        dst[0] = r * s;
        dst[1] = -r * c;
    }
    raw
}

/// Samples a smooth horizontal ellipse centered at `(0, 0)`, starting at `(0, -ry)` (12 o'clock).
fn sample_oval(rx: f32, ry: f32) -> [[f32; 2]; DENSE_SAMPLES] {
    let mut raw = [[0.0_f32; 2]; DENSE_SAMPLES];
    for (i, dst) in raw.iter_mut().enumerate() {
        let phi = (i as f32 / DENSE_SAMPLES as f32) * TAU;
        let (s, c) = phi.sin_cos();
        dst[0] = rx * s;
        dst[1] = -ry * c;
    }
    raw
}

fn push_line(pts: &mut Vec<[f32; 2]>, p0: [f32; 2], p1: [f32; 2], segs: usize) {
    for s in 0..segs {
        let u = s as f32 / segs as f32;
        pts.push([p0[0] + (p1[0] - p0[0]) * u, p0[1] + (p1[1] - p0[1]) * u]);
    }
}

fn push_arc(
    pts: &mut Vec<[f32; 2]>,
    cx: f32,
    cy: f32,
    rad: f32,
    a0: f32,
    a1: f32,
    segs: usize,
) {
    for s in 0..segs {
        let a = a0 + (a1 - a0) * (s as f32 / segs as f32);
        pts.push([cx + rad * a.cos(), cy + rad * a.sin()]);
    }
}

/// Samples a `C^1` rounded regular `n`-gon (Minkowski sum of inner `n`-gon + fillet disk),
/// starting at the exact 12 o'clock midpoint of the top corner arc.
fn sample_rounded_ngon(sides: usize, fillet_r: f32) -> Vec<[f32; 2]> {
    let inner_r = (1.0 - fillet_r).max(0.1);
    let n = sides as f32;
    let step = TAU / n;
    let half_arc = PI / n;

    let arc_segs = 64;
    let edge_segs = 48;

    let mut poly = Vec::with_capacity(sides * (arc_segs + edge_segs));
    let corner_center = |k: usize| -> (f32, f32, f32) {
        let theta = -FRAC_PI_2 + k as f32 * step;
        (inner_r * theta.cos(), inner_r * theta.sin(), theta)
    };

    let (cx0, cy0, th0) = corner_center(0);
    push_arc(&mut poly, cx0, cy0, fillet_r, th0, th0 + half_arc, arc_segs / 2);

    for k in 0..sides {
        let (cx_a, cy_a, th_a) = corner_center(k);
        let (cx_b, cy_b, th_b) = corner_center((k + 1) % sides);
        let end_a = [
            cx_a + fillet_r * (th_a + half_arc).cos(),
            cy_a + fillet_r * (th_a + half_arc).sin(),
        ];
        let start_b = [
            cx_b + fillet_r * (th_b - half_arc).cos(),
            cy_b + fillet_r * (th_b - half_arc).sin(),
        ];
        push_line(&mut poly, end_a, start_b, edge_segs);
        if k + 1 < sides {
            push_arc(
                &mut poly,
                cx_b,
                cy_b,
                fillet_r,
                th_b - half_arc,
                th_b + half_arc,
                arc_segs,
            );
        } else {
            push_arc(&mut poly, cx0, cy0, fillet_r, th0 - half_arc, th0, arc_segs / 2);
        }
    }

    poly
}

/// Samples a horizontal stadium / capsule (`C^1` smooth) starting at `(0, -half_h)` (12 o'clock).
fn sample_pill(half_w: f32, half_h: f32) -> Vec<[f32; 2]> {
    let r = half_h.min(half_w);
    let flat = (half_w - r).max(0.0);
    let mut poly = Vec::with_capacity(640);

    push_line(&mut poly, [0.0, -r], [flat, -r], 64);
    push_arc(&mut poly, flat, 0.0, r, -FRAC_PI_2, FRAC_PI_2, 192);
    push_line(&mut poly, [flat, r], [-flat, r], 128);
    push_arc(&mut poly, -flat, 0.0, r, FRAC_PI_2, FRAC_PI_2 + PI, 192);
    push_line(&mut poly, [-flat, -r], [0.0, -r], 64);

    poly
}

/// Samples an Android 16 Arch (semicircular top dome + filleted base), starting at 12 o'clock.
fn sample_arch() -> Vec<[f32; 2]> {
    let w = 0.82_f32;
    let y_dome = -0.14_f32;
    let y_bot = 0.80_f32;
    let r_b = 0.24_f32;
    let mut poly = Vec::with_capacity(640);

    // Start at top center (0, y_dome - w) = 12 o'clock, sweep clockwise.
    push_arc(&mut poly, 0.0, y_dome, w, -FRAC_PI_2, 0.0, 128);
    push_line(&mut poly, [w, y_dome], [w, y_bot - r_b], 64);
    push_arc(&mut poly, w - r_b, y_bot - r_b, r_b, 0.0, FRAC_PI_2, 64);
    push_line(&mut poly, [w - r_b, y_bot], [-(w - r_b), y_bot], 96);
    push_arc(&mut poly, -(w - r_b), y_bot - r_b, r_b, FRAC_PI_2, PI, 64);
    push_line(&mut poly, [-w, y_bot - r_b], [-w, y_dome], 64);
    push_arc(&mut poly, 0.0, y_dome, w, PI, PI + FRAC_PI_2, 128);

    poly
}

/// Normalizes a dense closed clockwise loop to unit max radius and resamples into
/// exactly `SHAPE_POINTS` arc-length-uniform vertices preserving `raw[0]` (12 o'clock anchor).
fn resample_uniform(raw: &[[f32; 2]]) -> ShapePolygon {
    let n = raw.len();
    let mut cum = Vec::with_capacity(n + 1);
    cum.push(0.0_f32);
    let mut total = 0.0_f32;
    let mut max_r = 0.0_f32;
    for i in 0..n {
        let a = raw[i];
        let b = raw[(i + 1) % n];
        max_r = max_r.max(a[0].hypot(a[1]));
        total += (b[0] - a[0]).hypot(b[1] - a[1]);
        cum.push(total);
    }

    let mut points = [[0.0_f32; 2]; SHAPE_POINTS];
    let mut seg = 0usize;
    let mut sum_x = 0.0_f32;
    let mut sum_y = 0.0_f32;
    for (k, dst) in points.iter_mut().enumerate() {
        let target_s = (k as f32 / SHAPE_POINTS as f32) * total;
        while seg + 1 < n && cum[seg + 1] < target_s {
            seg += 1;
        }
        let s0 = cum[seg];
        let s1 = cum[seg + 1];
        let frac = if (s1 - s0) > 1e-7 {
            ((target_s - s0) / (s1 - s0)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let a = raw[seg];
        let b = raw[(seg + 1) % n];
        let px = a[0] + (b[0] - a[0]) * frac;
        let py = a[1] + (b[1] - a[1]) * frac;
        dst[0] = px;
        dst[1] = py;
        sum_x += px;
        sum_y += py;
    }

    // Center-lock centroid strictly at (0.0, 0.0) so rotation never wobbles, then normalize to unit radius.
    let cx = sum_x / SHAPE_POINTS as f32;
    let cy = sum_y / SHAPE_POINTS as f32;
    let mut centered_max_r = 0.0_f32;
    for p in &mut points {
        p[0] -= cx;
        p[1] -= cy;
        centered_max_r = centered_max_r.max(p[0].hypot(p[1]));
    }
    let inv_r = if centered_max_r > 1e-6 {
        1.0 / centered_max_r
    } else {
        1.0
    };
    for p in &mut points {
        p[0] *= inv_r;
        p[1] *= inv_r;
    }
    let _ = max_r;

    ShapePolygon { points }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::m3e::color::{DEFAULT_M3E_SEED, M3eColorScheme, M3eContrast, generate_palette};

    #[test]
    fn all_22_shapes_have_160_finite_points_unit_radius_cw_winding_and_top_phase() {
        assert_eq!(SHAPE_POINTS, 160);
        assert_eq!(M3eShapeKind::ALL.len(), 22);

        for &kind in M3eShapeKind::ALL {
            let poly = kind.polygon();
            assert_eq!(poly.points.len(), SHAPE_POINTS);

            for (idx, &[x, y]) in poly.points.iter().enumerate() {
                assert!(
                    x.is_finite() && y.is_finite(),
                    "{kind:?} point {idx} not finite: ({x}, {y})"
                );
                let r = x.hypot(y);
                assert!(
                    r <= 1.05,
                    "{kind:?} point {idx} radius {r} exceeded 1.05"
                );
            }

            let area = poly.signed_area();
            assert!(
                area > 0.5,
                "{kind:?} expected positive clockwise area, got {area}"
            );

            let [x0, y0] = poly.points[0];
            let start_angle = y0.atan2(x0);
            let phase_err = (start_angle + FRAC_PI_2).abs();
            assert!(
                phase_err < 0.02,
                "{kind:?} start point ({x0}, {y0}) angle {start_angle} drifted from -PI/2 by {phase_err}"
            );

            // Verify arc-length uniformity across the 160 segments.
            let mut min_seg = f32::INFINITY;
            let mut max_seg = 0.0_f32;
            for i in 0..SHAPE_POINTS {
                let a = poly.points[i];
                let b = poly.points[(i + 1) % SHAPE_POINTS];
                let d = (b[0] - a[0]).hypot(b[1] - a[1]);
                min_seg = min_seg.min(d);
                max_seg = max_seg.max(d);
            }
            assert!(
                max_seg / min_seg.max(1e-6) < 1.25,
                "{kind:?} non-uniform resampling: min={min_seg}, max={max_seg}"
            );
        }
    }

    #[test]
    fn shape_id_round_trips_and_falls_back_to_cookie9() {
        for &kind in M3eShapeKind::ALL {
            let id = kind.id();
            assert_eq!(M3eShapeKind::from_id(id), kind);
            assert_eq!(M3eShapeKind::from_id(&id.to_ascii_uppercase()), kind);
        }
        assert_eq!(M3eShapeKind::from_id("unknown_shape"), M3eShapeKind::Cookie9);
        assert_eq!(M3eShapeKind::from_id(""), M3eShapeKind::Cookie9);
        assert!(M3eShapeKind::ALBUM_PICKER_SHAPES.contains(&M3eShapeKind::Cookie9));
    }

    #[test]
    fn morph_shapes_endpoints_and_overshoot_are_exact_and_finite() {
        let a = M3eShapeKind::Cookie9.polygon();
        let b = M3eShapeKind::Clover4.polygon();

        assert_eq!(morph_shapes(a, b, 0.0), *a);
        assert_eq!(morph_shapes(a, b, 1.0), *b);

        for t in [-0.15_f32, 0.5, 1.09, 2.5, f32::NAN] {
            let m = morph_shapes(a, b, t);
            for &[x, y] in &m.points {
                assert!(x.is_finite() && y.is_finite(), "non-finite vertex at t={t}");
            }
            assert!(
                m.signed_area() > 0.2,
                "morphed shape inverted at t={t}: area={}",
                m.signed_area()
            );
        }
    }

    #[test]
    fn paint_morphed_artwork_and_static_blobs_emit_valid_meshes() {
        let ctx = egui::Context::default();
        let palette = generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let tex_id = TextureId::Managed(77);
        let rect = Rect::from_min_size(pos2(0.0, 0.0), Vec2::splat(200.0));

        let output = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                paint_morphed_artwork(
                    ui.painter(),
                    rect,
                    M3eShapeKind::Cookie9.polygon(),
                    Some(tex_id),
                    palette.surface_container_high,
                    Color32::WHITE,
                );
                paint_morphed_artwork(
                    ui.painter(),
                    rect,
                    M3eShapeKind::Arch.polygon(),
                    None,
                    palette.primary_container,
                    Color32::WHITE,
                );
                paint_static_organic_blobs(ui.painter(), rect, &palette);
            });
        });

        let mut textured_found = false;
        let mut mesh_count = 0usize;
        for clipped in &output.shapes {
            if let Shape::Mesh(mesh) = &clipped.shape {
                mesh_count += 1;
                assert_eq!(mesh.vertices.len(), 1 + 2 * SHAPE_POINTS);
                assert_eq!(mesh.indices.len(), 3 * SHAPE_POINTS * 3);
                for v in &mesh.vertices[1 + SHAPE_POINTS..] {
                    assert_eq!(v.color, Color32::TRANSPARENT);
                }
                if mesh.texture_id == tex_id {
                    textured_found = true;
                    for (i, v) in mesh.vertices.iter().enumerate() {
                        assert!((0.0..=1.0).contains(&v.uv.x));
                        assert!((0.0..=1.0).contains(&v.uv.y));
                        if i <= SHAPE_POINTS {
                            assert_eq!(v.color, Color32::WHITE);
                        }
                    }
                    for i in 0..SHAPE_POINTS {
                        let inner = mesh.vertices[1 + i];
                        let outer = mesh.vertices[1 + SHAPE_POINTS + i];
                        assert_eq!(outer.uv, inner.uv);
                        let offset = (outer.pos - inner.pos).length();
                        assert!(
                            (offset - FEATHER_PX).abs() < 1e-3,
                            "expected {FEATHER_PX}px outward feather at {i}, got {offset}"
                        );
                    }
                }
            }
        }
        assert!(textured_found, "expected UV-mapped textured album mesh");
        assert!(mesh_count >= 5, "expected textured + fallback + collage meshes, got {mesh_count}");
    }

    #[test]
    fn center_locked_rotation_has_zero_centroid_drift_across_all_angles_and_morphs() {
        let center = pos2(320.0, 240.0);
        let rect = Rect::from_center_size(center, Vec2::splat(280.0));
        let half_w = rect.width() * 0.5;
        let half_h = rect.height() * 0.5;

        let mut test_shapes = vec![M3eShapeKind::Circle, M3eShapeKind::Squircle];
        test_shapes.extend_from_slice(&PLAYING_DISC_MORPH_SHAPES);

        for idx in 0..test_shapes.len() {
            let a = test_shapes[idx].polygon();
            let b = test_shapes[(idx + 1) % test_shapes.len()].polygon();
            for &t in &[0.0_f32, 0.35, 0.72, 1.0] {
                let morphed = morph_shapes(a, b, t);
                let [lcx, lcy] = polygon_centroid(&morphed);
                assert!(
                    lcx.abs() < 1e-4 && lcy.abs() < 1e-4,
                    "morphed local centroid drifted: ({lcx}, {lcy})"
                );
                for deg in (0..360).step_by(15) {
                    let rotated = rotate_polygon(&morphed, (deg as f32).to_radians());
                    let mut wx = 0.0_f32;
                    let mut wy = 0.0_f32;
                    for &[px, py] in &rotated.points {
                        wx += center.x + px * half_w;
                        wy += center.y + py * half_h;
                    }
                    let inv = 1.0 / SHAPE_POINTS as f32;
                    let drift = pos2(wx * inv, wy * inv).distance(center);
                    assert!(
                        drift < 1e-3,
                        "center-locked rotation drifted by {drift} px at deg={deg}, t={t}"
                    );
                }
            }
        }
    }

    #[test]
    fn collage_backdrop_emits_finite_shapes_and_hover_tile_settles() {
        let ctx = egui::Context::default();
        let palette = generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let viewport = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 800.0));
        let out = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                paint_m3e_collage_backdrop(ui.painter(), viewport, &palette);
            });
        });

        let mut mesh_count = 0usize;
        let mut dash_lines = 0usize;
        for clipped in &out.shapes {
            match &clipped.shape {
                Shape::Mesh(m) => {
                    mesh_count += 1;
                    for v in &m.vertices {
                        assert!(v.pos.x.is_finite() && v.pos.y.is_finite());
                    }
                }
                Shape::Path(p) => {
                    dash_lines += 1;
                    for pt in &p.points {
                        assert!(pt.x.is_finite() && pt.y.is_finite());
                    }
                }
                _ => {}
            }
        }
        assert!(mesh_count >= 4, "expected >= 4 backdrop meshes, got {mesh_count}");
        assert!(dash_lines >= 2, "expected dashed stroke segments, got {dash_lines}");

        let mut tile = HoverMorphTileState::default();
        assert!(!tile.step(false, M3eMotionPreset::Expressive, 0.016));
        assert!((tile.hover_spring.value - 0.0).abs() < 1e-5);
        for _ in 0..90 {
            let _ = tile.step(true, M3eMotionPreset::Expressive, 0.016);
        }
        assert!(!tile.step(true, M3eMotionPreset::Expressive, 0.016));
        assert!((tile.hover_spring.value - 1.0).abs() < 1e-3);
        for _ in 0..90 {
            let _ = tile.step(false, M3eMotionPreset::Expressive, 0.016);
        }
        assert!(!tile.step(false, M3eMotionPreset::Expressive, 0.016));
        assert!(tile.hover_spring.value.abs() < 1e-3);
    }

    #[test]
    fn backdrop_composition_enforces_zero_overlap_and_exact_dashed_contours() {
        let viewports = [
            Rect::from_min_size(Pos2::ZERO, vec2(1024.0, 640.0)),
            Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 720.0)),
            Rect::from_min_size(Pos2::ZERO, vec2(1920.0, 1080.0)),
        ];

        for &vp in &viewports {
            for preset in M3eBackdropPreset::ALL {
                for seed in 0..10u64 {
                    let placed = generate_backdrop_composition(vp, preset, seed);
                    if preset == M3eBackdropPreset::Clean {
                        assert!(placed.is_empty(), "Clean preset must emit 0 shapes");
                        continue;
                    }
                    assert!(
                        !placed.is_empty(),
                        "Non-Clean preset {preset:?} seed={seed} must emit shapes"
                    );
                    for i in 0..placed.len() {
                        assert!(placed[i].radius.is_finite() && placed[i].radius > 0.0);
                        for j in (i + 1)..placed.len() {
                            let dist = placed[i].center.distance(placed[j].center);
                            let min_req =
                                placed[i].radius + placed[j].radius + BACKDROP_MIN_GAP_PX;
                            assert!(
                                dist >= min_req,
                                "Overlap in {preset:?} seed={seed} vp={:?}: shape {i} & {j} dist={dist:.2} < min_req={min_req:.2}",
                                vp.size()
                            );
                        }

                        let poly = rotate_polygon(
                            placed[i].kind.polygon(),
                            placed[i].rotation_rad,
                        );
                        for (mode, expected_scale) in [
                            (M3eBackdropDashMode::ExactContour, DASH_EXACT_CONTOUR_SCALE),
                            (M3eBackdropDashMode::OuterHalo, DASH_OUTER_HALO_SCALE),
                        ] {
                            let pts = dashed_contour_vertices(
                                placed[i].center,
                                placed[i].radius,
                                &poly,
                                mode,
                            );
                            for (k, pt) in pts.iter().enumerate() {
                                assert!(pt.x.is_finite() && pt.y.is_finite());
                                let expected = pos2(
                                    placed[i].center.x
                                        + poly.points[k][0] * placed[i].radius * expected_scale,
                                    placed[i].center.y
                                        + poly.points[k][1] * placed[i].radius * expected_scale,
                                );
                                assert!(
                                    pt.distance(expected) < 1e-3,
                                    "dashed contour vertex {k} drifted for {mode:?}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}
