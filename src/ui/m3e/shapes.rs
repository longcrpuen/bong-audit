//! Curated Android 16 Material 3 Expressive (M3E) 160-point resampled shape engine (Wave UI-1d).
//!
//! Every shape is precomputed once into a static 160-point unit polygon with:
//! - Zero sharp corners
//! - Consistent clockwise screen-space winding (`signed_area > 0`)
//! - Aligned 12 o'clock starting phase (`index 0` at `-PI / 2`)
//! - Uniform arc-length vertex spacing for twist-free morphing with zero per-frame allocations

use std::f32::consts::{FRAC_PI_2, PI, TAU};
use std::sync::OnceLock;

use bong::config::M3eMotionPreset;
use egui::epaint::{Vertex, WHITE_UV};
use egui::{Color32, Mesh, Painter, Pos2, Rect, Shape, Stroke, TextureId, Vec2, pos2, vec2};

use crate::ui::color::unorm_tint;
use crate::ui::m3e::color::M3ePalette;
use crate::ui::m3e::motion::{Spring1D, SpringSpec};

/// Fixed vertex count for every resampled M3E polygon.
pub const SHAPE_POINTS: usize = 160;

const DENSE_SAMPLES: usize = 1024;
const SHAPE_COUNT: usize = 16;
const FEATHER_PX: f32 = 1.25;

/// Curated set of 16 smooth Android 16 Material 3 Expressive shapes.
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
}

impl M3eShapeKind {
    /// All 16 supported M3E shapes in discriminant order.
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

/// Continuous morph cycle used by the Living Album Disc while playing.
pub const PLAYING_DISC_MORPH_SHAPES: [M3eShapeKind; 5] = [
    M3eShapeKind::Cookie9,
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

struct CollageBackdropShapes {
    pebble: ShapePolygon,
    peanut: ShapePolygon,
    sparkle: ShapePolygon,
}

fn collage_shapes() -> &'static CollageBackdropShapes {
    static CACHE: OnceLock<CollageBackdropShapes> = OnceLock::new();
    CACHE.get_or_init(|| CollageBackdropShapes {
        pebble: resample_uniform(&sample_polar(|phi| {
            0.86 + 0.11 * (3.0 * phi + 0.4).cos() + 0.05 * (2.0 * phi).sin()
        })),
        peanut: resample_uniform(&sample_polar(|phi| {
            0.78 + 0.18 * (2.0 * phi).cos() + 0.07 * (phi - 0.5).sin()
        })),
        sparkle: resample_uniform(&sample_polar(|phi| {
            0.58 + 0.38 * (4.0 * phi).cos() + 0.06 * (8.0 * phi).cos()
        })),
    })
}

/// Paints the playful, 100% static M3E Expressive Collage Backdrop:
/// solid `bg_base`, 3 large organic anchor masses (top-left pebble, top-right peanut lobe,
/// bottom-right dashed-outlined scalloped cookie-cloud), plus negative-space doodle accents.
///
/// Zero animation, zero timers, zero blur, strictly UNORM-safe.
pub fn paint_m3e_collage_backdrop(painter: &Painter, viewport_rect: Rect, palette: &M3ePalette) {
    if viewport_rect.width() <= 1.0 || viewport_rect.height() <= 1.0 {
        return;
    }
    let clipped = painter.with_clip_rect(viewport_rect);
    clipped.rect_filled(viewport_rect, egui::CornerRadius::ZERO, palette.bg_base);

    let w = viewport_rect.width();
    let h = viewport_rect.height();
    let min_dim = w.min(h);
    let extra = collage_shapes();

    // 1) Top-left luminous pastel organic pebble
    let pebble_poly = rotate_polygon(&extra.pebble, -0.32);
    let pebble_rect = Rect::from_center_size(
        pos2(viewport_rect.left() + w * 0.09, viewport_rect.top() + h * 0.16),
        vec2(min_dim * 0.72, min_dim * 0.58),
    );
    paint_morphed_artwork(
        &clipped,
        pebble_rect,
        &pebble_poly,
        None,
        unorm_tint(palette.bg_pastel, 0.88),
        Color32::WHITE,
    );

    // 2) Top-right saturated organic peanut / kidney lobe
    let peanut_poly = rotate_polygon(&extra.peanut, 0.58);
    let peanut_rect = Rect::from_center_size(
        pos2(viewport_rect.right() - w * 0.08, viewport_rect.top() + h * 0.18),
        vec2(min_dim * 0.68, min_dim * 0.56),
    );
    paint_morphed_artwork(
        &clipped,
        peanut_rect,
        &peanut_poly,
        None,
        unorm_tint(palette.bg_lobe, 0.90),
        Color32::WHITE,
    );

    // 3) Bottom-right giant wavy scalloped M3E cookie-cloud with crisp 8px dashed stroke
    let scallop_poly = rotate_polygon(M3eShapeKind::Cookie12.polygon(), 0.16);
    let scallop_rect = Rect::from_center_size(
        pos2(viewport_rect.right() - w * 0.08, viewport_rect.bottom() - h * 0.10),
        Vec2::splat(min_dim * 0.84),
    );
    paint_morphed_artwork(
        &clipped,
        scallop_rect,
        &scallop_poly,
        None,
        unorm_tint(palette.bg_scallop, 0.92),
        Color32::WHITE,
    );
    paint_dashed_polygon_stroke(
        &clipped,
        scallop_rect.shrink(6.0),
        &scallop_poly,
        8.0,
        8.0,
        Stroke::new(2.5_f32, unorm_tint(palette.bg_dash, 0.65)),
    );

    // 4) Negative-space playful M3E collage accents:
    // 4a. 4-petal Clover bottom-left
    let clover_poly = rotate_polygon(M3eShapeKind::Clover4.polygon(), -0.34);
    let clover_rect = Rect::from_center_size(
        pos2(viewport_rect.left() + w * 0.09, viewport_rect.bottom() - h * 0.14),
        Vec2::splat(min_dim * 0.34),
    );
    paint_morphed_artwork(
        &clipped,
        clover_rect,
        &clover_poly,
        None,
        unorm_tint(palette.bg_lobe, 0.72),
        Color32::WHITE,
    );

    // 4b. 4-point Sparkle Star upper-center + smaller accent sparkle near right scallop
    let sparkle_big = rotate_polygon(&extra.sparkle, 0.08);
    paint_morphed_artwork(
        &clipped,
        Rect::from_center_size(
            pos2(viewport_rect.left() + w * 0.44, viewport_rect.top() + h * 0.15),
            Vec2::splat((min_dim * 0.075).clamp(28.0, 56.0)),
        ),
        &sparkle_big,
        None,
        unorm_tint(palette.bg_doodle_2, 0.85),
        Color32::WHITE,
    );
    paint_morphed_artwork(
        &clipped,
        Rect::from_center_size(
            pos2(viewport_rect.right() - w * 0.25, viewport_rect.bottom() - h * 0.36),
            Vec2::splat((min_dim * 0.048).clamp(18.0, 38.0)),
        ),
        &extra.sparkle,
        None,
        unorm_tint(palette.bg_pastel, 0.82),
        Color32::WHITE,
    );

    // 4c. Tilted Pill Capsule mid-left (-28 deg)
    let pill_poly = rotate_polygon(M3eShapeKind::Pill.polygon(), (-28.0_f32).to_radians());
    paint_morphed_artwork(
        &clipped,
        Rect::from_center_size(
            pos2(viewport_rect.left() + w * 0.055, viewport_rect.top() + h * 0.49),
            Vec2::splat((min_dim * 0.14).clamp(48.0, 108.0)),
        ),
        &pill_poly,
        None,
        unorm_tint(palette.bg_doodle, 0.65),
        Color32::WHITE,
    );

    // 4d. Dashed-outlined rotated Squircle/Diamond mid-top (+22 deg)
    let squircle_poly = rotate_polygon(M3eShapeKind::Squircle.polygon(), 22.0_f32.to_radians());
    let squircle_rect = Rect::from_center_size(
        pos2(viewport_rect.left() + w * 0.63, viewport_rect.top() + h * 0.13),
        Vec2::splat((min_dim * 0.095).clamp(38.0, 74.0)),
    );
    paint_dashed_polygon_stroke(
        &clipped,
        squircle_rect,
        &squircle_poly,
        6.0,
        6.0,
        Stroke::new(2.0_f32, unorm_tint(palette.bg_dash, 0.72)),
    );

    // 4e. Mini 6-petal SoftBurst / Flower bottom-center
    let mini_burst = rotate_polygon(M3eShapeKind::Flower.polygon(), 0.25);
    paint_morphed_artwork(
        &clipped,
        Rect::from_center_size(
            pos2(viewport_rect.left() + w * 0.48, viewport_rect.bottom() - h * 0.09),
            Vec2::splat((min_dim * 0.11).clamp(40.0, 84.0)),
        ),
        &mini_burst,
        None,
        unorm_tint(palette.bg_pastel, 0.70),
        Color32::WHITE,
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
    }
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
    fn all_16_shapes_have_160_finite_points_unit_radius_cw_winding_and_top_phase() {
        assert_eq!(SHAPE_POINTS, 160);
        assert_eq!(M3eShapeKind::ALL.len(), 16);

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
        assert!(mesh_count >= 7, "expected >= 7 collage meshes, got {mesh_count}");
        assert!(dash_lines >= 4, "expected dashed stroke segments, got {dash_lines}");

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
}
