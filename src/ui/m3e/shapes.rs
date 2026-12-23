//! Curated Android 16 Material 3 Expressive (M3E) 160-point resampled shape engine (Wave UI-1d..2c).
//!
//! Every shape is precomputed once into a static 160-point unit polygon with:
//! - Zero sharp corners
//! - Consistent clockwise screen-space winding (`signed_area > 0`)
//! - Aligned 12 o'clock starting phase (`index 0` at `-PI / 2`)
//! - Uniform arc-length vertex spacing for twist-free morphing with zero per-frame allocations

use std::cell::RefCell;
use std::collections::HashMap;
use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI, TAU};
use std::sync::OnceLock;
#[cfg(test)]
use std::sync::atomic::{AtomicUsize, Ordering};

use bong::config::{M3eBackdropDashMode, M3eBackdropPreset, M3eMotionPreset};
use egui::epaint::{Vertex, WHITE_UV};
use egui::{Color32, CornerRadius, Mesh, Painter, Pos2, Rect, Shape, Stroke, TextureId, Vec2, pos2, vec2};

use crate::ui::color::unorm_tint;
use crate::ui::m3e::color::M3ePalette;
use crate::ui::m3e::motion::{LOADING_MORPH, Spring1D, SpringSpec, eval_cubic_bezier};

/// Fixed vertex count for every resampled M3E polygon (`>= 160` for smooth large morph discs).
pub const SHAPE_POINTS: usize = 160;
pub const BACKDROP_MIN_GAP_PX: f32 = 28.0;
pub const DASH_OUTER_HALO_SCALE: f32 = 1.075;
pub const DASH_EXACT_CONTOUR_SCALE: f32 = 1.0;
pub const EXPRESSIVE_PLAYBAR_CREST_H: f32 = 12.0;

#[cfg(test)]
static EAR_CLIP_CALL_COUNT: AtomicUsize = AtomicUsize::new(0);

#[cfg(test)]
pub(crate) fn ear_clip_call_count() -> usize {
    EAR_CLIP_CALL_COUNT.load(Ordering::Relaxed)
}

#[cfg(test)]
pub(crate) fn reset_ear_clip_call_count() {
    EAR_CLIP_CALL_COUNT.store(0, Ordering::Relaxed);
}

const DENSE_SAMPLES: usize = 2048;
const SHAPE_COUNT: usize = 37;
const FEATHER_PX: f32 = 1.25;

/// Corner rounding parameters for `RoundedPolygon` (Material 3 / AndroidX `graphics-shapes`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CornerRounding {
    pub radius: f32,
    pub smoothing: f32,
}

impl CornerRounding {
    pub const UNROUNDED: Self = Self {
        radius: 0.0,
        smoothing: 0.0,
    };

    #[inline]
    pub const fn new(radius: f32, smoothing: f32) -> Self {
        Self { radius, smoothing }
    }
}

/// 2D cubic Bézier curve segment (`p0` -> `p3` with control handles `p1`, `p2`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CubicBezier {
    pub p0: [f32; 2],
    pub p1: [f32; 2],
    pub p2: [f32; 2],
    pub p3: [f32; 2],
}

impl CubicBezier {
    #[inline]
    pub fn line(p0: [f32; 2], p1: [f32; 2]) -> Self {
        Self {
            p0,
            p1: [p0[0] + (p1[0] - p0[0]) / 3.0, p0[1] + (p1[1] - p0[1]) / 3.0],
            p2: [p0[0] + (p1[0] - p0[0]) * (2.0 / 3.0), p0[1] + (p1[1] - p0[1]) * (2.0 / 3.0)],
            p3: p1,
        }
    }

    /// Evaluates the cubic Bézier curve at parameter `t` in `0.0..=1.0`.
    #[inline]
    pub fn eval(&self, t: f32) -> [f32; 2] {
        let u = 1.0 - t;
        let u2 = u * u;
        let t2 = t * t;
        let b0 = u2 * u;
        let b1 = 3.0 * u2 * t;
        let b2 = 3.0 * u * t2;
        let b3 = t2 * t;
        [
            b0 * self.p0[0] + b1 * self.p1[0] + b2 * self.p2[0] + b3 * self.p3[0],
            b0 * self.p0[1] + b1 * self.p1[1] + b2 * self.p2[1] + b3 * self.p3[1],
        ]
    }
}

/// Smooth closed polygon defined by vertices and per-corner circular-arc + flank rounding.
#[derive(Debug, Clone, PartialEq)]
pub struct RoundedPolygon {
    pub vertices: Vec<[f32; 2]>,
    pub rounding: Vec<CornerRounding>,
}

impl RoundedPolygon {
    /// Builds a `RoundedPolygon` from ordered vertices and per-vertex `CornerRounding` entries.
    pub fn from_vertices(vertices: &[[f32; 2]], rounding: &[CornerRounding]) -> Self {
        let mut r = Vec::with_capacity(vertices.len());
        for i in 0..vertices.len() {
            r.push(rounding.get(i).copied().unwrap_or(CornerRounding::UNROUNDED));
        }
        Self {
            vertices: vertices.to_vec(),
            rounding: r,
        }
    }

    /// Builds a regular `num_vertices`-gon centered at `(0, 0)` starting at `start_angle`.
    pub fn regular(
        num_vertices: usize,
        radius: f32,
        rounding: CornerRounding,
        start_angle: f32,
    ) -> Self {
        let n = num_vertices.max(3);
        let step = TAU / n as f32;
        let mut vertices = Vec::with_capacity(n);
        for k in 0..n {
            let a = start_angle + k as f32 * step;
            vertices.push([radius * a.cos(), radius * a.sin()]);
        }
        Self::from_vertices(&vertices, &vec![rounding; n])
    }

    /// Builds a symmetric star polygon with `num_vertices` outer tips starting at 12 o'clock (`-PI/2`).
    pub fn star(
        num_vertices: usize,
        outer_r: f32,
        inner_r: f32,
        outer_rounding: CornerRounding,
        inner_rounding: CornerRounding,
    ) -> Self {
        let n = num_vertices.max(3);
        let step = TAU / n as f32;
        let mut vertices = Vec::with_capacity(n * 2);
        let mut rounding = Vec::with_capacity(n * 2);
        for k in 0..n {
            let a_out = -FRAC_PI_2 + k as f32 * step;
            vertices.push([outer_r * a_out.cos(), outer_r * a_out.sin()]);
            rounding.push(outer_rounding);

            let a_in = -FRAC_PI_2 + (k as f32 + 0.5) * step;
            vertices.push([inner_r * a_in.cos(), inner_r * a_in.sin()]);
            rounding.push(inner_rounding);
        }
        Self { vertices, rounding }
    }

    /// Converts the polygon into a closed, `C^0`-continuous sequence of circular-arc and flank `CubicBezier`s.
    pub fn to_cubics(&self) -> Vec<CubicBezier> {
        let n = self.vertices.len();
        if n < 3 {
            return Vec::new();
        }

        let sub = |a: [f32; 2], b: [f32; 2]| [a[0] - b[0], a[1] - b[1]];
        let add = |a: [f32; 2], b: [f32; 2]| [a[0] + b[0], a[1] + b[1]];
        let mul = |a: [f32; 2], s: f32| [a[0] * s, a[1] * s];
        let lerp = |a: [f32; 2], b: [f32; 2], t: f32| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
        let norm = |v: [f32; 2]| -> ([f32; 2], f32) {
            let l = v[0].hypot(v[1]);
            if l > 1e-6 { ([v[0] / l, v[1] / l], l) } else { ([0.0, 0.0], 0.0) }
        };

        let mut d1 = vec![[0.0_f32; 2]; n];
        let mut d2 = vec![[0.0_f32; 2]; n];
        let mut edge_len = vec![0.0_f32; n];
        let mut alpha = vec![0.0_f32; n];
        let mut req_cut = vec![0.0_f32; n];

        for i in 0..n {
            let p = self.vertices[i];
            let p_prev = self.vertices[(i + n - 1) % n];
            let p_next = self.vertices[(i + 1) % n];
            let (u1, _) = norm(sub(p_prev, p));
            let (u2, l2) = norm(sub(p_next, p));
            d1[i] = u1;
            d2[i] = u2;
            edge_len[i] = l2;

            let dot = (u1[0] * u2[0] + u1[1] * u2[1]).clamp(-0.9999, 0.9999);
            let half_a = dot.acos() * 0.5;
            alpha[i] = half_a;

            let round = self.rounding.get(i).copied().unwrap_or(CornerRounding::UNROUNDED);
            let r = round.radius.max(0.0);
            let s = round.smoothing.clamp(0.0, 1.0);
            if r > 1e-5 && half_a.sin() > 1e-4 && half_a.cos() > 1e-4 {
                req_cut[i] = (r / half_a.tan()) * (1.0 + s);
            }
        }

        // Clamp corner cuts per edge so adjacent corners never overlap.
        let mut allowed_cut = req_cut.clone();
        for e in 0..n {
            let j = (e + 1) % n;
            let sum = req_cut[e] + req_cut[j];
            let budget = edge_len[e] * 0.999;
            if sum > budget && sum > 1e-6 {
                let scale = budget / sum;
                allowed_cut[e] = allowed_cut[e].min(req_cut[e] * scale);
                allowed_cut[j] = allowed_cut[j].min(req_cut[j] * scale);
            }
        }

        let mut corner_start = vec![[0.0_f32; 2]; n];
        let mut corner_end = vec![[0.0_f32; 2]; n];
        let mut corner_cubics: Vec<Vec<CubicBezier>> = vec![Vec::new(); n];

        for i in 0..n {
            let p = self.vertices[i];
            let cut_total = allowed_cut[i];
            if cut_total <= 1e-5 {
                corner_start[i] = p;
                corner_end[i] = p;
                continue;
            }
            let s = self
                .rounding
                .get(i)
                .copied()
                .unwrap_or(CornerRounding::UNROUNDED)
                .smoothing
                .clamp(0.0, 1.0);
            let start_pt = add(p, mul(d1[i], cut_total));
            let end_pt = add(p, mul(d2[i], cut_total));
            corner_start[i] = start_pt;
            corner_end[i] = end_pt;

            let cut_round = cut_total / (1.0 + s);
            let a = alpha[i];
            let radius_eff = cut_round * a.tan();
            let t1 = add(p, mul(d1[i], cut_round));
            let t2 = add(p, mul(d2[i], cut_round));
            let (bisector, b_len) = norm(add(d1[i], d2[i]));
            if b_len <= 1e-5 || radius_eff <= 1e-5 {
                corner_cubics[i].push(CubicBezier::line(start_pt, end_pt));
                continue;
            }
            let center = add(p, mul(bisector, radius_eff / a.sin()));
            let u1 = sub(t1, center);
            let u2 = sub(t2, center);
            let cross = u1[0] * u2[1] - u1[1] * u2[0];
            let dot_u = u1[0] * u2[0] + u1[1] * u2[1];
            let signed_theta = cross.atan2(dot_u);
            if signed_theta.abs() <= 1e-5 {
                corner_cubics[i].push(CubicBezier::line(start_pt, end_pt));
                continue;
            }

            if s <= 1e-4 {
                let kappa = (4.0 / 3.0) * (signed_theta.abs() * 0.25).tan();
                let handle = radius_eff * kappa;
                corner_cubics[i].push(CubicBezier {
                    p0: t1,
                    p1: sub(t1, mul(d1[i], handle)),
                    p2: sub(t2, mul(d2[i], handle)),
                    p3: t2,
                });
            } else {
                let sign = signed_theta.signum();
                let delta = signed_theta * (s * 0.25);
                let rot_vec = |v: [f32; 2], ang: f32| {
                    let (sa, ca) = ang.sin_cos();
                    [v[0] * ca - v[1] * sa, v[0] * sa + v[1] * ca]
                };
                let a1 = add(center, rot_vec(u1, delta));
                let a2 = add(center, rot_vec(u2, -delta));
                let r1 = mul(sub(a1, center), 1.0 / radius_eff);
                let r2 = mul(sub(a2, center), 1.0 / radius_eff);
                let tan_a1 = [-r1[1] * sign, r1[0] * sign];
                let tan_a2 = [-r2[1] * sign, r2[0] * sign];

                let intersect_lines = |p_a: [f32; 2], dir_a: [f32; 2], p_b: [f32; 2], dir_b: [f32; 2]| {
                    let det = dir_a[0] * dir_b[1] - dir_a[1] * dir_b[0];
                    if det.abs() <= 1e-6 {
                        lerp(p_a, p_b, 0.5)
                    } else {
                        let dp = sub(p_b, p_a);
                        let t = (dp[0] * dir_b[1] - dp[1] * dir_b[0]) / det;
                        add(p_a, mul(dir_a, t))
                    }
                };

                let q1 = intersect_lines(start_pt, mul(d1[i], -1.0), a1, mul(tan_a1, -1.0));
                corner_cubics[i].push(CubicBezier {
                    p0: start_pt,
                    p1: lerp(start_pt, q1, 0.60),
                    p2: lerp(a1, q1, 0.60),
                    p3: a1,
                });

                let theta_arc = signed_theta - 2.0 * delta;
                let kappa_arc = (4.0 / 3.0) * (theta_arc.abs() * 0.25).tan();
                let handle_arc = radius_eff * kappa_arc;
                corner_cubics[i].push(CubicBezier {
                    p0: a1,
                    p1: add(a1, mul(tan_a1, handle_arc)),
                    p2: sub(a2, mul(tan_a2, handle_arc)),
                    p3: a2,
                });

                let q2 = intersect_lines(a2, tan_a2, end_pt, mul(d2[i], -1.0));
                corner_cubics[i].push(CubicBezier {
                    p0: a2,
                    p1: lerp(a2, q2, 0.60),
                    p2: lerp(end_pt, q2, 0.60),
                    p3: end_pt,
                });
            }
        }

        let mut out = Vec::with_capacity(n * 4);
        for i in 0..n {
            out.extend_from_slice(&corner_cubics[i]);
            let next_start = corner_start[(i + 1) % n];
            let curr_end = corner_end[i];
            if (next_start[0] - curr_end[0]).hypot(next_start[1] - curr_end[1]) > 1e-5 {
                out.push(CubicBezier::line(curr_end, next_start));
            }
        }

        // Enforce exact C^0 closure between consecutive cubics.
        let count = out.len();
        if count > 1 {
            for i in 0..count {
                let next_p0 = out[(i + 1) % count].p0;
                if (out[i].p3[0] - next_p0[0]).hypot(out[i].p3[1] - next_p0[1]) <= 1e-4 {
                    out[i].p3 = next_p0;
                }
            }
        }
        out
    }

    /// Samples each cubic Bézier segment uniformly in parameter `t` and aligns vertex 0 to 12 o'clock.
    pub fn sample_dense(&self, samples_per_cubic: usize) -> Vec<[f32; 2]> {
        let cubics = self.to_cubics();
        if cubics.is_empty() {
            return Vec::new();
        }
        let steps = samples_per_cubic.max(4);
        let mut pts = Vec::with_capacity(cubics.len() * steps);
        for c in &cubics {
            for k in 0..steps {
                pts.push(c.eval(k as f32 / steps as f32));
            }
        }
        reindex_to_top(&mut pts);
        pts
    }
}

/// Ensures clockwise screen-space winding and aligns `pts[0]` onto the 12 o'clock `-Y` axis.
fn reindex_to_top(pts: &mut Vec<[f32; 2]>) {
    let n = pts.len();
    if n < 3 {
        return;
    }
    let mut area = 0.0_f32;
    for i in 0..n {
        let [x0, y0] = pts[i];
        let [x1, y1] = pts[(i + 1) % n];
        area += x0 * y1 - x1 * y0;
    }
    if area < 0.0 {
        pts.reverse();
    }

    let mut best_crossing: Option<(usize, f32, f32)> = None;
    for i in 0..n {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        if (a[0] <= 0.0 && b[0] >= 0.0) || (a[0] >= 0.0 && b[0] <= 0.0) {
            let dx = b[0] - a[0];
            let t = if dx.abs() > 1e-6 {
                (-a[0] / dx).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let y_cross = a[1] + (b[1] - a[1]) * t;
            if y_cross < 0.0 {
                let replace = match best_crossing {
                    None => true,
                    Some((_, _, best_y)) => y_cross < best_y,
                };
                if replace {
                    best_crossing = Some((i, t, y_cross));
                }
            }
        }
    }

    if let Some((i, t, y_cross)) = best_crossing {
        if t <= 1e-4 {
            pts.rotate_left(i);
            pts[0][0] = 0.0;
        } else if t >= 1.0 - 1e-4 {
            pts.rotate_left((i + 1) % n);
            pts[0][0] = 0.0;
        } else {
            pts.rotate_left((i + 1) % n);
            pts.insert(0, [0.0, y_cross]);
        }
    }
}

/// Complete set of 35 official Android 16 Material 3 Expressive `MaterialShapes`
/// plus legacy `Squircle` and `Hexagon` (`37` shapes total).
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
    Square = 22,
    Fan = 23,
    Arrow = 24,
    SemiCircle = 25,
    Triangle = 26,
    Cookie6Sided = 27,
    Ghostish = 28,
    Burst = 29,
    Boom = 30,
    SoftBoom = 31,
    PuffyDiamond = 32,
    PixelCircle = 33,
    PixelTriangle = 34,
    Bun = 35,
    Heart = 36,
}

impl M3eShapeKind {
    /// All 37 supported M3E shapes in discriminant order.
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
        Self::Square,
        Self::Fan,
        Self::Arrow,
        Self::SemiCircle,
        Self::Triangle,
        Self::Cookie6Sided,
        Self::Ghostish,
        Self::Burst,
        Self::Boom,
        Self::SoftBoom,
        Self::PuffyDiamond,
        Self::PixelCircle,
        Self::PixelTriangle,
        Self::Bun,
        Self::Heart,
    ];

    /// Curated album art shape subset shown in Settings.
    pub const ALBUM_PICKER_SHAPES: &'static [Self] = &[
        Self::Cookie9,
        Self::Circle,
        Self::Squircle,
        Self::Clover4,
        Self::Cookie6Sided,
        Self::Cookie7,
        Self::SoftBurst,
        Self::Flower,
        Self::Arch,
        Self::SoftBoom,
        Self::PuffyDiamond,
        Self::Heart,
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
            Self::Square => "SQUARE",
            Self::Fan => "FAN",
            Self::Arrow => "ARROW",
            Self::SemiCircle => "SEMI CIRCLE",
            Self::Triangle => "TRIANGLE",
            Self::Cookie6Sided => "COOKIE 6",
            Self::Ghostish => "GHOSTISH",
            Self::Burst => "BURST",
            Self::Boom => "BOOM",
            Self::SoftBoom => "SOFT BOOM",
            Self::PuffyDiamond => "PUFFY DIAMOND",
            Self::PixelCircle => "PIXEL CIRCLE",
            Self::PixelTriangle => "PIXEL TRIANGLE",
            Self::Bun => "BUN",
            Self::Heart => "HEART",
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
            Self::Square => "square",
            Self::Fan => "fan",
            Self::Arrow => "arrow",
            Self::SemiCircle => "semi_circle",
            Self::Triangle => "triangle",
            Self::Cookie6Sided => "cookie_6_sided",
            Self::Ghostish => "ghostish",
            Self::Burst => "burst",
            Self::Boom => "boom",
            Self::SoftBoom => "soft_boom",
            Self::PuffyDiamond => "puffy_diamond",
            Self::PixelCircle => "pixel_circle",
            Self::PixelTriangle => "pixel_triangle",
            Self::Bun => "bun",
            Self::Heart => "heart",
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
            "square" => Self::Square,
            "fan" => Self::Fan,
            "arrow" => Self::Arrow,
            "semi_circle" => Self::SemiCircle,
            "triangle" => Self::Triangle,
            "cookie_6_sided" => Self::Cookie6Sided,
            "ghostish" => Self::Ghostish,
            "burst" => Self::Burst,
            "boom" => Self::Boom,
            "soft_boom" => Self::SoftBoom,
            "puffy_diamond" => Self::PuffyDiamond,
            "pixel_circle" => Self::PixelCircle,
            "pixel_triangle" => Self::PixelTriangle,
            "bun" => Self::Bun,
            "heart" => Self::Heart,
            _ => Self::Cookie9,
        }
    }

    /// Returns the precomputed, arc-length-uniform 160-point unit polygon for this shape.
    #[inline]
    pub fn polygon(self) -> &'static ShapePolygon {
        &cached_polygons()[self as usize]
    }

    /// Returns the statically cached ear-clipped triangle index buffer for this shape.
    #[inline]
    pub fn triangles(self) -> &'static [[u32; 3]] {
        &cached_shape_triangles()[self as usize]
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

    /// Returns `true` iff `(0.0, 0.0)` has strict clockwise radial visibility to every edge,
    /// enabling an `O(n)` center-fan triangulation fast path without ear-clipping.
    pub fn is_origin_star_shaped(&self) -> bool {
        for i in 0..SHAPE_POINTS {
            let [x0, y0] = self.points[i];
            let [x1, y1] = self.points[(i + 1) % SHAPE_POINTS];
            if x0 * y1 - y0 * x1 <= 1e-4 {
                return false;
            }
        }
        true
    }
}

/// Finds the cyclic vertex index shift on `to` (preserving clockwise winding) that minimizes
/// summed squared vertex distance to `from`, eliminating twisting/pinching across lobe counts.
fn best_cyclic_shift(from: &ShapePolygon, to: &ShapePolygon) -> usize {
    let mut best_shift = 0usize;
    let mut best_err = f32::INFINITY;
    for shift in 0..SHAPE_POINTS {
        let mut err = 0.0_f32;
        // Sample every 4th vertex (40 evenly spaced anchors) for fast, exact alignment.
        for k in (0..SHAPE_POINTS).step_by(4) {
            let [ax, ay] = from.points[k];
            let [bx, by] = to.points[(k + shift) % SHAPE_POINTS];
            let dx = bx - ax;
            let dy = by - ay;
            err += dx * dx + dy * dy;
            if err >= best_err {
                break;
            }
        }
        if err < best_err {
            best_err = err;
            best_shift = shift;
        }
    }
    best_shift
}

/// Returns a cyclically shifted copy of `to` whose phase is aligned to `from`.
pub fn phase_align_polygon(from: &ShapePolygon, to: &ShapePolygon) -> ShapePolygon {
    let shift = best_cyclic_shift(from, to);
    if shift == 0 {
        return *to;
    }
    let mut points = [[0.0_f32; 2]; SHAPE_POINTS];
    for (i, dst) in points.iter_mut().enumerate() {
        *dst = to.points[(i + shift) % SHAPE_POINTS];
    }
    ShapePolygon { points }
}

/// Smoothly morphs between two 160-point polygons with cyclic phase alignment and zero heap allocations.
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

    let shift = best_cyclic_shift(a, b);
    let mut points = [[0.0_f32; 2]; SHAPE_POINTS];
    for (i, dst) in points.iter_mut().enumerate() {
        let [ax, ay] = a.points[i];
        let [bx, by] = b.points[(i + shift) % SHAPE_POINTS];
        dst[0] = ax + (bx - ax) * t;
        dst[1] = ay + (by - ay) * t;
    }
    ShapePolygon { points }
}

/// Curated plump, radially balanced M3E morph cycle for Hero & Focus discs while playing.
pub const PLAYING_DISC_MORPH_SHAPES: [M3eShapeKind; 12] = [
    M3eShapeKind::Cookie9,
    M3eShapeKind::SoftBurst,
    M3eShapeKind::Cookie6Sided,
    M3eShapeKind::Clover8,
    M3eShapeKind::Flower,
    M3eShapeKind::Cookie12,
    M3eShapeKind::Sunny,
    M3eShapeKind::Cookie7,
    M3eShapeKind::Clover4,
    M3eShapeKind::Cookie4,
    M3eShapeKind::Pentagon,
    M3eShapeKind::PuffyDiamond,
];

/// Shared M3E 3-Layer Anticipation-Then-Morph controller for Hero & Focus Album Discs:
/// - Layer 1: Smooth continuous base rotation (`0.22 rad/s` while playing)
/// - Layer 2: Stepped `+90°` acceleration-then-deceleration burst (`eval_cubic_bezier(0.24, 0.0, 0.68, 0.91)`)
///   firing ~0.21s BEFORE the shape vertices start morphing (Anticipation-Then-Morph)
/// - Layer 3: `SpringSpec::LOADING_MORPH` (`200 / 0.60`) phase-aligned morph triggered at peak angular velocity
///
/// Separates calm continuous playing (`moving == false` for 30 FPS cadence) from active
/// windup/burst/morph/hover (`moving == true` for smooth 60fps+), and freezes to 0.0% idle on pause.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExpressiveDiscMotion {
    pub morph_spring: Spring1D,
    pub hover_spring: Spring1D,
    pub from_poly: ShapePolygon,
    pub to_poly: ShapePolygon,
    pub target_kind: Option<M3eShapeKind>,
    pub pending_target_kind: Option<M3eShapeKind>,
    pub last_track_id: Option<u64>,
    pub cycle_index: usize,
    pub base_rotation_rad: f32,
    pub burst_base_rad: f32,
    pub burst_progress: f32,
    pub burst_active: bool,
    pub windup_active: bool,
    pub morph_cycle_secs: f32,
}

impl Default for ExpressiveDiscMotion {
    fn default() -> Self {
        let squircle = *M3eShapeKind::Squircle.polygon();
        Self {
            morph_spring: Spring1D::new(1.0, LOADING_MORPH),
            hover_spring: Spring1D::new(0.0, SpringSpec::new(800.0, 1.0)),
            from_poly: squircle,
            to_poly: squircle,
            target_kind: None,
            pending_target_kind: None,
            last_track_id: None,
            cycle_index: 0,
            base_rotation_rad: 0.0,
            burst_base_rad: 0.0,
            burst_progress: 0.0,
            burst_active: false,
            windup_active: false,
            morph_cycle_secs: 0.0,
        }
    }
}

impl ExpressiveDiscMotion {
    const BASE_ROT_RAD_PER_SEC: f32 = 0.22;
    const MORPH_BEAT_PERIOD_SECS: f32 = 7.0;
    const BURST_DURATION_SECS: f32 = 0.60;
    /// Peak-velocity morph trigger (~0.21s into the 0.60s +90° rotational wind-up).
    const MORPH_FIRE_PROGRESS: f32 = 0.35;

    #[inline]
    pub fn total_rotation_rad(&self) -> f32 {
        let burst_offset = if self.burst_active {
            eval_cubic_bezier(0.24, 0.0, 0.68, 0.91, self.burst_progress) * FRAC_PI_2
        } else {
            0.0
        };
        (self.base_rotation_rad + self.burst_base_rad + burst_offset).rem_euclid(TAU)
    }

    fn trigger_step_burst(&mut self) {
        if self.burst_active {
            let cur = eval_cubic_bezier(0.24, 0.0, 0.68, 0.91, self.burst_progress) * FRAC_PI_2;
            self.burst_base_rad = (self.burst_base_rad + cur).rem_euclid(TAU);
        }
        self.burst_progress = 0.0;
        self.burst_active = true;
    }

    fn begin_phase_aligned_morph(&mut self, next_kind: M3eShapeKind, spec: SpringSpec) {
        let current = morph_shapes(&self.from_poly, &self.to_poly, self.morph_spring.value);
        self.from_poly = current;
        self.to_poly = phase_align_polygon(&current, next_kind.polygon());
        self.morph_spring.value = 0.0;
        self.morph_spring.velocity = 0.0;
        self.morph_spring.set_spec(spec);
        self.morph_spring.set_target(1.0);
        self.target_kind = Some(next_kind);
    }

    pub fn step(
        &mut self,
        is_playing: bool,
        track_id: Option<u64>,
        hovered: bool,
        motion: M3eMotionPreset,
        dt_secs: f32,
    ) -> (ShapePolygon, M3eShapeKind, bool) {
        let clamped_dt = if dt_secs.is_finite() {
            dt_secs.clamp(0.0, 0.05)
        } else {
            0.0
        };
        let track_changed = self.target_kind.is_some()
            && track_id.is_some()
            && self.last_track_id.is_some()
            && self.last_track_id != track_id;

        if self.target_kind.is_none() {
            let initial_kind = if is_playing {
                PLAYING_DISC_MORPH_SHAPES[self.cycle_index % PLAYING_DISC_MORPH_SHAPES.len()]
            } else {
                M3eShapeKind::Squircle
            };
            let poly = *initial_kind.polygon();
            self.from_poly = poly;
            self.to_poly = poly;
            self.morph_spring
                .set_spec(if is_playing { LOADING_MORPH } else { SpringSpec::from_preset(motion) });
            self.morph_spring.snap(1.0);
            self.target_kind = Some(initial_kind);
            self.pending_target_kind = None;
            self.windup_active = false;
            self.last_track_id = track_id;
        } else if is_playing {
            self.base_rotation_rad =
                (self.base_rotation_rad + clamped_dt * Self::BASE_ROT_RAD_PER_SEC).rem_euclid(TAU);

            let mut start_windup_to: Option<M3eShapeKind> = None;
            if track_changed || self.last_track_id != track_id {
                if track_changed {
                    self.cycle_index = (self.cycle_index + 1) % PLAYING_DISC_MORPH_SHAPES.len();
                    self.morph_cycle_secs = 0.0;
                }
                let next_kind =
                    PLAYING_DISC_MORPH_SHAPES[self.cycle_index % PLAYING_DISC_MORPH_SHAPES.len()];
                if self.target_kind != Some(next_kind) {
                    start_windup_to = Some(next_kind);
                }
            } else {
                self.morph_cycle_secs += clamped_dt;
                if self.morph_cycle_secs >= Self::MORPH_BEAT_PERIOD_SECS {
                    self.morph_cycle_secs -= Self::MORPH_BEAT_PERIOD_SECS;
                    self.cycle_index = (self.cycle_index + 1) % PLAYING_DISC_MORPH_SHAPES.len();
                    start_windup_to = Some(
                        PLAYING_DISC_MORPH_SHAPES
                            [self.cycle_index % PLAYING_DISC_MORPH_SHAPES.len()],
                    );
                } else if self.target_kind == Some(M3eShapeKind::Squircle)
                    && self.pending_target_kind.is_none()
                {
                    start_windup_to = Some(
                        PLAYING_DISC_MORPH_SHAPES
                            [self.cycle_index % PLAYING_DISC_MORPH_SHAPES.len()],
                    );
                }
            }
            self.last_track_id = track_id;

            // Phase 1 — Anticipation Wind-Up: accelerate rotation first BEFORE morphing vertices.
            if let Some(next_kind) = start_windup_to {
                self.trigger_step_burst();
                self.pending_target_kind = Some(next_kind);
                self.windup_active = true;
            }

            if self.burst_active {
                self.burst_progress =
                    (self.burst_progress + clamped_dt / Self::BURST_DURATION_SECS).min(1.0);

                // Phase 2 — Peak-Velocity Morph: trigger LOADING_MORPH at ~35% burst (~0.21s).
                if self.windup_active && self.burst_progress >= Self::MORPH_FIRE_PROGRESS {
                    self.windup_active = false;
                    if let Some(next_kind) = self.pending_target_kind.take() {
                        self.begin_phase_aligned_morph(next_kind, LOADING_MORPH);
                    }
                }

                // Phase 3 — Deceleration Brake: settle cleanly onto base rotation.
                if self.burst_progress >= 1.0 {
                    if let Some(next_kind) = self.pending_target_kind.take() {
                        self.windup_active = false;
                        self.begin_phase_aligned_morph(next_kind, LOADING_MORPH);
                    }
                    self.burst_base_rad = (self.burst_base_rad + FRAC_PI_2).rem_euclid(TAU);
                    self.burst_progress = 0.0;
                    self.burst_active = false;
                }
            }
        } else {
            self.last_track_id = track_id;
            self.pending_target_kind = None;
            self.windup_active = false;
            if self.burst_active {
                // Freeze partial burst angle seamlessly when paused so 0% idle never drifts.
                let cur =
                    eval_cubic_bezier(0.24, 0.0, 0.68, 0.91, self.burst_progress) * FRAC_PI_2;
                self.burst_base_rad = (self.burst_base_rad + cur).rem_euclid(TAU);
                self.burst_progress = 0.0;
                self.burst_active = false;
            }
            if self.target_kind != Some(M3eShapeKind::Squircle) {
                self.begin_phase_aligned_morph(
                    M3eShapeKind::Squircle,
                    SpringSpec::from_preset(motion),
                );
            }
        }

        let active_spec = if is_playing {
            LOADING_MORPH
        } else {
            SpringSpec::from_preset(motion)
        };
        self.morph_spring.set_spec(active_spec);
        let morph_moving = self.morph_spring.step(clamped_dt);
        self.hover_spring.set_target(if hovered { 1.0 } else { 0.0 });
        let hover_moving = self.hover_spring.step(clamped_dt);

        let raw_poly = morph_shapes(&self.from_poly, &self.to_poly, self.morph_spring.value);
        let rotated = rotate_polygon(&raw_poly, self.total_rotation_rad());
        // High-frequency repaint only during active morph/burst/windup/hover; calm playing uses ~30 FPS cadence.
        let high_freq_moving =
            morph_moving || hover_moving || self.burst_active || self.windup_active;
        (
            rotated,
            self.target_kind.unwrap_or(M3eShapeKind::Squircle),
            high_freq_moving,
        )
    }
}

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

const BACKDROP_ORGANIC_SHAPES: [M3eShapeKind; 16] = [
    M3eShapeKind::Arch,
    M3eShapeKind::ClamShell,
    M3eShapeKind::Puffy,
    M3eShapeKind::Cookie6Sided,
    M3eShapeKind::Cookie7,
    M3eShapeKind::Cookie9,
    M3eShapeKind::Cookie12,
    M3eShapeKind::Clover4,
    M3eShapeKind::Clover8,
    M3eShapeKind::Flower,
    M3eShapeKind::Squircle,
    M3eShapeKind::Circle,
    M3eShapeKind::Bun,
    M3eShapeKind::Ghostish,
    M3eShapeKind::SoftBoom,
    M3eShapeKind::PuffyDiamond,
];

const BACKDROP_TENSION_SHAPES: [M3eShapeKind; 10] = [
    M3eShapeKind::Slanted,
    M3eShapeKind::Gem,
    M3eShapeKind::Pentagon,
    M3eShapeKind::Diamond,
    M3eShapeKind::Pill,
    M3eShapeKind::SoftBurst,
    M3eShapeKind::VerySunny,
    M3eShapeKind::Burst,
    M3eShapeKind::Boom,
    M3eShapeKind::Arrow,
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
    enforce_zero_overlap: bool,
) -> bool {
    if !enforce_zero_overlap {
        return true;
    }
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

/// Deterministically generates M3E backdrop shapes: `Clean` emits 0 shapes, `Minimal` preserves
/// strict `BACKDROP_MIN_GAP_PX` spacing, while expressive presets (`Editorial`, `Tension`, `Gallery`)
/// generate intentional overlapping `1+1=3` graphic art clusters along the perimeter.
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
    let enforce_zero_overlap = preset == M3eBackdropPreset::Minimal;

    let preset_salt: u64 = match preset {
        M3eBackdropPreset::Editorial => 0x1111_2222_3333_4444,
        M3eBackdropPreset::Tension => 0x5555_6666_7777_8888,
        M3eBackdropPreset::Gallery => 0x9999_AAAA_BBBB_CCCC,
        M3eBackdropPreset::Minimal => 0xDDDD_EEEE_FFFF_0000,
        M3eBackdropPreset::Clean => 0,
    };
    let mut rng = SplitMix64::new(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ preset_salt);

    // Expressive presets place intentional overlapping pairs (`1+1=3` hue intersections) around
    // perimeter anchors while keeping the center canvas readable.
    let anchor_specs: &[(f32, f32, f32, bool, u8)] = match preset {
        M3eBackdropPreset::Editorial => &[
            (0.03, 0.14, 0.30, false, 0),
            (0.15, 0.08, 0.25, true, 1),
            (0.96, 0.16, 0.28, true, 2),
            (0.84, 0.22, 0.22, false, 3),
            (0.87, 0.87, 0.31, false, 3),
            (0.97, 0.92, 0.26, true, 1),
        ],
        M3eBackdropPreset::Tension => &[
            (0.02, 0.12, 0.29, true, 1),
            (0.14, 0.21, 0.24, false, 3),
            (0.98, 0.14, 0.28, false, 0),
            (0.87, 0.21, 0.23, true, 2),
            (0.95, 0.88, 0.30, true, 1),
            (0.83, 0.94, 0.24, false, 0),
        ],
        M3eBackdropPreset::Gallery => &[
            (0.03, 0.10, 0.29, false, 0),
            (0.15, 0.18, 0.23, true, 3),
            (0.97, 0.12, 0.28, true, 1),
            (0.05, 0.88, 0.30, true, 2),
            (0.17, 0.93, 0.24, false, 0),
        ],
        M3eBackdropPreset::Minimal => &[
            (0.00, 0.10, 0.30, false, 0),
            (1.00, 0.92, 0.32, true, 1),
        ],
        M3eBackdropPreset::Clean => &[],
    };

    let mut placed = Vec::with_capacity(anchor_specs.len());
    for (slot_idx, &(nx, ny, r_frac, dashed, tone_slot)) in anchor_specs.iter().enumerate() {
        let pick_tension = match preset {
            M3eBackdropPreset::Tension => slot_idx % 2 == 0,
            M3eBackdropPreset::Gallery => slot_idx == 1 || slot_idx == 3,
            M3eBackdropPreset::Editorial => slot_idx == 2,
            _ => false,
        };
        let kind = if pick_tension {
            BACKDROP_TENSION_SHAPES[(rng.next_u64() as usize) % BACKDROP_TENSION_SHAPES.len()]
        } else {
            BACKDROP_ORGANIC_SHAPES[(rng.next_u64() as usize) % BACKDROP_ORGANIC_SHAPES.len()]
        };

        let base_r = (min_dim * r_frac).clamp(24.0, (min_dim * 0.38).max(24.0));
        let rot = rng.range(-0.45, 0.45);

        for attempt in 0..8usize {
            let jitter_scale = if attempt == 0 { 0.01 } else { 0.025 };
            let jx = rng.range(-jitter_scale, jitter_scale) * w;
            let jy = rng.range(-jitter_scale, jitter_scale) * h;
            let r_scale = 1.0 - (attempt as f32) * 0.05;
            let r = (base_r * r_scale).max(20.0);
            let center = pos2(
                viewport_rect.left() + (nx * w + jx).clamp(0.0, w),
                viewport_rect.top() + (ny * h + jy).clamp(0.0, h),
            );
            if can_place_backdrop_shape(&placed, center, r, dashed, enforce_zero_overlap) {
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

/// Paints bold graphic-art grid lines, overlapping `1+1=3` tonal clusters, inner highlights,
/// 3 stepped concentric contour echoes, and integrated organic wavy accent ribbons (strictly `unorm_tint`).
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

    if preset == M3eBackdropPreset::Clean {
        return;
    }

    // Layer 1: Subtle graphic canvas blueprint grid (0.08 UNORM-safe alpha).
    if preset != M3eBackdropPreset::Minimal {
        let grid_step = 48.0_f32;
        let grid_stroke = Stroke::new(1.0_f32, unorm_tint(palette.outline_variant, 0.08));
        let mut x = viewport_rect.left() + grid_step;
        while x < viewport_rect.right() {
            clipped.line_segment(
                [pos2(x, viewport_rect.top()), pos2(x, viewport_rect.bottom())],
                grid_stroke,
            );
            x += grid_step;
        }
        let mut y = viewport_rect.top() + grid_step;
        while y < viewport_rect.bottom() {
            clipped.line_segment(
                [pos2(viewport_rect.left(), y), pos2(viewport_rect.right(), y)],
                grid_stroke,
            );
            y += grid_step;
        }
    }

    // Layer 2 & 3: Bold overlapping `1+1=3` shape clusters + inner highlight + 3 stepped echo rings.
    let instances = generate_backdrop_composition(viewport_rect, preset, seed);
    for inst in &instances {
        let poly = rotate_polygon(inst.kind.polygon(), inst.rotation_rad);
        let static_tris = Some(inst.kind.triangles());
        let rect = Rect::from_center_size(inst.center, Vec2::splat(inst.radius * 2.0));
        let fill = match inst.tone_slot {
            0 => unorm_tint(palette.bg_pastel, 0.34),
            1 => unorm_tint(palette.bg_lobe, 0.31),
            2 => unorm_tint(palette.bg_scallop, 0.28),
            _ => unorm_tint(palette.tertiary, 0.24),
        };
        paint_polygon_mesh_with_tris(&clipped, rect, &poly, static_tris, None, fill, Color32::WHITE);

        if inst.dashed {
            if preset != M3eBackdropPreset::Minimal {
                // Inner tonal highlight layer deepens the 1+1=3 overlap zone.
                let core_rect =
                    Rect::from_center_size(inst.center, Vec2::splat(inst.radius * 1.18));
                paint_polygon_mesh_with_tris(
                    &clipped,
                    core_rect,
                    &poly,
                    static_tris,
                    None,
                    unorm_tint(palette.primary_container, 0.16),
                    Color32::WHITE,
                );
            }
            let dash_px = (inst.radius * 0.085).clamp(6.0, 10.0);
            if preset == M3eBackdropPreset::Minimal {
                let pts = dashed_contour_vertices(inst.center, inst.radius, &poly, dash_mode);
                paint_dashed_closed_loop(
                    &clipped,
                    &pts,
                    dash_px,
                    dash_px,
                    Stroke::new(1.6_f32, unorm_tint(palette.bg_dash, 0.30)),
                );
            } else {
                let ring_specs: [(f32, f32, f32, bool); 3] = [
                    (1.06, 2.0, 0.34, true),
                    (1.12, 1.7, 0.22, false),
                    (1.18, 1.5, 0.14, true),
                ];
                for (ring_scale, stroke_w, alpha, is_dashed) in ring_specs {
                    let ring_mode = if (ring_scale - 1.06).abs() < 0.01 {
                        dash_mode
                    } else {
                        M3eBackdropDashMode::ExactContour
                    };
                    let ring_pts = dashed_contour_vertices(
                        inst.center,
                        inst.radius * ring_scale,
                        &poly,
                        ring_mode,
                    );
                    let ring_col = unorm_tint(palette.bg_dash, alpha);
                    if is_dashed {
                        paint_dashed_closed_loop(
                            &clipped,
                            &ring_pts,
                            dash_px * 0.85,
                            dash_px * 0.85,
                            Stroke::new(stroke_w, ring_col),
                        );
                    } else {
                        let mut closed = Vec::with_capacity(SHAPE_POINTS + 1);
                        closed.extend_from_slice(&ring_pts);
                        closed.push(ring_pts[0]);
                        clipped.add(Shape::line(closed, Stroke::new(stroke_w, ring_col)));
                    }
                }
            }
        }
    }

    // Layer 4: Bold organic wavy accent ribbons weaving deliberately through cluster anchors.
    if preset != M3eBackdropPreset::Minimal && !instances.is_empty() {
        let phase_off = ((seed & 0xFF) as f32) * 0.17;
        let top_anchor_y = instances
            .first()
            .map(|inst| inst.center.y)
            .unwrap_or(viewport_rect.top() + 96.0);
        let bot_anchor_y = instances
            .last()
            .map(|inst| inst.center.y)
            .unwrap_or(viewport_rect.bottom() - 96.0);
        let ribbon_w = (viewport_rect.width() * 0.48).clamp(240.0, 560.0);
        let ribbons = [
            (
                pos2(viewport_rect.left() - 16.0, top_anchor_y),
                14.0_f32,
                3.2_f32,
                unorm_tint(palette.primary, 0.22),
            ),
            (
                pos2(viewport_rect.right() - ribbon_w + 16.0, bot_anchor_y),
                12.0_f32,
                2.8_f32,
                unorm_tint(palette.tertiary, 0.19),
            ),
        ];
        for (idx, (origin, amp, width, col)) in ribbons.into_iter().enumerate() {
            let steps = 64usize;
            let mut pts = Vec::with_capacity(steps + 1);
            for i in 0..=steps {
                let u = i as f32 / steps as f32;
                let x = origin.x + u * ribbon_w;
                let env = (u * PI).sin().max(0.0).powf(0.45);
                let y = origin.y + (u * TAU * 2.25 + phase_off + idx as f32 * 1.3).sin() * amp * env;
                pts.push(pos2(x, y));
            }
            clipped.add(Shape::line(pts, Stroke::new(width, col)));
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

/// Paints a lightweight UNORM-safe rounded rectangle or textured artwork rect using native
/// `RectShape`, avoiding per-card polygon tessellation when resting or rounding to a circle.
pub fn paint_rounded_artwork(
    painter: &Painter,
    rect: Rect,
    rounding: egui::CornerRadius,
    texture_id: Option<TextureId>,
    fallback_fill: Color32,
    tint: Color32,
) {
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    match texture_id {
        Some(tex) => {
            let rs = egui::epaint::RectShape::filled(rect, rounding, tint).with_texture(
                tex,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            );
            painter.add(Shape::Rect(rs));
        }
        None => {
            painter.rect_filled(rect, rounding, fallback_fill);
        }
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

    if rest_shape == M3eShapeKind::Squircle
        && (t_clamped <= 0.01
            || target_shape == M3eShapeKind::Circle
            || target_shape == M3eShapeKind::Squircle)
    {
        let dim = draw_rect.width().min(draw_rect.height());
        let r_frac = if target_shape == M3eShapeKind::Circle {
            0.22 + 0.28 * t_clamped
        } else {
            0.22
        };
        let rounding =
            egui::CornerRadius::same((dim * r_frac).round().clamp(4.0, dim * 0.5) as u8);
        paint_rounded_artwork(
            painter,
            draw_rect,
            rounding,
            tex_id,
            fallback_fill,
            Color32::WHITE,
        );
    } else {
        let poly = morph_shapes(rest_shape.polygon(), target_shape.polygon(), t);
        paint_morphed_artwork(
            painter,
            draw_rect,
            &poly,
            tex_id,
            fallback_fill,
            Color32::WHITE,
        );
    }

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

#[inline]
fn cross2d(a: Pos2, b: Pos2, c: Pos2) -> f32 {
    (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)
}

#[inline]
fn point_in_cw_triangle(p: Pos2, a: Pos2, b: Pos2, c: Pos2, eps: f32) -> bool {
    cross2d(a, b, p) >= -eps && cross2d(b, c, p) >= -eps && cross2d(c, a, p) >= -eps
}

/// Deterministic Ear-Clipping triangulation for clockwise screen-space (`+y` down) polygons.
/// Handles concave silhouettes (`Heart`, `Arrow`, `Ghostish`, `Bun`, `Fan`) with zero folding.
pub(crate) fn ear_clip_triangulate(pts: &[Pos2]) -> Vec<[u32; 3]> {
    #[cfg(test)]
    EAR_CLIP_CALL_COUNT.fetch_add(1, Ordering::Relaxed);

    let n = pts.len();
    if n < 3 {
        return Vec::new();
    }
    let mut tris = Vec::with_capacity(n - 2);
    if n == 3 {
        tris.push([0, 1, 2]);
        return tris;
    }

    let mut rem: Vec<u32> = (0..n as u32).collect();
    let mut eps = 1e-5_f32;
    while rem.len() > 3 {
        let m = rem.len();
        let mut clipped = false;
        for i in 0..m {
            let prev = rem[(i + m - 1) % m];
            let curr = rem[i];
            let next = rem[(i + 1) % m];
            let a = pts[prev as usize];
            let b = pts[curr as usize];
            let c = pts[next as usize];
            if cross2d(a, b, c) <= eps {
                continue;
            }
            let mut has_inside = false;
            for &other in &rem {
                if other == prev || other == curr || other == next {
                    continue;
                }
                if point_in_cw_triangle(pts[other as usize], a, b, c, eps) {
                    has_inside = true;
                    break;
                }
            }
            if !has_inside {
                tris.push([prev, curr, next]);
                rem.remove(i);
                clipped = true;
                break;
            }
        }
        if !clipped {
            if eps > -1e-2 {
                // Relax tolerance on nearly-collinear segments before falling back.
                eps = -1e-2;
                continue;
            }
            // Deterministic convex-most fallback so degenerate inputs still emit exactly n - 2 triangles.
            let mut best_i = 0usize;
            let mut best_cross = f32::NEG_INFINITY;
            for i in 0..m {
                let a = pts[rem[(i + m - 1) % m] as usize];
                let b = pts[rem[i] as usize];
                let c = pts[rem[(i + 1) % m] as usize];
                let cr = cross2d(a, b, c);
                if cr > best_cross {
                    best_cross = cr;
                    best_i = i;
                }
            }
            let prev = rem[(best_i + m - 1) % m];
            let curr = rem[best_i];
            let next = rem[(best_i + 1) % m];
            tris.push([prev, curr, next]);
            rem.remove(best_i);
        }
    }
    if rem.len() == 3 {
        tris.push([rem[0], rem[1], rem[2]]);
    }
    tris
}

fn cached_shape_triangles() -> &'static [Vec<[u32; 3]>; SHAPE_COUNT] {
    static TRI_CACHE: OnceLock<[Vec<[u32; 3]>; SHAPE_COUNT]> = OnceLock::new();
    TRI_CACHE.get_or_init(|| {
        let mut out: [Vec<[u32; 3]>; SHAPE_COUNT] = std::array::from_fn(|_| Vec::new());
        for &kind in M3eShapeKind::ALL {
            let poly = kind.polygon();
            let pts: Vec<Pos2> = poly.points.iter().map(|&[x, y]| pos2(x, y)).collect();
            out[kind as usize] = ear_clip_triangulate(&pts);
        }
        out
    })
}

/// Signed distance to a rounded rectangle with per-corner radii (`<= 0.0` strictly inside).
#[inline]
pub fn rounded_rect_sdf_per_corner(rect: Rect, rounding: CornerRadius, p: Pos2) -> f32 {
    let half = rect.size() * 0.5;
    let d_center = p - rect.center();
    let r = if d_center.x < 0.0 {
        if d_center.y < 0.0 {
            f32::from(rounding.nw)
        } else {
            f32::from(rounding.sw)
        }
    } else if d_center.y < 0.0 {
        f32::from(rounding.ne)
    } else {
        f32::from(rounding.se)
    }
    .clamp(0.0, half.x.min(half.y));
    let q = d_center.abs() - (half - vec2(r, r));
    q.max(Vec2::ZERO).length() + q.x.max(q.y).min(0.0) - r
}

fn clamp_inside_rounded_rect_per_corner(rect: Rect, rounding: CornerRadius, p: Pos2) -> Pos2 {
    let half = rect.size() * 0.5;
    let q = pos2(
        p.x.clamp(rect.left(), rect.right()),
        p.y.clamp(rect.top(), rect.bottom()),
    );
    let r = if q.x < rect.center().x {
        if q.y < rect.center().y {
            f32::from(rounding.nw)
        } else {
            f32::from(rounding.sw)
        }
    } else if q.y < rect.center().y {
        f32::from(rounding.ne)
    } else {
        f32::from(rounding.se)
    }
    .clamp(0.0, half.x.min(half.y));
    if r <= 0.5 {
        return q;
    }
    let cx = q.x.clamp(rect.left() + r, rect.right() - r);
    let cy = q.y.clamp(rect.top() + r, rect.bottom() - r);
    let d = q - pos2(cx, cy);
    let len = d.length();
    if len > r && len > 1e-6 {
        pos2(cx, cy) + d * (r / len)
    } else {
        q
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct ClippedShapeCacheKey {
    kind: M3eShapeKind,
    off_x_q: i32,
    off_y_q: i32,
    shape_w_q: i32,
    shape_h_q: i32,
    card_w_q: i32,
    card_h_q: i32,
    corners: [u8; 4],
    rot_q: i32,
}

type ClippedMeshParts = (Vec<[f32; 2]>, Option<[f32; 2]>, Vec<[u32; 3]>);

#[derive(Clone)]
struct CachedClippedMesh {
    rel_pts: Vec<[f32; 2]>,
    rel_center: Option<[f32; 2]>,
    tris: Vec<[u32; 3]>,
    last_tick: u64,
}

struct BoundedMeshLru<K, const MAX: usize> {
    entries: HashMap<K, CachedClippedMesh>,
    tick: u64,
}

impl<K: Copy + Eq + std::hash::Hash, const MAX: usize> BoundedMeshLru<K, MAX> {
    fn new() -> Self {
        Self {
            entries: HashMap::with_capacity(MAX),
            tick: 0,
        }
    }

    fn get_or_build(
        &mut self,
        key: K,
        build: impl FnOnce() -> ClippedMeshParts,
    ) -> &CachedClippedMesh {
        self.tick = self.tick.wrapping_add(1);
        let now_tick = self.tick;
        if self.entries.contains_key(&key) {
            let entry = self.entries.get_mut(&key).expect("checked contains_key");
            entry.last_tick = now_tick;
            return self.entries.get(&key).expect("checked contains_key");
        }
        if self.entries.len() >= MAX {
            if let Some(evict_key) = self
                .entries
                .iter()
                .min_by_key(|(_, v)| v.last_tick)
                .map(|(k, _)| *k)
            {
                self.entries.remove(&evict_key);
            }
        }
        let (rel_pts, rel_center, tris) = build();
        self.entries.insert(
            key,
            CachedClippedMesh {
                rel_pts,
                rel_center,
                tris,
                last_tick: now_tick,
            },
        );
        self.entries.get(&key).expect("inserted entry")
    }
}

thread_local! {
    static CLIPPED_SHAPE_LRU: RefCell<BoundedMeshLru<ClippedShapeCacheKey, 128>> =
        RefCell::new(BoundedMeshLru::new());
}

fn finalize_clipped_boundary(
    origin: Pos2,
    center: Pos2,
    boundary: &[Pos2],
) -> ClippedMeshParts {
    let star_shaped = (0..boundary.len()).all(|i| {
        let a = boundary[i];
        let b = boundary[(i + 1) % boundary.len()];
        cross2d(center, a, b) > 1e-2
    });
    let rel_pts: Vec<[f32; 2]> = boundary
        .iter()
        .map(|p| [p.x - origin.x, p.y - origin.y])
        .collect();
    if star_shaped {
        let n = boundary.len() as u32;
        let tris: Vec<[u32; 3]> = (0..n).map(|i| [n, i, (i + 1) % n]).collect();
        (rel_pts, Some([center.x - origin.x, center.y - origin.y]), tris)
    } else {
        let tris = ear_clip_triangulate(boundary);
        (rel_pts, None, tris)
    }
}

fn emit_cached_clipped_mesh(
    painter: &Painter,
    origin: Pos2,
    cached: &CachedClippedMesh,
    fill: Color32,
) {
    if cached.tris.is_empty() {
        return;
    }
    let mut mesh = Mesh::default();
    mesh.vertices
        .reserve(cached.rel_pts.len() + usize::from(cached.rel_center.is_some()));
    mesh.indices.reserve(cached.tris.len() * 3);
    for &[rx, ry] in &cached.rel_pts {
        mesh.vertices.push(Vertex {
            pos: pos2(origin.x + rx, origin.y + ry),
            uv: WHITE_UV,
            color: fill,
        });
    }
    if let Some([cx, cy]) = cached.rel_center {
        mesh.vertices.push(Vertex {
            pos: pos2(origin.x + cx, origin.y + cy),
            uv: WHITE_UV,
            color: fill,
        });
    }
    for &[a, b, c] in &cached.tris {
        mesh.indices.extend_from_slice(&[a, b, c]);
    }
    painter.add(Shape::mesh(mesh));
}

fn build_clipped_mesh_geometry(
    clip_rect: Rect,
    shape_rect: Rect,
    kind: M3eShapeKind,
    rotation_rad: f32,
    corner_radius: CornerRadius,
) -> ClippedMeshParts {
    let poly = if rotation_rad.abs() > 1e-4 {
        rotate_polygon(kind.polygon(), rotation_rad)
    } else {
        *kind.polygon()
    };
    let half_w = shape_rect.width() * 0.5;
    let half_h = shape_rect.height() * 0.5;
    let raw_center = shape_rect.center();
    let center = if rounded_rect_sdf_per_corner(clip_rect, corner_radius, raw_center) <= -0.5 {
        raw_center
    } else {
        clamp_inside_rounded_rect_per_corner(clip_rect.shrink(1.0), corner_radius, raw_center)
    };

    let mut boundary = Vec::with_capacity(SHAPE_POINTS);
    for &[px, py] in &poly.points {
        let v = pos2(raw_center.x + px * half_w, raw_center.y + py * half_h);
        let clipped = if rounded_rect_sdf_per_corner(clip_rect, corner_radius, v) <= 0.0 {
            v
        } else {
            let mut lo = 0.0_f32;
            let mut hi = 1.0_f32;
            for _ in 0..12 {
                let mid = 0.5 * (lo + hi);
                let pt = center + (v - center) * mid;
                if rounded_rect_sdf_per_corner(clip_rect, corner_radius, pt) <= 0.0 {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            center + (v - center) * lo
        };
        boundary.push(clipped);
    }

    finalize_clipped_boundary(clip_rect.min, center, &boundary)
}

/// Paints a rotated, filled M3E `MaterialShape` clipped strictly inside `(card_rect, corner_radius)`
/// using a bounded 128-entry `thread_local!` LRU cache (O(1) steady-frame hit, zero re-clipping).
pub fn paint_rounded_clipped_shape_rotated(
    painter: &Painter,
    shape_rect: Rect,
    kind: M3eShapeKind,
    rotation_rad: f32,
    card_rect: Rect,
    corner_radius: CornerRadius,
    fill: Color32,
) {
    let clip_rect = card_rect.shrink(0.5);
    if !clip_rect.is_positive()
        || shape_rect.width() <= 1.0
        || shape_rect.height() <= 1.0
        || fill == Color32::TRANSPARENT
    {
        return;
    }

    let q_half = |v: f32| (v * 2.0).round().clamp(-32768.0, 32767.0) as i32;
    let rot_norm = if rotation_rad.is_finite() {
        rotation_rad.rem_euclid(TAU)
    } else {
        0.0
    };
    let key = ClippedShapeCacheKey {
        kind,
        off_x_q: q_half(shape_rect.center().x - clip_rect.left()),
        off_y_q: q_half(shape_rect.center().y - clip_rect.top()),
        shape_w_q: q_half(shape_rect.width()),
        shape_h_q: q_half(shape_rect.height()),
        card_w_q: q_half(clip_rect.width()),
        card_h_q: q_half(clip_rect.height()),
        corners: [
            corner_radius.nw,
            corner_radius.ne,
            corner_radius.sw,
            corner_radius.se,
        ],
        rot_q: (rot_norm * 100.0).round() as i32,
    };

    CLIPPED_SHAPE_LRU.with(|cell| {
        let mut lru = cell.borrow_mut();
        let cached = lru.get_or_build(key, || {
            build_clipped_mesh_geometry(clip_rect, shape_rect, kind, rot_norm, corner_radius)
        });
        emit_cached_clipped_mesh(painter, clip_rect.min, cached, fill);
    });
}

/// Paints a filled M3E `MaterialShape` clipped strictly inside `(card_rect, corner_radius)`
/// using the cached SDF-clamped + star-fan / Ear-Clipped mesh (zero square corner bleed).
#[allow(dead_code)]
pub fn paint_rounded_clipped_shape(
    painter: &Painter,
    shape_rect: Rect,
    kind: M3eShapeKind,
    card_rect: Rect,
    corner_radius: CornerRadius,
    fill: Color32,
) {
    paint_rounded_clipped_shape_rotated(
        painter,
        shape_rect,
        kind,
        0.0,
        card_rect,
        corner_radius,
        fill,
    );
}

#[inline]
fn sculpted_playbar_r_end(bounds: Rect, crest_rise: f32) -> f32 {
    ((bounds.height() - crest_rise) * 0.5).clamp(12.0, bounds.width() * 0.22)
}

#[inline]
fn sculpted_playbar_top_y(bounds: Rect, crest_rise: f32, x: f32, r_end: f32) -> f32 {
    let wing_top = bounds.top() + crest_rise;
    let crest_half_w = (bounds.width() * 0.24)
        .clamp(120.0, 220.0)
        .min((bounds.width() * 0.5 - r_end - 8.0).max(40.0));
    let dx = (x - bounds.center().x).abs();
    if dx >= crest_half_w {
        wing_top
    } else {
        let t = dx / crest_half_w;
        let bell = (0.5 * (1.0 + (PI * t).cos())).powf(1.35);
        wing_top - crest_rise * bell
    }
}

#[inline]
fn sculpted_playbar_bot_y(bounds: Rect, x: f32, r_end: f32) -> f32 {
    let left_flat = bounds.left() + r_end;
    let right_flat = bounds.right() - r_end;
    if x <= left_flat || x >= right_flat || right_flat <= left_flat {
        bounds.bottom()
    } else {
        let u = (x - left_flat) / (right_flat - left_flat);
        let env = (u * PI).sin().powf(1.4);
        let wave = 0.5 - 0.5 * (u * TAU * 2.0).cos();
        bounds.bottom() - 2.6 * env * wave
    }
}

#[inline]
pub fn is_inside_sculpted_playbar(bounds: Rect, crest_rise: f32, p: Pos2) -> bool {
    if p.x < bounds.left() || p.x > bounds.right() || p.y < bounds.top() || p.y > bounds.bottom() {
        return false;
    }
    let r_end = sculpted_playbar_r_end(bounds, crest_rise);
    let left_cx = bounds.left() + r_end;
    let right_cx = bounds.right() - r_end;
    let wing_mid_y = bounds.top() + crest_rise + r_end;
    if p.x < left_cx {
        p.distance(pos2(left_cx, wing_mid_y)) <= r_end
    } else if p.x > right_cx {
        p.distance(pos2(right_cx, wing_mid_y)) <= r_end
    } else {
        p.y >= sculpted_playbar_top_y(bounds, crest_rise, p.x, r_end)
            && p.y <= sculpted_playbar_bot_y(bounds, p.x, r_end)
    }
}

/// Builds a smooth `>= 160`-point clockwise organic sculpted contour for `ExpressiveDock`
/// with a raised curved transport crest (`+crest_rise`), plump pill ends, and subtle base wave.
pub fn build_sculpted_playbar_contour(bounds: Rect, crest_rise: f32) -> Vec<Pos2> {
    let r_end = sculpted_playbar_r_end(bounds, crest_rise);
    let left_cx = bounds.left() + r_end;
    let right_cx = (bounds.right() - r_end).max(left_cx + 1.0);
    let wing_mid_y = bounds.top() + crest_rise + r_end;

    let mut pts = Vec::with_capacity(184);
    // 1) Top sculpted edge + central arch crest (89 pts, left_cx -> right_cx).
    let top_steps = 88usize;
    for i in 0..=top_steps {
        let x = left_cx + (right_cx - left_cx) * (i as f32 / top_steps as f32);
        let y = sculpted_playbar_top_y(bounds, crest_rise, x, r_end);
        pts.push(pos2(x, y));
    }
    // 2) Right plump pill cap (16 pts, -PI/2 -> +PI/2).
    let cap_steps = 16usize;
    for i in 1..=cap_steps {
        let a = -FRAC_PI_2 + PI * (i as f32 / cap_steps as f32);
        pts.push(pos2(right_cx + r_end * a.cos(), wing_mid_y + r_end * a.sin()));
    }
    // 3) Bottom organic wave edge (63 interior pts, right_cx -> left_cx).
    let bot_steps = 64usize;
    for i in 1..bot_steps {
        let x = right_cx - (right_cx - left_cx) * (i as f32 / bot_steps as f32);
        let y = sculpted_playbar_bot_y(bounds, x, r_end);
        pts.push(pos2(x, y));
    }
    // 4) Left plump pill cap (16 pts, +PI/2 -> +3*PI/2).
    for i in 0..cap_steps {
        let a = FRAC_PI_2 + PI * (i as f32 / cap_steps as f32);
        pts.push(pos2(left_cx + r_end * a.cos(), wing_mid_y + r_end * a.sin()));
    }
    pts
}

fn paint_feathered_contour_fill(
    painter: &Painter,
    pts: &[Pos2],
    center: Pos2,
    fill: Color32,
    feather_px: f32,
) {
    let n = pts.len();
    if n < 3 || fill == Color32::TRANSPARENT {
        return;
    }
    let mut mesh = Mesh::default();
    mesh.vertices.reserve(2 * n + 1);
    mesh.indices.reserve(n * 9);

    for &pos in pts {
        mesh.vertices.push(Vertex {
            pos,
            uv: WHITE_UV,
            color: fill,
        });
    }
    let norm_or_zero = |v: Vec2| -> Vec2 {
        let len = v.length();
        if len > 1e-6 { v / len } else { Vec2::ZERO }
    };
    for i in 0..n {
        let p_prev = pts[(i + n - 1) % n];
        let p_curr = pts[i];
        let p_next = pts[(i + 1) % n];
        let e0 = p_curr - p_prev;
        let e1 = p_next - p_curr;
        let n0 = norm_or_zero(vec2(e0.y, -e0.x));
        let n1 = norm_or_zero(vec2(e1.y, -e1.x));
        let mut norm = norm_or_zero(n0 + n1);
        if norm == Vec2::ZERO {
            norm = norm_or_zero(p_curr - center);
        }
        mesh.vertices.push(Vertex {
            pos: p_curr + norm * feather_px,
            uv: WHITE_UV,
            color: Color32::TRANSPARENT,
        });
    }
    let center_idx = (2 * n) as u32;
    mesh.vertices.push(Vertex {
        pos: center,
        uv: WHITE_UV,
        color: fill,
    });

    for i in 0..n {
        let next_i = (i + 1) % n;
        let curr = i as u32;
        let next = next_i as u32;
        mesh.indices.extend_from_slice(&[center_idx, curr, next]);
        let outer_curr = (n + i) as u32;
        let outer_next = (n + next_i) as u32;
        mesh.indices.extend_from_slice(&[curr, outer_curr, outer_next]);
        mesh.indices.extend_from_slice(&[curr, outer_next, next]);
    }
    painter.add(Shape::mesh(mesh));
}

/// Paints the custom organic sculpted `ExpressiveDock` playbar surface with a soft sculpted
/// elevation shadow, `1.25 px` AA feathered fill, and crisp contour outline (ZERO `painter.rect`).
pub fn paint_sculpted_playbar_surface(
    painter: &Painter,
    bounds: Rect,
    crest_rise: f32,
    fill: Color32,
    stroke: Stroke,
    shadow_color: Color32,
) {
    if bounds.width() <= 16.0 || bounds.height() <= crest_rise + 8.0 {
        return;
    }
    let pts = build_sculpted_playbar_contour(bounds, crest_rise);
    let center = pos2(bounds.center().x, bounds.center().y + crest_rise * 0.25);

    if shadow_color != Color32::TRANSPARENT {
        let outer_pts: Vec<Pos2> = pts.iter().map(|&p| p + vec2(0.0, 6.0)).collect();
        paint_feathered_contour_fill(
            painter,
            &outer_pts,
            center + vec2(0.0, 6.0),
            unorm_tint(shadow_color, 0.45),
            9.0,
        );
        let near_pts: Vec<Pos2> = pts.iter().map(|&p| p + vec2(0.0, 3.0)).collect();
        paint_feathered_contour_fill(
            painter,
            &near_pts,
            center + vec2(0.0, 3.0),
            unorm_tint(shadow_color, 0.72),
            4.5,
        );
    }

    paint_feathered_contour_fill(painter, &pts, center, fill, FEATHER_PX);

    if stroke.width > 0.0 && stroke.color != Color32::TRANSPARENT {
        let mut closed = Vec::with_capacity(pts.len() + 1);
        closed.extend_from_slice(&pts);
        closed.push(pts[0]);
        painter.add(Shape::line(closed, stroke));
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct SculptedClipCacheKey {
    kind: M3eShapeKind,
    off_x_q: i32,
    off_y_q: i32,
    shape_w_q: i32,
    shape_h_q: i32,
    bounds_w_q: i32,
    bounds_h_q: i32,
    crest_q: i32,
    rot_q: i32,
}

thread_local! {
    static SCULPTED_PLAYBAR_LRU: RefCell<BoundedMeshLru<SculptedClipCacheKey, 32>> =
        RefCell::new(BoundedMeshLru::new());
}

/// Paints a rotated, filled M3E `MaterialShape` clipped strictly inside the sculpted `ExpressiveDock`
/// silhouette via a bounded 32-entry `thread_local!` LRU cache (zero per-frame bisection/ear-clip).
pub fn paint_sculpted_playbar_clipped_shape(
    painter: &Painter,
    shape_rect: Rect,
    kind: M3eShapeKind,
    rotation_rad: f32,
    bounds: Rect,
    crest_rise: f32,
    fill: Color32,
) {
    let clip_bounds = bounds.shrink(0.5);
    if !clip_bounds.is_positive()
        || shape_rect.width() <= 1.0
        || shape_rect.height() <= 1.0
        || fill == Color32::TRANSPARENT
    {
        return;
    }

    let q_half = |v: f32| (v * 2.0).round().clamp(-32768.0, 32767.0) as i32;
    let rot_norm = if rotation_rad.is_finite() {
        rotation_rad.rem_euclid(TAU)
    } else {
        0.0
    };
    let key = SculptedClipCacheKey {
        kind,
        off_x_q: q_half(shape_rect.center().x - clip_bounds.left()),
        off_y_q: q_half(shape_rect.center().y - clip_bounds.top()),
        shape_w_q: q_half(shape_rect.width()),
        shape_h_q: q_half(shape_rect.height()),
        bounds_w_q: q_half(clip_bounds.width()),
        bounds_h_q: q_half(clip_bounds.height()),
        crest_q: q_half(crest_rise),
        rot_q: (rot_norm * 100.0).round() as i32,
    };

    SCULPTED_PLAYBAR_LRU.with(|cell| {
        let mut lru = cell.borrow_mut();
        let origin = clip_bounds.min;
        let cached = lru.get_or_build(key, || {
            let poly = if rot_norm.abs() > 1e-4 {
                rotate_polygon(kind.polygon(), rot_norm)
            } else {
                *kind.polygon()
            };
            let half_w = shape_rect.width() * 0.5;
            let half_h = shape_rect.height() * 0.5;
            let raw_center = shape_rect.center();
            let r_end = sculpted_playbar_r_end(clip_bounds, crest_rise);
            let wing_mid_y = clip_bounds.top() + crest_rise + r_end;
            let center =
                if is_inside_sculpted_playbar(clip_bounds.shrink(1.0), crest_rise, raw_center) {
                    raw_center
                } else {
                    let cx = raw_center
                        .x
                        .clamp(clip_bounds.left() + r_end, clip_bounds.right() - r_end);
                    let top_y = sculpted_playbar_top_y(clip_bounds, crest_rise, cx, r_end) + 2.0;
                    let bot_y = sculpted_playbar_bot_y(clip_bounds, cx, r_end) - 2.0;
                    pos2(cx, raw_center.y.clamp(top_y.min(wing_mid_y), bot_y.max(top_y)))
                };

            let mut boundary = Vec::with_capacity(SHAPE_POINTS);
            for &[px, py] in &poly.points {
                let v = pos2(raw_center.x + px * half_w, raw_center.y + py * half_h);
                let clipped = if is_inside_sculpted_playbar(clip_bounds, crest_rise, v) {
                    v
                } else {
                    let mut lo = 0.0_f32;
                    let mut hi = 1.0_f32;
                    for _ in 0..12 {
                        let mid = 0.5 * (lo + hi);
                        let pt = center + (v - center) * mid;
                        if is_inside_sculpted_playbar(clip_bounds, crest_rise, pt) {
                            lo = mid;
                        } else {
                            hi = mid;
                        }
                    }
                    center + (v - center) * lo
                };
                boundary.push(clipped);
            }

            finalize_clipped_boundary(origin, center, &boundary)
        });

        emit_cached_clipped_mesh(painter, origin, cached, fill);
    });
}

fn paint_polygon_mesh_with_tris(
    painter: &Painter,
    rect: Rect,
    poly: &ShapePolygon,
    precomputed_tris: Option<&[[u32; 3]]>,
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

    let use_center_fan = precomputed_tris.is_none() && poly.is_origin_star_shaped();
    mesh.vertices
        .reserve(2 * SHAPE_POINTS + usize::from(use_center_fan));
    mesh.indices.reserve((3 * SHAPE_POINTS) * 3);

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

    if let Some(tris) = precomputed_tris {
        for &[a, b, c] in tris {
            mesh.indices.extend_from_slice(&[a, b, c]);
        }
    } else if use_center_fan {
        // O(n) center-fan fast path for star-shaped/convex polygons (zero ear-clipping).
        let center_idx = (2 * SHAPE_POINTS) as u32;
        mesh.vertices.push(Vertex {
            pos: center,
            uv: if textured { pos2(0.5, 0.5) } else { WHITE_UV },
            color,
        });
        for i in 0..SHAPE_POINTS {
            mesh.indices.extend_from_slice(&[
                center_idx,
                i as u32,
                ((i + 1) % SHAPE_POINTS) as u32,
            ]);
        }
    } else {
        for [a, b, c] in ear_clip_triangulate(&inner_pos) {
            mesh.indices.extend_from_slice(&[a, b, c]);
        }
    }

    for i in 0..SHAPE_POINTS {
        let next_i = (i + 1) % SHAPE_POINTS;
        let curr = i as u32;
        let next = next_i as u32;
        let outer_curr = (SHAPE_POINTS + i) as u32;
        let outer_next = (SHAPE_POINTS + next_i) as u32;
        mesh.indices.extend_from_slice(&[curr, outer_curr, outer_next]);
        mesh.indices.extend_from_slice(&[curr, outer_next, next]);
    }

    painter.add(Shape::mesh(mesh));
}

/// Paints a morphed M3E shape via `O(n)` center-fan (for star-shaped/convex polygons) or
/// Ear-Clipping fallback (`egui::Mesh`) with a `1.25 px` anti-aliased perimeter feather ring.
pub fn paint_morphed_artwork(
    painter: &Painter,
    rect: Rect,
    poly: &ShapePolygon,
    texture_id: Option<TextureId>,
    fallback_fill: Color32,
    tint: Color32,
) {
    paint_polygon_mesh_with_tris(painter, rect, poly, None, texture_id, fallback_fill, tint);
}

/// Paints a filled M3E shape inside `rect` with `1.25 px` anti-aliased feathering using the
/// statically cached `OnceLock` triangulation (zero per-frame ear-clipping).
pub fn paint_filled_shape(painter: &Painter, rect: Rect, kind: M3eShapeKind, fill: Color32) {
    paint_polygon_mesh_with_tris(
        painter,
        rect,
        kind.polygon(),
        Some(kind.triangles()),
        None,
        fill,
        Color32::WHITE,
    );
}

/// Paints an M3E expressive time-of-day badge (`Cookie12` + vector sun for 06:00..=17:59,
/// `SoftBurst` + crescent moon & triangulated 4-point star for evening/night) using strictly UNORM-safe opaque colors.
pub fn paint_time_of_day_emblem(
    painter: &Painter,
    center: Pos2,
    radius: f32,
    hour: u8,
    badge_fill: Color32,
    icon_color: Color32,
) {
    let r = radius.max(8.0);
    let badge_rect = Rect::from_center_size(center, Vec2::splat(r * 2.0));
    let is_day = (6..=17).contains(&hour);
    let kind = if is_day {
        M3eShapeKind::Cookie12
    } else {
        M3eShapeKind::SoftBurst
    };
    paint_filled_shape(painter, badge_rect, kind, badge_fill);

    if is_day {
        painter.circle_filled(center, r * 0.24, icon_color);
        let ray_stroke = Stroke::new((r * 0.09).clamp(1.4, 2.4), icon_color);
        let inner = r * 0.36;
        let outer = r * 0.54;
        for i in 0..8 {
            let ang = (i as f32) * (TAU / 8.0);
            let (s, c) = ang.sin_cos();
            painter.line_segment(
                [
                    pos2(center.x + c * inner, center.y + s * inner),
                    pos2(center.x + c * outer, center.y + s * outer),
                ],
                ray_stroke,
            );
        }
    } else {
        let moon_c = pos2(center.x - r * 0.07, center.y + r * 0.04);
        painter.circle_filled(moon_c, r * 0.36, icon_color);
        painter.circle_filled(
            pos2(moon_c.x + r * 0.17, moon_c.y - r * 0.13),
            r * 0.29,
            badge_fill,
        );
        // Triangulated 4-point star sparkle via center-fan Mesh (never concave `convex_polygon`).
        let star_c = pos2(center.x + r * 0.29, center.y - r * 0.25);
        let sr = (r * 0.17).max(2.4);
        let si = sr * 0.32;
        let ring = [
            pos2(star_c.x, star_c.y - sr),
            pos2(star_c.x + si, star_c.y - si),
            pos2(star_c.x + sr, star_c.y),
            pos2(star_c.x + si, star_c.y + si),
            pos2(star_c.x, star_c.y + sr),
            pos2(star_c.x - si, star_c.y + si),
            pos2(star_c.x - sr, star_c.y),
            pos2(star_c.x - si, star_c.y - si),
        ];
        let mut star_mesh = Mesh::default();
        star_mesh.vertices.push(Vertex {
            pos: star_c,
            uv: WHITE_UV,
            color: icon_color,
        });
        for &pt in &ring {
            star_mesh.vertices.push(Vertex {
                pos: pt,
                uv: WHITE_UV,
                color: icon_color,
            });
        }
        for i in 0..8u32 {
            star_mesh
                .indices
                .extend_from_slice(&[0, 1 + i, 1 + ((i + 1) % 8)]);
        }
        painter.add(Shape::mesh(star_mesh));
        painter.circle_filled(
            pos2(center.x + r * 0.42, center.y - r * 0.05),
            (r * 0.055).max(1.0),
            icon_color,
        );
    }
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
        M3eShapeKind::Squircle => resample_uniform(
            &RoundedPolygon::regular(
                4,
                1.0,
                CornerRounding::new(0.46, 0.70),
                -FRAC_PI_2 + std::f32::consts::FRAC_PI_4,
            )
            .sample_dense(20),
        ),
        M3eShapeKind::Cookie4 => resample_uniform(
            &RoundedPolygon::star(
                4,
                1.0,
                0.74,
                CornerRounding::new(0.28, 0.60),
                CornerRounding::new(0.22, 0.55),
            )
            .sample_dense(20),
        ),
        M3eShapeKind::Cookie7 => resample_uniform(
            &RoundedPolygon::star(
                7,
                1.0,
                0.80,
                CornerRounding::new(0.20, 0.55),
                CornerRounding::new(0.16, 0.50),
            )
            .sample_dense(18),
        ),
        M3eShapeKind::Cookie9 => resample_uniform(
            &RoundedPolygon::star(
                9,
                1.0,
                0.82,
                CornerRounding::new(0.17, 0.55),
                CornerRounding::new(0.14, 0.50),
            )
            .sample_dense(18),
        ),
        M3eShapeKind::Cookie12 => resample_uniform(
            &RoundedPolygon::star(
                12,
                1.0,
                0.85,
                CornerRounding::new(0.13, 0.55),
                CornerRounding::new(0.11, 0.50),
            )
            .sample_dense(16),
        ),
        M3eShapeKind::Clover4 => resample_uniform(
            &RoundedPolygon::star(
                4,
                1.0,
                0.52,
                CornerRounding::new(0.34, 0.45),
                CornerRounding::new(0.12, 0.40),
            )
            .sample_dense(20),
        ),
        M3eShapeKind::Clover8 => resample_uniform(
            &RoundedPolygon::star(
                8,
                1.0,
                0.68,
                CornerRounding::new(0.26, 0.60),
                CornerRounding::new(0.16, 0.52),
            )
            .sample_dense(20),
        ),
        M3eShapeKind::SoftBurst => resample_uniform(
            &RoundedPolygon::star(
                10,
                1.0,
                0.74,
                CornerRounding::new(0.18, 0.58),
                CornerRounding::new(0.14, 0.52),
            )
            .sample_dense(20),
        ),
        M3eShapeKind::Sunny => resample_uniform(
            &RoundedPolygon::star(
                8,
                1.0,
                0.70,
                CornerRounding::new(0.14, 0.35),
                CornerRounding::new(0.12, 0.35),
            )
            .sample_dense(18),
        ),
        M3eShapeKind::Pentagon => resample_uniform(
            &RoundedPolygon::regular(5, 1.0, CornerRounding::new(0.32, 0.45), -FRAC_PI_2)
                .sample_dense(20),
        ),
        M3eShapeKind::Hexagon => resample_uniform(
            &RoundedPolygon::regular(6, 1.0, CornerRounding::new(0.28, 0.45), -FRAC_PI_2)
                .sample_dense(20),
        ),
        M3eShapeKind::Pill => resample_uniform(
            &RoundedPolygon::from_vertices(
                &[[-1.0, -0.58], [1.0, -0.58], [1.0, 0.58], [-1.0, 0.58]],
                &[CornerRounding::new(0.58, 0.0); 4],
            )
            .sample_dense(24),
        ),
        M3eShapeKind::Oval => resample_uniform(&sample_oval(1.0, 0.72)),
        M3eShapeKind::Arch => resample_uniform(
            &RoundedPolygon::from_vertices(
                &[[-0.82, -0.96], [0.82, -0.96], [0.82, 0.80], [-0.82, 0.80]],
                &[
                    CornerRounding::new(0.82, 0.0),
                    CornerRounding::new(0.82, 0.0),
                    CornerRounding::new(0.24, 0.35),
                    CornerRounding::new(0.24, 0.35),
                ],
            )
            .sample_dense(24),
        ),
        M3eShapeKind::Flower => resample_uniform(
            &RoundedPolygon::star(
                6,
                1.0,
                0.64,
                CornerRounding::new(0.34, 0.62),
                CornerRounding::new(0.16, 0.48),
            )
            .sample_dense(22),
        ),
        M3eShapeKind::ClamShell => resample_uniform(&sample_polar(|phi| {
            0.80 - 0.14 * (2.0 * phi).cos() + 0.06 * (4.0 * phi).cos() + 0.03 * (6.0 * phi).cos()
        })),
        M3eShapeKind::Slanted => resample_uniform(
            &RoundedPolygon::from_vertices(
                &[[-0.74, -0.78], [1.02, -0.78], [0.74, 0.78], [-1.02, 0.78]],
                &[CornerRounding::new(0.24, 0.50); 4],
            )
            .sample_dense(20),
        ),
        M3eShapeKind::Gem => resample_uniform(
            &RoundedPolygon::from_vertices(
                &scale_xy(
                    &RoundedPolygon::regular(6, 1.0, CornerRounding::UNROUNDED, -FRAC_PI_2)
                        .vertices,
                    0.86,
                    1.0,
                ),
                &[CornerRounding::new(0.18, 0.45); 6],
            )
            .sample_dense(20),
        ),
        M3eShapeKind::Diamond => resample_uniform(
            &RoundedPolygon::from_vertices(
                &[[0.0, -1.0], [0.82, 0.0], [0.0, 1.0], [-0.82, 0.0]],
                &[CornerRounding::new(0.22, 0.50); 4],
            )
            .sample_dense(20),
        ),
        M3eShapeKind::Puffy => resample_uniform(
            &RoundedPolygon::star(
                4,
                1.0,
                0.72,
                CornerRounding::new(0.38, 0.72),
                CornerRounding::new(0.26, 0.68),
            )
            .sample_dense(24),
        ),
        M3eShapeKind::VerySunny => resample_uniform(
            &RoundedPolygon::star(
                12,
                1.0,
                0.70,
                CornerRounding::new(0.10, 0.35),
                CornerRounding::new(0.09, 0.35),
            )
            .sample_dense(16),
        ),
        M3eShapeKind::Square => resample_uniform(
            &RoundedPolygon::regular(
                4,
                1.0,
                CornerRounding::new(0.18, 0.35),
                -FRAC_PI_2 + FRAC_PI_4,
            )
            .sample_dense(20),
        ),
        M3eShapeKind::Fan => resample_uniform(
            &RoundedPolygon::from_vertices(
                &[
                    [0.0, -0.96],
                    [0.54, -0.82],
                    [0.92, -0.42],
                    [0.96, 0.08],
                    [0.30, 0.42],
                    [0.0, 0.30],
                    [-0.30, 0.42],
                    [-0.96, 0.08],
                    [-0.92, -0.42],
                    [-0.54, -0.82],
                ],
                &[
                    CornerRounding::new(0.32, 0.55),
                    CornerRounding::new(0.32, 0.55),
                    CornerRounding::new(0.32, 0.55),
                    CornerRounding::new(0.22, 0.45),
                    CornerRounding::new(0.18, 0.40),
                    CornerRounding::new(0.22, 0.45),
                    CornerRounding::new(0.18, 0.40),
                    CornerRounding::new(0.22, 0.45),
                    CornerRounding::new(0.32, 0.55),
                    CornerRounding::new(0.32, 0.55),
                ],
            )
            .sample_dense(18),
        ),
        M3eShapeKind::Arrow => resample_uniform(
            &RoundedPolygon::from_vertices(
                &[
                    [0.0, -1.0],
                    [0.90, -0.04],
                    [0.42, -0.04],
                    [0.42, 0.94],
                    [-0.42, 0.94],
                    [-0.42, -0.04],
                    [-0.90, -0.04],
                ],
                &[
                    CornerRounding::new(0.16, 0.40),
                    CornerRounding::new(0.14, 0.40),
                    CornerRounding::new(0.12, 0.40),
                    CornerRounding::new(0.16, 0.40),
                    CornerRounding::new(0.16, 0.40),
                    CornerRounding::new(0.12, 0.40),
                    CornerRounding::new(0.14, 0.40),
                ],
            )
            .sample_dense(20),
        ),
        M3eShapeKind::SemiCircle => resample_uniform(
            &RoundedPolygon::from_vertices(
                &[
                    [-0.96, 0.46],
                    [-0.96, -0.14],
                    [-0.60, -0.80],
                    [0.0, -1.0],
                    [0.60, -0.80],
                    [0.96, -0.14],
                    [0.96, 0.46],
                ],
                &[
                    CornerRounding::new(0.20, 0.35),
                    CornerRounding::new(0.38, 0.55),
                    CornerRounding::new(0.42, 0.60),
                    CornerRounding::new(0.42, 0.60),
                    CornerRounding::new(0.42, 0.60),
                    CornerRounding::new(0.38, 0.55),
                    CornerRounding::new(0.20, 0.35),
                ],
            )
            .sample_dense(20),
        ),
        M3eShapeKind::Triangle => resample_uniform(
            &RoundedPolygon::regular(3, 1.0, CornerRounding::new(0.24, 0.45), -FRAC_PI_2)
                .sample_dense(24),
        ),
        M3eShapeKind::Cookie6Sided => resample_uniform(
            &RoundedPolygon::star(
                6,
                1.0,
                0.80,
                CornerRounding::new(0.26, 0.65),
                CornerRounding::new(0.22, 0.60),
            )
            .sample_dense(22),
        ),
        M3eShapeKind::Ghostish => resample_uniform(
            &RoundedPolygon::from_vertices(
                &[
                    [-0.86, 0.0],
                    [-0.82, -0.55],
                    [-0.45, -0.92],
                    [0.0, -1.0],
                    [0.45, -0.92],
                    [0.82, -0.55],
                    [0.86, 0.0],
                    [0.86, 0.84],
                    [0.54, 0.62],
                    [0.22, 0.88],
                    [0.0, 0.62],
                    [-0.22, 0.88],
                    [-0.54, 0.62],
                    [-0.86, 0.84],
                ],
                &[
                    CornerRounding::new(0.28, 0.45),
                    CornerRounding::new(0.32, 0.50),
                    CornerRounding::new(0.34, 0.55),
                    CornerRounding::new(0.34, 0.55),
                    CornerRounding::new(0.34, 0.55),
                    CornerRounding::new(0.32, 0.50),
                    CornerRounding::new(0.28, 0.45),
                    CornerRounding::new(0.15, 0.45),
                    CornerRounding::new(0.15, 0.45),
                    CornerRounding::new(0.15, 0.45),
                    CornerRounding::new(0.15, 0.45),
                    CornerRounding::new(0.15, 0.45),
                    CornerRounding::new(0.15, 0.45),
                    CornerRounding::new(0.15, 0.45),
                ],
            )
            .sample_dense(16),
        ),
        M3eShapeKind::Burst => resample_uniform(
            &RoundedPolygon::star(
                14,
                1.0,
                0.64,
                CornerRounding::new(0.08, 0.30),
                CornerRounding::new(0.08, 0.30),
            )
            .sample_dense(14),
        ),
        M3eShapeKind::Boom => resample_uniform(&build_irregular_boom(false)),
        M3eShapeKind::SoftBoom => resample_uniform(&build_irregular_boom(true)),
        M3eShapeKind::PuffyDiamond => resample_uniform(
            &RoundedPolygon::from_vertices(
                &[
                    [0.0, -1.0],
                    [0.62, -0.58],
                    [1.0, 0.0],
                    [0.62, 0.58],
                    [0.0, 1.0],
                    [-0.62, 0.58],
                    [-1.0, 0.0],
                    [-0.62, -0.58],
                ],
                &[CornerRounding::new(0.34, 0.70); 8],
            )
            .sample_dense(24),
        ),
        M3eShapeKind::PixelCircle => resample_uniform(&build_pixel_circle()),
        M3eShapeKind::PixelTriangle => resample_uniform(&build_pixel_triangle()),
        M3eShapeKind::Bun => resample_uniform(
            &RoundedPolygon::from_vertices(
                &[
                    [-0.78, -0.84],
                    [0.78, -0.84],
                    [0.96, -0.44],
                    [0.64, 0.0],
                    [0.96, 0.44],
                    [0.78, 0.84],
                    [-0.78, 0.84],
                    [-0.96, 0.44],
                    [-0.64, 0.0],
                    [-0.96, -0.44],
                ],
                &[
                    CornerRounding::new(0.28, 0.50),
                    CornerRounding::new(0.28, 0.50),
                    CornerRounding::new(0.28, 0.50),
                    CornerRounding::new(0.16, 0.45),
                    CornerRounding::new(0.28, 0.50),
                    CornerRounding::new(0.28, 0.50),
                    CornerRounding::new(0.28, 0.50),
                    CornerRounding::new(0.28, 0.50),
                    CornerRounding::new(0.16, 0.45),
                    CornerRounding::new(0.28, 0.50),
                ],
            )
            .sample_dense(18),
        ),
        M3eShapeKind::Heart => resample_uniform(
            &RoundedPolygon::from_vertices(
                &[
                    [0.0, -0.46],
                    [0.36, -0.86],
                    [0.82, -0.82],
                    [0.98, -0.34],
                    [0.76, 0.24],
                    [0.0, 0.94],
                    [-0.76, 0.24],
                    [-0.98, -0.34],
                    [-0.82, -0.82],
                    [-0.36, -0.86],
                ],
                &[
                    CornerRounding::new(0.18, 0.50),
                    CornerRounding::new(0.36, 0.60),
                    CornerRounding::new(0.36, 0.60),
                    CornerRounding::new(0.36, 0.60),
                    CornerRounding::new(0.28, 0.55),
                    CornerRounding::new(0.18, 0.45),
                    CornerRounding::new(0.28, 0.55),
                    CornerRounding::new(0.36, 0.60),
                    CornerRounding::new(0.36, 0.60),
                    CornerRounding::new(0.36, 0.60),
                ],
            )
            .sample_dense(18),
        ),
    }
}

fn build_irregular_boom(soft: bool) -> Vec<[f32; 2]> {
    let n = if soft { 9usize } else { 10usize };
    let step = TAU / n as f32;
    let mut vertices = Vec::with_capacity(n * 2);
    let mut rounding = Vec::with_capacity(n * 2);
    let out_r = if soft {
        CornerRounding::new(0.18, 0.50)
    } else {
        CornerRounding::new(0.10, 0.30)
    };
    let in_r = if soft {
        CornerRounding::new(0.16, 0.45)
    } else {
        CornerRounding::new(0.09, 0.30)
    };
    for k in 0..n {
        let wave = ((k as f32) * 1.73).sin();
        let outer_rad = if soft {
            0.92 + 0.08 * wave
        } else {
            0.88 + 0.14 * wave
        };
        let inner_rad = if soft {
            0.70 + 0.04 * ((k as f32) * 2.1).cos()
        } else {
            0.60 + 0.06 * ((k as f32) * 2.1).cos()
        };
        let a_out = -FRAC_PI_2 + k as f32 * step;
        vertices.push([outer_rad * a_out.cos(), outer_rad * a_out.sin()]);
        rounding.push(out_r);

        let a_in = -FRAC_PI_2 + (k as f32 + 0.5) * step;
        vertices.push([inner_rad * a_in.cos(), inner_rad * a_in.sin()]);
        rounding.push(in_r);
    }
    RoundedPolygon::from_vertices(&vertices, &rounding).sample_dense(16)
}

fn build_pixel_circle() -> Vec<[f32; 2]> {
    let pts = [
        [-0.35, -0.95],
        [0.35, -0.95],
        [0.35, -0.75],
        [0.75, -0.75],
        [0.75, -0.35],
        [0.95, -0.35],
        [0.95, 0.35],
        [0.75, 0.35],
        [0.75, 0.75],
        [0.35, 0.75],
        [0.35, 0.95],
        [-0.35, 0.95],
        [-0.35, 0.75],
        [-0.75, 0.75],
        [-0.75, 0.35],
        [-0.95, 0.35],
        [-0.95, -0.35],
        [-0.75, -0.35],
        [-0.75, -0.75],
        [-0.35, -0.75],
    ];
    RoundedPolygon::from_vertices(&pts, &[CornerRounding::new(0.06, 0.25); 20]).sample_dense(14)
}

fn build_pixel_triangle() -> Vec<[f32; 2]> {
    let pts = [
        [-0.22, -0.92],
        [0.22, -0.92],
        [0.22, -0.46],
        [0.52, -0.46],
        [0.52, 0.02],
        [0.80, 0.02],
        [0.80, 0.48],
        [0.96, 0.48],
        [0.96, 0.86],
        [-0.96, 0.86],
        [-0.96, 0.48],
        [-0.80, 0.48],
        [-0.80, 0.02],
        [-0.52, 0.02],
        [-0.52, -0.46],
        [-0.22, -0.46],
    ];
    RoundedPolygon::from_vertices(&pts, &[CornerRounding::new(0.05, 0.25); 16]).sample_dense(14)
}

fn scale_xy(pts: &[[f32; 2]], sx: f32, sy: f32) -> Vec<[f32; 2]> {
    pts.iter().map(|&[x, y]| [x * sx, y * sy]).collect()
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

/// Normalizes a dense closed clockwise loop to unit max radius and resamples into
/// exactly `SHAPE_POINTS` arc-length-uniform vertices preserving `raw[0]` (12 o'clock anchor).
fn resample_uniform_pass(raw: &[[f32; 2]]) -> ([f32; 2], ShapePolygon) {
    let n = raw.len();
    let mut cum = Vec::with_capacity(n + 1);
    cum.push(0.0_f32);
    let mut total = 0.0_f32;
    for i in 0..n {
        let a = raw[i];
        let b = raw[(i + 1) % n];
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
    ([cx, cy], ShapePolygon { points })
}

fn resample_uniform(raw: &[[f32; 2]]) -> ShapePolygon {
    let ([cx, cy], first) = resample_uniform_pass(raw);
    if cx.abs() <= 1e-4 && cy.abs() <= 1e-4 {
        return first;
    }
    // Re-anchor 12 o'clock (`index 0` at `-PI/2`) around the true centroid so asymmetric
    // shapes (`Triangle`, `Fan`, `Boom`, `SemiCircle`, `Ghostish`) stay phase-aligned.
    let mut shifted: Vec<[f32; 2]> = raw.iter().map(|&[x, y]| [x - cx, y - cy]).collect();
    reindex_to_top(&mut shifted);
    resample_uniform_pass(&shifted).1
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::m3e::color::{DEFAULT_M3E_SEED, M3eColorScheme, M3eContrast, generate_palette};

    #[test]
    fn all_37_shapes_have_160_finite_points_unit_radius_cw_winding_and_top_phase() {
        const { assert!(SHAPE_POINTS >= 160) };
        const { assert!(SHAPE_POINTS == 160) };
        const { assert!(M3eShapeKind::ALL.len() == 37) };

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
                let is_center_fan = mesh.vertices.len() == 2 * SHAPE_POINTS + 1;
                assert!(
                    mesh.vertices.len() == 2 * SHAPE_POINTS || is_center_fan,
                    "unexpected vertex count {}",
                    mesh.vertices.len()
                );
                let expected_indices = if is_center_fan {
                    3 * SHAPE_POINTS * 3
                } else {
                    (3 * SHAPE_POINTS - 2) * 3
                };
                assert_eq!(mesh.indices.len(), expected_indices);
                for v in &mesh.vertices[SHAPE_POINTS..2 * SHAPE_POINTS] {
                    assert_eq!(v.color, Color32::TRANSPARENT);
                }
                if mesh.texture_id == tex_id {
                    textured_found = true;
                    for (i, v) in mesh.vertices.iter().enumerate() {
                        assert!((0.0..=1.0).contains(&v.uv.x));
                        assert!((0.0..=1.0).contains(&v.uv.y));
                        if i < SHAPE_POINTS || i == 2 * SHAPE_POINTS {
                            assert_eq!(v.color, Color32::WHITE);
                        }
                    }
                    for i in 0..SHAPE_POINTS {
                        let inner = mesh.vertices[i];
                        let outer = mesh.vertices[SHAPE_POINTS + i];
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
        assert!(mesh_count >= 3, "expected >= 3 backdrop meshes, got {mesh_count}");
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
    fn ear_clipping_triangulates_concave_shapes_without_folding() {
        for kind in [
            M3eShapeKind::Heart,
            M3eShapeKind::Arrow,
            M3eShapeKind::Ghostish,
            M3eShapeKind::Bun,
            M3eShapeKind::Fan,
        ] {
            let poly = kind.polygon();
            let pts: Vec<Pos2> = poly.points.iter().map(|&[x, y]| pos2(x, y)).collect();
            let tris = ear_clip_triangulate(&pts);
            assert_eq!(tris.len(), SHAPE_POINTS - 2, "{kind:?} triangle count mismatch");
            let mut sum_area = 0.0_f32;
            for [ia, ib, ic] in tris {
                let a = pts[ia as usize];
                let b = pts[ib as usize];
                let c = pts[ic as usize];
                let tri_area = 0.5 * cross2d(a, b, c);
                assert!(
                    tri_area >= -1e-5,
                    "{kind:?} ear-clipping folded triangle ({ia},{ib},{ic}) area={tri_area}"
                );
                sum_area += tri_area;
            }
            let expected = poly.signed_area();
            assert!(
                (sum_area - expected).abs() < 1e-3,
                "{kind:?} triangulated area {sum_area} != polygon area {expected}"
            );
        }
    }

    #[test]
    fn backdrop_composition_enforces_minimal_spacing_and_expressive_one_plus_one_equals_three() {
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
                    if preset != M3eBackdropPreset::Minimal {
                        assert!(
                            placed.len() >= 4,
                            "Expressive preset {preset:?} must emit overlapping 1+1=3 clusters"
                        );
                        let has_overlap = (0..placed.len()).any(|i| {
                            ((i + 1)..placed.len()).any(|j| {
                                placed[i].center.distance(placed[j].center)
                                    < placed[i].radius + placed[j].radius
                            })
                        });
                        assert!(
                            has_overlap,
                            "Expressive preset {preset:?} seed={seed} should include 1+1=3 overlapping pairs"
                        );
                    }
                    let min_dim = vp.width().min(vp.height());
                    for i in 0..placed.len() {
                        assert!(
                            placed[i].radius >= min_dim * 0.15,
                            "Small decorative stamps must be excluded from backdrop ({preset:?}: r={})",
                            placed[i].radius
                        );
                        assert!(placed[i].radius.is_finite() && placed[i].radius > 0.0);
                        if preset == M3eBackdropPreset::Minimal {
                            for j in (i + 1)..placed.len() {
                                let dist = placed[i].center.distance(placed[j].center);
                                let min_req =
                                    placed[i].radius + placed[j].radius + BACKDROP_MIN_GAP_PX;
                                assert!(
                                    dist >= min_req,
                                    "Overlap in Minimal seed={seed} vp={:?}: shape {i} & {j} dist={dist:.2} < min_req={min_req:.2}",
                                    vp.size()
                                );
                            }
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

    #[test]
    fn rounded_polygon_to_cubics_has_closed_c0_continuity_and_smooth_curvature() {
        let poly = RoundedPolygon::star(
            7,
            1.0,
            0.72,
            CornerRounding::new(0.22, 0.55),
            CornerRounding::new(0.16, 0.50),
        );
        let cubics = poly.to_cubics();
        assert!(cubics.len() >= 14);
        for i in 0..cubics.len() {
            let curr = cubics[i];
            let next = cubics[(i + 1) % cubics.len()];
            for p in [curr.p0, curr.p1, curr.p2, curr.p3] {
                assert!(p[0].is_finite() && p[1].is_finite());
            }
            let gap = (curr.p3[0] - next.p0[0]).hypot(curr.p3[1] - next.p0[1]);
            assert!(
                gap <= 1e-4,
                "cubic {i} -> {} C^0 discontinuity gap={gap}",
                (i + 1) % cubics.len()
            );
        }

        // Verify CornerRounding yields smooth interior curvature (no sharp vertex at corner tip).
        let sq = RoundedPolygon::regular(4, 1.0, CornerRounding::new(0.35, 0.65), -FRAC_PI_2);
        let dense = sq.sample_dense(16);
        let mut max_turn_cos = 1.0_f32;
        for i in 0..dense.len() {
            let a = dense[i];
            let b = dense[(i + 1) % dense.len()];
            let c = dense[(i + 2) % dense.len()];
            let v0 = [b[0] - a[0], b[1] - a[1]];
            let v1 = [c[0] - b[0], c[1] - b[1]];
            let l0 = v0[0].hypot(v0[1]);
            let l1 = v1[0].hypot(v1[1]);
            if l0 > 1e-5 && l1 > 1e-5 {
                let cos_t = (v0[0] * v1[0] + v0[1] * v1[1]) / (l0 * l1);
                max_turn_cos = max_turn_cos.min(cos_t);
            }
        }
        assert!(
            max_turn_cos > 0.90,
            "expected smooth CornerRounding curvature, min step cos={max_turn_cos:.4}"
        );
    }

    #[test]
    fn hover_morph_tile_uses_rect_shape_at_rest_and_squircle_to_circle_without_meshes() {
        let ctx = egui::Context::default();
        let palette = generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let rect = Rect::from_min_size(pos2(16.0, 16.0), Vec2::splat(128.0));
        let tex_rest = TextureId::Managed(11);
        let tex_mid = TextureId::Managed(22);
        let tex_circle = TextureId::Managed(33);
        let fallback = palette.surface_container_high;

        let out_fast = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                paint_hover_morph_tile(
                    ui.painter(),
                    rect,
                    M3eShapeKind::Squircle,
                    M3eShapeKind::Cookie9,
                    0.0,
                    Some(tex_rest),
                    fallback,
                    &palette,
                );
                paint_hover_morph_tile(
                    ui.painter(),
                    rect,
                    M3eShapeKind::Squircle,
                    M3eShapeKind::Arch,
                    0.0,
                    None,
                    fallback,
                    &palette,
                );
                paint_hover_morph_tile(
                    ui.painter(),
                    rect,
                    M3eShapeKind::Squircle,
                    M3eShapeKind::Circle,
                    0.5,
                    Some(tex_mid),
                    fallback,
                    &palette,
                );
                paint_hover_morph_tile(
                    ui.painter(),
                    rect,
                    M3eShapeKind::Squircle,
                    M3eShapeKind::Circle,
                    1.0,
                    Some(tex_circle),
                    fallback,
                    &palette,
                );
            });
        });

        let mut mesh_count = 0usize;
        let mut rest_r = None;
        let mut circle_r = None;
        let mut mid_found = false;
        let mut fallback_found = false;
        let expected_uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        for clipped in &out_fast.shapes {
            match &clipped.shape {
                Shape::Mesh(_) => mesh_count += 1,
                Shape::Rect(rs) => {
                    if let Some(brush) = &rs.brush {
                        assert_eq!(brush.uv, expected_uv);
                        if brush.fill_texture_id == tex_rest {
                            rest_r = Some(rs.corner_radius.nw);
                        } else if brush.fill_texture_id == tex_mid {
                            mid_found = true;
                        } else if brush.fill_texture_id == tex_circle {
                            circle_r = Some(rs.corner_radius.nw);
                        }
                    } else if rs.fill == fallback {
                        fallback_found = true;
                    }
                }
                _ => {}
            }
        }
        assert_eq!(mesh_count, 0, "resting and Squircle->Circle tiles must emit zero Shape::Mesh");
        assert!(mid_found && fallback_found);
        assert!(circle_r.unwrap() > rest_r.unwrap());

        // Expressive target morph (t > 0.01) still uses the M3E morphed polygon mesh.
        let tex_expr = TextureId::Managed(44);
        let out_expr = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                paint_hover_morph_tile(
                    ui.painter(),
                    rect,
                    M3eShapeKind::Squircle,
                    M3eShapeKind::Cookie9,
                    0.5,
                    Some(tex_expr),
                    fallback,
                    &palette,
                );
            });
        });
        assert!(
            out_expr
                .shapes
                .iter()
                .any(|c| matches!(&c.shape, Shape::Mesh(m) if m.texture_id == tex_expr)),
            "active morph into expressive shape must still emit Shape::Mesh"
        );
    }

    #[test]
    fn static_and_clipped_triangulation_caches_avoid_redundant_ear_clipping() {
        let ctx = egui::Context::default();
        let palette = generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let viewport = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 800.0));
        let card_rect = Rect::from_min_size(pos2(40.0, 40.0), vec2(320.0, 180.0));
        let card_r = CornerRadius::same(28);
        let shape_rect = Rect::from_center_size(pos2(340.0, 200.0), Vec2::splat(110.0));

        // Prime static cache & clipped LRU cache on frame 1.
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                paint_m3e_backdrop(
                    ui.painter(),
                    viewport,
                    &palette,
                    M3eBackdropPreset::Editorial,
                    M3eBackdropDashMode::OuterHalo,
                    7,
                );
                paint_filled_shape(ui.painter(), shape_rect, M3eShapeKind::Heart, palette.primary);
                paint_rounded_clipped_shape_rotated(
                    ui.painter(),
                    shape_rect,
                    M3eShapeKind::Cookie9,
                    0.35,
                    card_rect,
                    card_r,
                    palette.secondary,
                );
                paint_rounded_clipped_shape_rotated(
                    ui.painter(),
                    shape_rect,
                    M3eShapeKind::Heart,
                    0.20,
                    card_rect,
                    card_r,
                    palette.tertiary,
                );
                paint_morphed_artwork(
                    ui.painter(),
                    shape_rect,
                    M3eShapeKind::Cookie9.polygon(),
                    None,
                    palette.primary,
                    Color32::WHITE,
                );
            });
        });

        // Steady frame 2 (including scrolled card_rect.min offset!) must hit caches with ZERO ear_clip calls.
        reset_ear_clip_call_count();
        let scrolled_card = card_rect.translate(vec2(0.0, -45.0));
        let scrolled_shape = shape_rect.translate(vec2(0.0, -45.0));
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                paint_m3e_backdrop(
                    ui.painter(),
                    viewport,
                    &palette,
                    M3eBackdropPreset::Editorial,
                    M3eBackdropDashMode::OuterHalo,
                    7,
                );
                paint_filled_shape(ui.painter(), scrolled_shape, M3eShapeKind::Heart, palette.primary);
                paint_rounded_clipped_shape_rotated(
                    ui.painter(),
                    scrolled_shape,
                    M3eShapeKind::Cookie9,
                    0.35,
                    scrolled_card,
                    card_r,
                    palette.secondary,
                );
                paint_rounded_clipped_shape_rotated(
                    ui.painter(),
                    scrolled_shape,
                    M3eShapeKind::Heart,
                    0.20,
                    scrolled_card,
                    card_r,
                    palette.tertiary,
                );
                paint_morphed_artwork(
                    ui.painter(),
                    scrolled_shape,
                    M3eShapeKind::Cookie9.polygon(),
                    None,
                    palette.primary,
                    Color32::WHITE,
                );
            });
        });
        assert_eq!(
            ear_clip_call_count(),
            0,
            "steady/scrolled frames must emit zero redundant ear_clip_triangulate calls"
        );
    }

    #[test]
    fn anticipation_then_morph_winds_up_rotation_before_morphing_and_gates_calm_playing_repaint() {
        let mut disc = ExpressiveDiscMotion::default();
        // Initial frame while playing snaps to Cookie9 and settles cleanly.
        let (_, init_kind, init_moving) =
            disc.step(true, Some(101), false, M3eMotionPreset::Expressive, 0.016);
        assert_eq!(init_kind, M3eShapeKind::Cookie9);
        assert!(!init_moving, "settled calm playing must not trigger high-freq repaint");

        let rot_before = disc.total_rotation_rad();
        let (_, calm_kind, calm_moving) =
            disc.step(true, Some(101), false, M3eMotionPreset::Expressive, 0.016);
        assert_eq!(calm_kind, M3eShapeKind::Cookie9);
        assert!(!calm_moving, "calm rotation relies on shell 30 FPS cadence, not 144Hz");
        assert!(disc.total_rotation_rad() > rot_before);

        // Trigger track change -> Phase 1 windup starts BEFORE shape morph fires!
        let rot_pre_windup = disc.total_rotation_rad();
        let (_, windup_kind, windup_moving) =
            disc.step(true, Some(202), false, M3eMotionPreset::Expressive, 0.05);
        assert!(windup_moving, "windup/burst must trigger high-freq repaint");
        assert!(disc.burst_active && disc.windup_active);
        assert_eq!(
            windup_kind,
            M3eShapeKind::Cookie9,
            "Phase 1 windup must accelerate rotation BEFORE switching morph target"
        );
        assert_eq!(disc.morph_spring.value, 1.0);
        assert!(disc.total_rotation_rad() > rot_pre_windup + 0.01);

        // Advance past 0.21s peak velocity -> Phase 2 morph fires into SoftBurst.
        let mut fired_kind = windup_kind;
        for _ in 0..5 {
            let (_, k, m) = disc.step(true, Some(202), false, M3eMotionPreset::Expressive, 0.05);
            fired_kind = k;
            assert!(m);
        }
        assert_eq!(fired_kind, M3eShapeKind::SoftBurst);
        assert!(!disc.windup_active);
    }

    #[test]
    fn phase_align_polygon_prevents_twist_across_lobe_counts() {
        let a = M3eShapeKind::Cookie6Sided.polygon();
        let b_rotated = rotate_polygon(M3eShapeKind::Cookie9.polygon(), 0.48);
        let aligned = phase_align_polygon(a, &b_rotated);
        let dist_raw: f32 = a
            .points
            .iter()
            .zip(b_rotated.points.iter())
            .map(|(p, q)| (p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2))
            .sum();
        let dist_aligned: f32 = a
            .points
            .iter()
            .zip(aligned.points.iter())
            .map(|(p, q)| (p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2))
            .sum();
        assert!(dist_aligned <= dist_raw);
        let mid = morph_shapes(a, &b_rotated, 0.5);
        assert!(mid.signed_area() > 1.0);
    }

    #[test]
    fn night_emblem_uses_triangulated_star_mesh_without_concave_convex_polygon() {
        let ctx = egui::Context::default();
        let palette = generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let out = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                paint_time_of_day_emblem(
                    ui.painter(),
                    pos2(100.0, 100.0),
                    20.0,
                    22,
                    palette.primary,
                    palette.on_primary,
                );
            });
        });
        let has_star_mesh = out.shapes.iter().any(|c| match &c.shape {
            Shape::Mesh(m) => m.vertices.len() == 9 && m.indices.len() == 24,
            _ => false,
        });
        assert!(has_star_mesh, "night sparkle must render as 9-vertex triangulated Mesh");
        let has_concave_path_8 = out.shapes.iter().any(|c| match &c.shape {
            Shape::Path(p) => p.points.len() == 8 && p.fill != Color32::TRANSPARENT,
            _ => false,
        });
        assert!(!has_concave_path_8, "must never pass 8-vertex concave star to convex_polygon");
    }

    #[test]
    fn sculpted_playbar_contour_has_over_160_points_and_raised_center_crest() {
        let bounds = Rect::from_min_size(pos2(70.0, 696.0), vec2(1140.0, 90.0));
        let pts = build_sculpted_playbar_contour(bounds, EXPRESSIVE_PLAYBAR_CREST_H);
        assert!(pts.len() >= 160, "expected >=160 sculpted contour points, got {}", pts.len());
        let min_y = pts.iter().map(|p| p.y).fold(f32::INFINITY, f32::min);
        assert!((min_y - bounds.top()).abs() < 0.5, "center crest must rise to bounds.top()");
        let wing_pt = pts.iter().find(|p| (p.x - (bounds.left() + 120.0)).abs() < 20.0).unwrap();
        assert!(
            wing_pt.y >= bounds.top() + EXPRESSIVE_PLAYBAR_CREST_H - 0.5,
            "left wing must sit below raised center crest"
        );
    }
}
