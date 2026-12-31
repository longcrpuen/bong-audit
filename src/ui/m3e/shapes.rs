//! Curated Android 16 Material 3 Expressive (M3E) 240-point resampled shape engine (Wave UI-1d..2c).
//!
//! Every shape is precomputed once into a static 240-point unit polygon with:
//! - Circular corner rounding where specified by MaterialShapes
//! - Consistent clockwise screen-space winding (`signed_area > 0`)
//! - Aligned 12 o'clock starting phase (`index 0` at `-PI / 2`)
//! - Uniform arc-length vertex spacing for twist-free morphing with zero per-frame allocations

use std::cell::RefCell;
use std::collections::HashMap;
use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI, TAU};
use std::sync::OnceLock;

#[cfg(test)]
use bong::config::M3eBackdropPreset;
use bong::config::M3eMotionPreset;
use egui::epaint::{Vertex, WHITE_UV};
use egui::{Color32, CornerRadius, Mesh, Painter, Pos2, Rect, Shape, Stroke, TextureId, Vec2, pos2, vec2};

use crate::ui::artwork::{oklch_to_color, rgb_to_oklch};
use crate::ui::color::{mix_rgb, unorm_tint};
use crate::ui::m3e::color::{M3ePalette, tone_to_oklch_l};
use crate::ui::m3e::motion::{LOADING_MORPH, Spring1D, SpringSpec, eval_cubic_bezier};

/// Fixed vertex count, divisible by the lobe counts of Boom, SoftBoom, Burst, and Flower.
pub const SHAPE_POINTS: usize = 240;
const TINY_SHAPE_POINTS: usize = SHAPE_POINTS / 2;

#[cfg(test)]
thread_local! {
    static EAR_CLIP_CALL_COUNT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn ear_clip_call_count() -> usize {
    EAR_CLIP_CALL_COUNT.with(std::cell::Cell::get)
}

#[cfg(test)]
pub(crate) fn reset_ear_clip_call_count() {
    EAR_CLIP_CALL_COUNT.with(|c| c.set(0));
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
        }

        // Clamp round cuts first so corners stay round, then allocate remaining edge budget to smoothing.
        let mut req_round_cut = vec![0.0_f32; n];
        for i in 0..n {
            let round = self.rounding.get(i).copied().unwrap_or(CornerRounding::UNROUNDED);
            let r = round.radius.max(0.0);
            if r > 1e-5 && alpha[i].sin() > 1e-4 && alpha[i].cos() > 1e-4 {
                req_round_cut[i] = r / alpha[i].tan();
            }
        }
        let mut allowed_round = req_round_cut.clone();
        for e in 0..n {
            let j = (e + 1) % n;
            let sum = req_round_cut[e] + req_round_cut[j];
            let budget = edge_len[e] * 0.999;
            if sum > budget && sum > 1e-6 {
                let scale = budget / sum;
                allowed_round[e] = allowed_round[e].min(req_round_cut[e] * scale);
                allowed_round[j] = allowed_round[j].min(req_round_cut[j] * scale);
            }
        }

        let mut allowed_cut = vec![0.0_f32; n];
        for i in 0..n {
            let s = self
                .rounding
                .get(i)
                .copied()
                .unwrap_or(CornerRounding::UNROUNDED)
                .smoothing
                .clamp(0.0, 1.0);
            allowed_cut[i] = allowed_round[i] * (1.0 + s);
        }
        for e in 0..n {
            let j = (e + 1) % n;
            let budget = edge_len[e] * 0.999;
            let sum = allowed_cut[e] + allowed_cut[j];
            if sum > budget && sum > 1e-6 {
                let round_sum = allowed_round[e] + allowed_round[j];
                let rem_budget = (budget - round_sum).max(0.0);
                let smooth_sum = (sum - round_sum).max(1e-6);
                let s_scale = (rem_budget / smooth_sum).clamp(0.0, 1.0);
                allowed_cut[e] =
                    allowed_cut[e].min(allowed_round[e] + (allowed_cut[e] - allowed_round[e]) * s_scale);
                allowed_cut[j] =
                    allowed_cut[j].min(allowed_round[j] + (allowed_cut[j] - allowed_round[j]) * s_scale);
            }
        }

        let mut corner_start = vec![[0.0_f32; 2]; n];
        let mut corner_end = vec![[0.0_f32; 2]; n];
        let mut corner_cubics: Vec<Vec<CubicBezier>> = vec![Vec::new(); n];

        for i in 0..n {
            let p = self.vertices[i];
            let cut_round = allowed_round[i];
            let cut_total = allowed_cut[i];
            if cut_total <= 1e-5 || cut_round <= 1e-5 {
                corner_start[i] = p;
                corner_end[i] = p;
                continue;
            }
            let s = ((cut_total / cut_round) - 1.0).clamp(0.0, 1.0);
            let start_pt = add(p, mul(d1[i], cut_total));
            let end_pt = add(p, mul(d2[i], cut_total));
            corner_start[i] = start_pt;
            corner_end[i] = end_pt;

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

                let dist2 = |pa: [f32; 2], pb: [f32; 2]| (pb[0] - pa[0]).hypot(pb[1] - pa[1]);
                let sin_delta = delta.abs().sin().max(1e-4);

                let q1 = intersect_lines(start_pt, mul(d1[i], -1.0), a1, mul(tan_a1, -1.0));
                let l2_in = dist2(a1, q1);
                let base_in = dist2(start_pt, q1);
                let l1_in = (1.5 * l2_in * l2_in / (radius_eff * sin_delta)).min(base_in);
                let p1_in = if base_in > 1e-5 {
                    add(q1, mul(d1[i], l1_in))
                } else {
                    lerp(start_pt, q1, 0.60)
                };
                corner_cubics[i].push(CubicBezier {
                    p0: start_pt,
                    p1: p1_in,
                    p2: q1,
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
                let l2_out = dist2(a2, q2);
                let base_out = dist2(end_pt, q2);
                let l1_out = (1.5 * l2_out * l2_out / (radius_eff * sin_delta)).min(base_out);
                let p2_out = if base_out > 1e-5 {
                    add(q2, mul(d2[i], l1_out))
                } else {
                    lerp(end_pt, q2, 0.60)
                };
                corner_cubics[i].push(CubicBezier {
                    p0: a2,
                    p1: q2,
                    p2: p2_out,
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

/// MaterialShapes.kt catalog used for randomized decor.
pub const OFFICIAL_M3E_SHAPES: [M3eShapeKind; 35] = [
    M3eShapeKind::Circle,
    M3eShapeKind::Square,
    M3eShapeKind::Slanted,
    M3eShapeKind::Arch,
    M3eShapeKind::Fan,
    M3eShapeKind::Arrow,
    M3eShapeKind::SemiCircle,
    M3eShapeKind::Oval,
    M3eShapeKind::Pill,
    M3eShapeKind::Triangle,
    M3eShapeKind::Diamond,
    M3eShapeKind::ClamShell,
    M3eShapeKind::Pentagon,
    M3eShapeKind::Gem,
    M3eShapeKind::Sunny,
    M3eShapeKind::VerySunny,
    M3eShapeKind::Cookie4,
    M3eShapeKind::Cookie6Sided,
    M3eShapeKind::Cookie7,
    M3eShapeKind::Cookie9,
    M3eShapeKind::Cookie12,
    M3eShapeKind::Ghostish,
    M3eShapeKind::Clover4,
    M3eShapeKind::Clover8,
    M3eShapeKind::Burst,
    M3eShapeKind::SoftBurst,
    M3eShapeKind::Boom,
    M3eShapeKind::SoftBoom,
    M3eShapeKind::Flower,
    M3eShapeKind::Puffy,
    M3eShapeKind::PuffyDiamond,
    M3eShapeKind::PixelCircle,
    M3eShapeKind::PixelTriangle,
    M3eShapeKind::Bun,
    M3eShapeKind::Heart,
];

/// Visits the entire catalog from a seed-dependent starting point.
pub(super) fn seeded_official_shape(seed: u64, index: usize) -> M3eShapeKind {
    let count = OFFICIAL_M3E_SHAPES.len();
    let offset = (seed % count as u64) as usize;
    // 11 is coprime with the 35-shape catalog.
    OFFICIAL_M3E_SHAPES[(offset + (index % count) * 11) % count]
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

    /// Canonical snake_case identifier for persisted shape selection.
    #[cfg(test)]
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
    #[cfg(test)]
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

    /// Returns the precomputed, arc-length-uniform unit polygon for this shape.
    #[inline]
    pub fn polygon(self) -> &'static ShapePolygon {
        &cached_polygons()[self as usize]
    }

    /// Returns the statically cached ear-clipped triangle index buffer for the requested LOD.
    #[inline]
    pub fn triangles_for_lod(self, lod_pts: usize) -> &'static [[u32; 3]] {
        match lod_pts {
            TINY_SHAPE_POINTS => &cached_tiny_shape_triangles()[self as usize],
            _ => &cached_full_shape_triangles()[self as usize],
        }
    }
}

/// Decimates only tiny shapes, preserving every sampled peak at Playbar and card sizes.
#[inline]
pub(crate) fn polygon_lod_points(max_dim_px: f32) -> usize {
    if max_dim_px <= 64.0 {
        TINY_SHAPE_POINTS
    } else {
        SHAPE_POINTS
    }
}

/// Unit polygon centered at `(0.0, 0.0)` with radius `<= 1.0`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShapePolygon {
    pub points: [[f32; 2]; SHAPE_POINTS],
}

impl ShapePolygon {
    /// Phase-aligned vertex morph between two M3E shape kinds.
    pub fn lerp(from: M3eShapeKind, to: M3eShapeKind, t: f32) -> ShapePolygon {
        morph_shapes(from.polygon(), to.polygon(), t)
    }

    /// Signed shoelace area (`> 0` for clockwise screen-space winding where `+y` is down).
    #[cfg(test)]
    pub fn signed_area(&self) -> f32 {
        let mut sum = 0.0_f32;
        for i in 0..SHAPE_POINTS {
            let [x0, y0] = self.points[i];
            let [x1, y1] = self.points[(i + 1) % SHAPE_POINTS];
            sum += x0 * y1 - x1 * y0;
        }
        0.5 * sum
    }

    /// Returns `true` iff `(0.0, 0.0)` has strict clockwise radial visibility to every strided edge,
    /// enabling an `O(n)` center-fan triangulation fast path without ear-clipping.
    pub fn is_origin_star_shaped_lod(&self, stride: usize) -> bool {
        let step = stride.max(1);
        let lod = SHAPE_POINTS / step;
        for i in 0..lod {
            let [x0, y0] = self.points[i * step];
            let [x1, y1] = self.points[((i + 1) % lod) * step];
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

/// Smoothly morphs between two pre-phase-aligned polygons with zero `best_cyclic_shift` search.
#[inline]
pub fn morph_shapes_prealigned(a: &ShapePolygon, b: &ShapePolygon, t: f32) -> ShapePolygon {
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

/// Smoothly morphs between two polygons with cyclic phase alignment and zero heap allocations.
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

#[inline]
fn lerp_angle_rad(a: f32, b: f32, alpha: f32) -> f32 {
    let diff = (b - a + PI).rem_euclid(TAU) - PI;
    (a + diff * alpha.clamp(0.0, 1.0)).rem_euclid(TAU)
}

/// Shared M3E 3-Layer Anticipation-Then-Morph controller for Hero & Focus Album Discs:
/// - Layer 1: Smooth continuous base rotation (`0.62 rad/s` while playing)
/// - Layer 2: Stepped `+90°` acceleration-then-deceleration burst (`eval_cubic_bezier(0.24, 0.0, 0.68, 0.91)`)
///   firing ~0.21s BEFORE the shape vertices start morphing (Anticipation-Then-Morph)
/// - Layer 3: `SpringSpec::LOADING_MORPH` (`200 / 0.60`) phase-aligned morph triggered at peak angular velocity
///
/// Uses phase-locked EMA `dt`, `1/120s` fixed-timestep physics substepping, and render interpolation
/// (`prev_*`/`curr_*`), cleanly resetting `accum_secs`/`ema_dt` on pause->resume for zero jump.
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
    pub ema_dt: f32,
    pub accum_secs: f32,
    pub was_playing: bool,
    pub prev_rotation_rad: f32,
    pub curr_rotation_rad: f32,
    pub prev_morph_t: f32,
    pub curr_morph_t: f32,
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
            ema_dt: 0.0,
            accum_secs: 0.0,
            was_playing: false,
            prev_rotation_rad: 0.0,
            curr_rotation_rad: 0.0,
            prev_morph_t: 1.0,
            curr_morph_t: 1.0,
        }
    }
}

impl ExpressiveDiscMotion {
    const BASE_ROT_RAD_PER_SEC: f32 = 0.62;
    const MORPH_BEAT_PERIOD_SECS: f32 = 7.0;
    const BURST_DURATION_SECS: f32 = 0.60;
    /// Peak-velocity morph trigger (~0.21s into the 0.60s +90° rotational wind-up).
    const MORPH_FIRE_PROGRESS: f32 = 0.35;
    const FIXED_DT: f32 = 1.0 / 120.0;

    #[inline]
    pub fn total_rotation_rad(&self) -> f32 {
        let burst_offset = if self.burst_active {
            eval_cubic_bezier(0.24, 0.0, 0.68, 0.91, self.burst_progress) * FRAC_PI_2
        } else {
            0.0
        };
        (self.base_rotation_rad + self.burst_base_rad + burst_offset).rem_euclid(TAU)
    }

    /// Synchronizes track identity and resets integration accumulators when a disc view
    /// becomes visible so opening Focus starts spinning smoothly at base speed without
    /// firing a stale track-change `+90°` wind-up burst.
    pub fn sync_on_reveal(&mut self, track_id: Option<u64>) {
        self.accum_secs = 0.0;
        self.ema_dt = 0.0;
        self.last_track_id = track_id;
        let rot = self.total_rotation_rad();
        self.prev_rotation_rad = rot;
        self.curr_rotation_rad = rot;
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
        let current = morph_shapes_prealigned(&self.from_poly, &self.to_poly, self.morph_spring.value);
        self.from_poly = current;
        self.to_poly = phase_align_polygon(&current, next_kind.polygon());
        self.morph_spring.value = 0.0;
        self.morph_spring.velocity = 0.0;
        self.morph_spring.set_spec(spec);
        self.morph_spring.set_target(1.0);
        self.prev_morph_t = 0.0;
        self.curr_morph_t = 0.0;
        self.target_kind = Some(next_kind);
    }

    fn step_physics(&mut self, is_playing: bool, hovered: bool, motion: M3eMotionPreset, sub_dt: f32) -> (bool, bool) {
        if is_playing {
            self.base_rotation_rad =
                (self.base_rotation_rad + sub_dt * Self::BASE_ROT_RAD_PER_SEC).rem_euclid(TAU);

            self.morph_cycle_secs += sub_dt;
            if self.morph_cycle_secs >= Self::MORPH_BEAT_PERIOD_SECS {
                self.morph_cycle_secs -= Self::MORPH_BEAT_PERIOD_SECS;
                self.cycle_index = (self.cycle_index + 1) % PLAYING_DISC_MORPH_SHAPES.len();
                let next_kind =
                    PLAYING_DISC_MORPH_SHAPES[self.cycle_index % PLAYING_DISC_MORPH_SHAPES.len()];
                self.trigger_step_burst();
                self.pending_target_kind = Some(next_kind);
                self.windup_active = true;
            }

            if self.burst_active {
                self.burst_progress =
                    (self.burst_progress + sub_dt / Self::BURST_DURATION_SECS).min(1.0);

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
        }

        let active_spec = if is_playing {
            LOADING_MORPH
        } else {
            SpringSpec::from_preset(motion)
        };
        self.morph_spring.set_spec(active_spec);
        let morph_moving = self.morph_spring.step(sub_dt);
        self.hover_spring.set_target(if hovered { 1.0 } else { 0.0 });
        let hover_moving = self.hover_spring.step(sub_dt);
        (morph_moving, hover_moving)
    }

    pub fn step(
        &mut self,
        is_playing: bool,
        track_id: Option<u64>,
        hovered: bool,
        motion: M3eMotionPreset,
        dt_secs: f32,
    ) -> (ShapePolygon, M3eShapeKind, bool) {
        let mut raw_dt = if dt_secs.is_finite() {
            dt_secs.clamp(0.0, 0.05)
        } else {
            0.0
        };
        if self.target_kind.is_some() && raw_dt <= 0.0 {
            let alpha = (self.accum_secs / Self::FIXED_DT).clamp(0.0, 1.0);
            let interp_rot = lerp_angle_rad(self.prev_rotation_rad, self.curr_rotation_rad, alpha);
            let interp_morph_t =
                self.prev_morph_t + (self.curr_morph_t - self.prev_morph_t) * alpha;
            let raw_poly =
                morph_shapes_prealigned(&self.from_poly, &self.to_poly, interp_morph_t);
            let rotated = rotate_polygon(&raw_poly, interp_rot);
            let high_freq_moving = !self.morph_spring.is_settled()
                || !self.hover_spring.is_settled()
                || self.burst_active
                || self.windup_active;
            return (
                rotated,
                self.target_kind.unwrap_or(M3eShapeKind::Squircle),
                high_freq_moving,
            );
        }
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
            self.was_playing = is_playing;
            self.ema_dt = 0.0;
            self.accum_secs = 0.0;
            let rot = self.total_rotation_rad();
            self.prev_rotation_rad = rot;
            self.curr_rotation_rad = rot;
            self.prev_morph_t = 1.0;
            self.curr_morph_t = 1.0;
            return (
                rotate_polygon(&poly, rot),
                initial_kind,
                false,
            );
        }

        let resumed = is_playing && !self.was_playing;
        let paused_now = !is_playing && self.was_playing;
        if resumed || paused_now {
            self.accum_secs = 0.0;
            self.ema_dt = 0.0;
            let rot = self.total_rotation_rad();
            self.prev_rotation_rad = rot;
            self.curr_rotation_rad = rot;
            self.prev_morph_t = self.morph_spring.value;
            self.curr_morph_t = self.morph_spring.value;
            if resumed {
                raw_dt = raw_dt.min(1.0 / 60.0);
            }
        }
        self.was_playing = is_playing;

        if is_playing {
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
            } else if self.target_kind == Some(M3eShapeKind::Squircle)
                && self.pending_target_kind.is_none()
            {
                start_windup_to = Some(
                    PLAYING_DISC_MORPH_SHAPES[self.cycle_index % PLAYING_DISC_MORPH_SHAPES.len()],
                );
            }
            self.last_track_id = track_id;

            // Phase 1 — Anticipation Wind-Up: accelerate rotation first BEFORE morphing vertices.
            if let Some(next_kind) = start_windup_to {
                self.trigger_step_burst();
                self.pending_target_kind = Some(next_kind);
                self.windup_active = true;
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

        self.ema_dt = if self.ema_dt <= 1e-6 {
            raw_dt
        } else {
            self.ema_dt * 0.55 + raw_dt * 0.45
        };
        self.accum_secs = (self.accum_secs + self.ema_dt).min(Self::FIXED_DT * 6.0);

        let mut morph_moving = !self.morph_spring.is_settled();
        let mut hover_moving = !self.hover_spring.is_settled();
        while self.accum_secs >= Self::FIXED_DT {
            self.prev_rotation_rad = self.curr_rotation_rad;
            self.prev_morph_t = self.curr_morph_t;
            let (m_mov, h_mov) = self.step_physics(is_playing, hovered, motion, Self::FIXED_DT);
            morph_moving = m_mov;
            hover_moving = h_mov;
            self.curr_rotation_rad = self.total_rotation_rad();
            self.curr_morph_t = self.morph_spring.value;
            self.accum_secs -= Self::FIXED_DT;
        }

        let alpha = (self.accum_secs / Self::FIXED_DT).clamp(0.0, 1.0);
        let interp_rot = lerp_angle_rad(self.prev_rotation_rad, self.curr_rotation_rad, alpha);
        let interp_morph_t = self.prev_morph_t + (self.curr_morph_t - self.prev_morph_t) * alpha;

        let raw_poly = morph_shapes_prealigned(&self.from_poly, &self.to_poly, interp_morph_t);
        let rotated = rotate_polygon(&raw_poly, interp_rot);
        let high_freq_moving =
            morph_moving || hover_moving || self.burst_active || self.windup_active;
        (
            rotated,
            self.target_kind.unwrap_or(M3eShapeKind::Squircle),
            high_freq_moving,
        )
    }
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

#[inline]
fn f32_canon_bits(v: f32) -> u32 {
    if v == 0.0 { 0 } else { v.to_bits() }
}

fn hash_polygon_lod(poly: &ShapePolygon, stride: usize) -> (u64, u64) {
    let mut h0 = 0xCBF2_9CE4_8422_2325_u64;
    let mut h1 = 0x9E37_79B9_7F4A_7C15_u64;
    for &[x, y] in poly.points.iter().step_by(stride) {
        let xb = u64::from(f32_canon_bits(x));
        let yb = u64::from(f32_canon_bits(y));
        h0 ^= xb;
        h0 = h0.wrapping_mul(0x0000_0100_0000_01B3);
        h0 ^= yb;
        h0 = h0.wrapping_mul(0x0000_0100_0000_01B3);
        h1 = h1.rotate_left(13) ^ xb.wrapping_mul(0xBF58_476D_1CE4_E5B9);
        h1 = h1.rotate_left(17) ^ yb.wrapping_mul(0x94D0_49BB_1331_11EB);
    }
    (h0, h1)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct BackdropCacheKey {
    w_bits: u32,
    h_bits: u32,
    rounding: CornerRadius,
    seed: u64,
    is_dark: bool,
    palette_hash: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct MorphedBackdropCacheKey {
    rect_x_bits: u32,
    rect_y_bits: u32,
    rect_w_bits: u32,
    rect_h_bits: u32,
    clip_x_bits: u32,
    clip_y_bits: u32,
    clip_w_bits: u32,
    clip_h_bits: u32,
    from_seed: u64,
    to_seed: u64,
    t_bits: u32,
    is_dark: bool,
    palette_hash: u64,
    overlay_tint_a: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct BackdropWaveKey {
    flip_x: bool,
    tier_count: u8,
    dy_bits: [u32; 4],
}

thread_local! {
    static BACKDROP_GEOMETRY_CACHE: RefCell<BoundedMeshLru<BackdropCacheKey, 8, Vec<Mesh>>> =
        RefCell::new(BoundedMeshLru::new());
    static MORPHED_BACKDROP_LRU: RefCell<BoundedMeshLru<MorphedBackdropCacheKey, 16, Vec<Mesh>>> =
        RefCell::new(BoundedMeshLru::new());
    static BACKDROP_WAVE_CONTOURS_LRU: RefCell<BoundedMeshLru<BackdropWaveKey, 16, [Vec<Pos2>; 5]>> =
        RefCell::new(BoundedMeshLru::new());
}

#[inline]
pub(super) fn hash_backdrop_palette(palette: &M3ePalette) -> (bool, u64) {
    let is_dark =
        (u16::from(palette.surface.r()) + u16::from(palette.surface.g()) + u16::from(palette.surface.b()))
            < 384;
    let mut h = 0xCBF2_9CE4_8422_2325_u64;
    for c in [
        palette.surface,
        palette.primary_container,
        palette.secondary_container,
        palette.tertiary_container,
        palette.primary,
        palette.secondary,
        palette.tertiary,
    ] {
        for b in c.to_array() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01B3);
        }
    }
    (is_dark, h)
}

/// Returns a 100% opaque neutral base tone (`surface` Tone 6 dark / Tone 96 light)
/// with chroma clamped low (`OKLCH C <= 0.015`, HCT `C <= 6`) so skin-tone album
/// covers resolve to warm charcoal instead of muddy yellow-brown.
pub fn opaque_backdrop_base(palette: &M3ePalette, is_dark: bool) -> Color32 {
    let (_, c, h) = rgb_to_oklch(palette.surface.r(), palette.surface.g(), palette.surface.b());
    let l = tone_to_oklch_l(if is_dark { 6.0 } else { 96.0 });
    let col = oklch_to_color(l, c.min(0.015), h.rem_euclid(360.0));
    Color32::from_rgb(col.r(), col.g(), col.b())
}

/// Derives a 100% opaque (`alpha = 255`) HCT tonal step from `role_color`,
/// preventing muddy warm-brown bands from washing over dark backgrounds.
fn opaque_hct_step(
    role_color: Color32,
    tone_dark: f32,
    tone_light: f32,
    max_chroma: f32,
    is_dark: bool,
) -> Color32 {
    let (_, c, h_raw) = rgb_to_oklch(role_color.r(), role_color.g(), role_color.b());
    let mut h = h_raw.rem_euclid(360.0);
    let mut safe_c = c.min(max_chroma);
    // Keep warm skin-tone/brown hues muted and clean rather than muddy ochre on dark surfaces.
    if is_dark && (20.0..=75.0).contains(&h) && c < 0.14 {
        safe_c = safe_c.min(0.022);
    } else if !h.is_finite() {
        h = 265.0;
    }
    let l = tone_to_oklch_l(if is_dark { tone_dark } else { tone_light });
    let col = oklch_to_color(l, safe_c, h);
    Color32::from_rgb(col.r(), col.g(), col.b())
}

/// Curated Bản 1 Hero (top-right 2-tier concentric) shape pool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BackdropHeroShape {
    Cookie12,
    Cookie9,
    SoftBurst,
    Flower,
    Sunny,
}

fn radial_wave_polygon(inner_ratio: f32, lobes: f32) -> ShapePolygon {
    let base = (1.0 + inner_ratio) * 0.5;
    let amplitude = (1.0 - inner_ratio) * 0.5;
    ShapePolygon {
        points: std::array::from_fn(|i| {
            let angle = TAU * i as f32 / SHAPE_POINTS as f32;
            let r = base + amplitude * (lobes * angle).cos();
            let (sin, cos) = angle.sin_cos();
            [r * cos, r * sin]
        }),
    }
}

impl BackdropHeroShape {
    const ALL: [Self; 5] = [
        Self::Cookie12,
        Self::Cookie9,
        Self::SoftBurst,
        Self::Flower,
        Self::Sunny,
    ];

    fn to_shape_kind(self) -> M3eShapeKind {
        match self {
            Self::Cookie12 => M3eShapeKind::Cookie12,
            Self::Cookie9 => M3eShapeKind::Cookie9,
            Self::SoftBurst => M3eShapeKind::SoftBurst,
            Self::Flower => M3eShapeKind::Flower,
            Self::Sunny => M3eShapeKind::VerySunny,
        }
    }

    fn polygon(self, inner_ratio: f32) -> ShapePolygon {
        match self {
            Self::Cookie12 => radial_wave_polygon(inner_ratio, 12.0),
            Self::Cookie9 => radial_wave_polygon(inner_ratio, 9.0),
            _ => *self.to_shape_kind().polygon(),
        }
    }

    fn morph(self, to: Self, inner_ratio: f32, progress: f32) -> ShapePolygon {
        if self == to {
            self.polygon(inner_ratio)
        } else if matches!(self, Self::Cookie12 | Self::Cookie9)
            || matches!(to, Self::Cookie12 | Self::Cookie9)
        {
            morph_shapes(&self.polygon(inner_ratio), &to.polygon(inner_ratio), progress)
        } else {
            ShapePolygon::lerp(self.to_shape_kind(), to.to_shape_kind(), progress)
        }
    }
}

/// Curated Bản 1 Secondary (bottom-left anchor) shape pool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BackdropSecondaryShape {
    Clover4,
    Clover8,
    PuffyDiamond,
    Cookie6Sided,
    Arch,
}

impl BackdropSecondaryShape {
    const ALL: [Self; 5] = [
        Self::Clover4,
        Self::Clover8,
        Self::PuffyDiamond,
        Self::Cookie6Sided,
        Self::Arch,
    ];

    fn to_shape_kind(self) -> M3eShapeKind {
        match self {
            Self::Clover4 => M3eShapeKind::Clover4,
            Self::Clover8 => M3eShapeKind::Clover8,
            Self::PuffyDiamond => M3eShapeKind::PuffyDiamond,
            Self::Cookie6Sided => M3eShapeKind::Cookie6Sided,
            Self::Arch => M3eShapeKind::Arch,
        }
    }

    fn polygon(self) -> ShapePolygon {
        match self {
            Self::Clover4 => radial_wave_polygon(0.68, 4.0),
            Self::Clover8 => radial_wave_polygon(0.78, 8.0),
            _ => *self.to_shape_kind().polygon(),
        }
    }

    fn morph(self, to: Self, progress: f32) -> ShapePolygon {
        if self == to {
            self.polygon()
        } else if matches!(self, Self::Clover4 | Self::Clover8)
            || matches!(to, Self::Clover4 | Self::Clover8)
        {
            morph_shapes(&self.polygon(), &to.polygon(), progress)
        } else {
            ShapePolygon::lerp(self.to_shape_kind(), to.to_shape_kind(), progress)
        }
    }
}

/// Resolved constrained-parametric parameters for Bản 1 (`viewBox 0 0 1600 900`).
#[derive(Debug, Clone, Copy)]
struct OpaqueBackdropParams {
    flip_x: bool,
    tier_count: u8,
    dy1: f32,
    dy2: f32,
    dy3: f32,
    dy4: f32,
    hero_shape: BackdropHeroShape,
    hero_rot_deg: f32,
    sec_shape: BackdropSecondaryShape,
    sec_rot_deg: f32,
    role_perm: usize,
}

fn resolve_opaque_backdrop_params(seed: u64) -> OpaqueBackdropParams {
    if seed == 0 {
        return OpaqueBackdropParams {
            flip_x: false,
            tier_count: 3,
            dy1: 0.0,
            dy2: 0.0,
            dy3: 0.0,
            dy4: 0.0,
            hero_shape: BackdropHeroShape::Cookie12,
            hero_rot_deg: 12.0,
            sec_shape: BackdropSecondaryShape::Clover4,
            sec_rot_deg: 42.0,
            role_perm: 0,
        };
    }
    let mut rng = SplitMix64::new(seed);
    let flip_x = (rng.next_u64() & 1) == 1;
    let tier_count = if (rng.next_u64() & 1) == 1 { 4 } else { 3 };
    let jit = |r: &mut SplitMix64| -> f32 {
        let sign = if (r.next_u64() & 1) == 1 { 1.0 } else { -1.0 };
        sign * r.range(0.06, 0.08) * 900.0
    };
    let dy1 = jit(&mut rng).clamp(-64.0, 56.0);
    // Keep strictly monotonic elevation order: wave1 above wave2 above wave3 above wave4.
    let raw_dy2 = jit(&mut rng);
    let dy2 = raw_dy2.max(dy1 - 45.0).clamp(-56.0, 64.0);
    let raw_dy3 = jit(&mut rng);
    let dy3 = raw_dy3.max(dy2 - 45.0).clamp(-54.0, 72.0);
    let raw_dy4 = jit(&mut rng);
    let dy4 = raw_dy4.max(dy3 - 40.0).clamp(-48.0, 72.0);
    let hero_rot_deg = 12.0 + rng.range(0.0, 30.0);
    let sec_rot_deg = 42.0 + rng.range(0.0, 30.0);
    let hero_shape = BackdropHeroShape::ALL[(rng.next_u64() as usize) % BackdropHeroShape::ALL.len()];
    let sec_shape = BackdropSecondaryShape::ALL[(rng.next_u64() as usize) % BackdropSecondaryShape::ALL.len()];
    let role_perm = (rng.next_u64() as usize) % 6;
    OpaqueBackdropParams {
        flip_x,
        tier_count,
        dy1,
        dy2,
        dy3,
        dy4,
        hero_shape,
        hero_rot_deg,
        sec_shape,
        sec_rot_deg,
        role_perm,
    }
}

/// Material Symbols Rounded glyphs shared by the M3E chrome and Mini Player.
/// The Tune path is from google/material-design-icons (Apache-2.0), normalized to 24px.
pub(crate) enum MaterialSymbol {
    Layers,
    Tune,
}

pub(crate) fn paint_material_symbol(
    painter: &Painter,
    symbol: MaterialSymbol,
    center: Pos2,
    size: f32,
    color: Color32,
) {
    use super::art_geometry::{PathSegment::{Cubic, Line}, Polygon, sample_path};

    static TUNE: OnceLock<Vec<Polygon>> = OnceLock::new();
    let contour = |start, path: &[_]| Polygon::new(sample_path(start, path));
    let glyph = match symbol {
        MaterialSymbol::Layers => {
            use crate::ui::classic::vector::{IconKey, paint_icon};
            paint_icon(painter, IconKey::Layers, center, size, color);
            return;
        }
        MaterialSymbol::Tune => TUNE.get_or_init(|| vec![
            contour([0.0, 9.0], &[
                Cubic([-0.2833, 9.0], [-0.5208, 8.9042], [-0.7125, 8.7125]),
                Cubic([-0.9042, 8.5208], [-1.0, 8.2833], [-1.0, 8.0]),
                Line([-1.0, 4.0]),
                Cubic([-1.0, 3.7167], [-0.9042, 3.4792], [-0.7125, 3.2875]),
                Cubic([-0.5208, 3.0958], [-0.2833, 3.0], [0.0, 3.0]),
                Cubic([0.2833, 3.0], [0.5208, 3.0958], [0.7125, 3.2875]),
                Cubic([0.9042, 3.4792], [1.0, 3.7167], [1.0, 4.0]),
                Line([1.0, 5.0]),
                Line([8.0, 5.0]),
                Cubic([8.2833, 5.0], [8.5208, 5.0958], [8.7125, 5.2875]),
                Cubic([8.9042, 5.4792], [9.0, 5.7167], [9.0, 6.0]),
                Cubic([9.0, 6.2833], [8.9042, 6.5208], [8.7125, 6.7125]),
                Cubic([8.5208, 6.9042], [8.2833, 7.0], [8.0, 7.0]),
                Line([1.0, 7.0]),
                Line([1.0, 8.0]),
                Cubic([1.0, 8.2833], [0.9042, 8.5208], [0.7125, 8.7125]),
                Cubic([0.5208, 8.9042], [0.2833, 9.0], [0.0, 9.0]),
            ]),
            contour([-8.0, 7.0], &[
                Cubic([-8.2833, 7.0], [-8.5208, 6.9042], [-8.7125, 6.7125]),
                Cubic([-8.9042, 6.5208], [-9.0, 6.2833], [-9.0, 6.0]),
                Cubic([-9.0, 5.7167], [-8.9042, 5.4792], [-8.7125, 5.2875]),
                Cubic([-8.5208, 5.0958], [-8.2833, 5.0], [-8.0, 5.0]),
                Line([-4.0, 5.0]),
                Cubic([-3.7167, 5.0], [-3.4792, 5.0958], [-3.2875, 5.2875]),
                Cubic([-3.0958, 5.4792], [-3.0, 5.7167], [-3.0, 6.0]),
                Cubic([-3.0, 6.2833], [-3.0958, 6.5208], [-3.2875, 6.7125]),
                Cubic([-3.4792, 6.9042], [-3.7167, 7.0], [-4.0, 7.0]),
            ]),
            contour([-4.0, 3.0], &[
                Cubic([-4.2833, 3.0], [-4.5208, 2.9042], [-4.7125, 2.7125]),
                Cubic([-4.9042, 2.5208], [-5.0, 2.2833], [-5.0, 2.0]),
                Line([-5.0, 1.0]),
                Line([-8.0, 1.0]),
                Cubic([-8.2833, 1.0], [-8.5208, 0.9042], [-8.7125, 0.7125]),
                Cubic([-8.9042, 0.5208], [-9.0, 0.2833], [-9.0, 0.0]),
                Cubic([-9.0, -0.2833], [-8.9042, -0.5208], [-8.7125, -0.7125]),
                Cubic([-8.5208, -0.9042], [-8.2833, -1.0], [-8.0, -1.0]),
                Line([-5.0, -1.0]),
                Line([-5.0, -2.0]),
                Cubic([-5.0, -2.2833], [-4.9042, -2.5208], [-4.7125, -2.7125]),
                Cubic([-4.5208, -2.9042], [-4.2833, -3.0], [-4.0, -3.0]),
                Cubic([-3.7167, -3.0], [-3.4792, -2.9042], [-3.2875, -2.7125]),
                Cubic([-3.0958, -2.5208], [-3.0, -2.2833], [-3.0, -2.0]),
                Line([-3.0, 2.0]),
                Cubic([-3.0, 2.2833], [-3.0958, 2.5208], [-3.2875, 2.7125]),
                Cubic([-3.4792, 2.9042], [-3.7167, 3.0], [-4.0, 3.0]),
            ]),
            contour([0.0, 1.0], &[
                Cubic([-0.2833, 1.0], [-0.5208, 0.9042], [-0.7125, 0.7125]),
                Cubic([-0.9042, 0.5208], [-1.0, 0.2833], [-1.0, 0.0]),
                Cubic([-1.0, -0.2833], [-0.9042, -0.5208], [-0.7125, -0.7125]),
                Cubic([-0.5208, -0.9042], [-0.2833, -1.0], [0.0, -1.0]),
                Line([8.0, -1.0]),
                Cubic([8.2833, -1.0], [8.5208, -0.9042], [8.7125, -0.7125]),
                Cubic([8.9042, -0.5208], [9.0, -0.2833], [9.0, 0.0]),
                Cubic([9.0, 0.2833], [8.9042, 0.5208], [8.7125, 0.7125]),
                Cubic([8.5208, 0.9042], [8.2833, 1.0], [8.0, 1.0]),
            ]),
            contour([4.0, -3.0], &[
                Cubic([3.7167, -3.0], [3.4792, -3.0958], [3.2875, -3.2875]),
                Cubic([3.0958, -3.4792], [3.0, -3.7167], [3.0, -4.0]),
                Line([3.0, -8.0]),
                Cubic([3.0, -8.2833], [3.0958, -8.5208], [3.2875, -8.7125]),
                Cubic([3.4792, -8.9042], [3.7167, -9.0], [4.0, -9.0]),
                Cubic([4.2833, -9.0], [4.5208, -8.9042], [4.7125, -8.7125]),
                Cubic([4.9042, -8.5208], [5.0, -8.2833], [5.0, -8.0]),
                Line([5.0, -7.0]),
                Line([8.0, -7.0]),
                Cubic([8.2833, -7.0], [8.5208, -6.9042], [8.7125, -6.7125]),
                Cubic([8.9042, -6.5208], [9.0, -6.2833], [9.0, -6.0]),
                Cubic([9.0, -5.7167], [8.9042, -5.4792], [8.7125, -5.2875]),
                Cubic([8.5208, -5.0958], [8.2833, -5.0], [8.0, -5.0]),
                Line([5.0, -5.0]),
                Line([5.0, -4.0]),
                Cubic([5.0, -3.7167], [4.9042, -3.4792], [4.7125, -3.2875]),
                Cubic([4.5208, -3.0958], [4.2833, -3.0], [4.0, -3.0]),
            ]),
            contour([-8.0, -5.0], &[
                Cubic([-8.2833, -5.0], [-8.5208, -5.0958], [-8.7125, -5.2875]),
                Cubic([-8.9042, -5.4792], [-9.0, -5.7167], [-9.0, -6.0]),
                Cubic([-9.0, -6.2833], [-8.9042, -6.5208], [-8.7125, -6.7125]),
                Cubic([-8.5208, -6.9042], [-8.2833, -7.0], [-8.0, -7.0]),
                Line([0.0, -7.0]),
                Cubic([0.2833, -7.0], [0.5208, -6.9042], [0.7125, -6.7125]),
                Cubic([0.9042, -6.5208], [1.0, -6.2833], [1.0, -6.0]),
                Cubic([1.0, -5.7167], [0.9042, -5.4792], [0.7125, -5.2875]),
                Cubic([0.5208, -5.0958], [0.2833, -5.0], [0.0, -5.0]),
            ]),
        ]),
    };
    let scale = size / 24.0;
    for contour in glyph {
        painter.add(Shape::mesh(contour.mesh(
            |point| center + point.to_vec2() * scale,
            &[],
            color,
        )));
    }
}

pub(super) const BACKDROP_VIEWBOX: Vec2 = vec2(1600.0, 900.0);

/// Single polygon layer emitted by the opaque HCT backdrop builder.
pub(super) struct OpaqueBackdropLayer {
    pub points: Vec<Pos2>,
    pub color: Color32,
}

fn backdrop_role_colors(palette: &M3ePalette, perm: usize, is_dark: bool) -> [Color32; 8] {
    let roles = [
        palette.primary_container,
        palette.secondary_container,
        palette.tertiary_container,
    ];
    let perms = [
        [0, 1, 2],
        [1, 0, 2],
        [0, 2, 1],
        [2, 0, 1],
        [1, 2, 0],
        [2, 1, 0],
    ];
    let [rp, rs, rt] = perms[perm];
    let (a, b, c) = (roles[rp], roles[rs], roles[rt]);
    [
        opaque_hct_step(b, 11.0, 91.0, 0.048, is_dark),
        opaque_hct_step(a, 10.0, 92.0, 0.052, is_dark),
        opaque_hct_step(a, 14.0, 88.0, 0.062, is_dark),
        opaque_hct_step(b, 18.0, 84.0, 0.068, is_dark),
        opaque_hct_step(c, 21.0, 81.0, 0.072, is_dark),
        opaque_hct_step(a, 16.0, 86.0, 0.066, is_dark),
        opaque_hct_step(c, 23.0, 79.0, 0.078, is_dark),
        opaque_hct_step(b, 15.0, 87.0, 0.058, is_dark),
    ]
}

fn mix_backdrop_tones(from: Color32, to: Color32, t: f32) -> Color32 {
    if t <= 0.0 || from == to {
        return from;
    }
    if t >= 1.0 {
        return to;
    }
    let (l0, c0, h0) = rgb_to_oklch(from.r(), from.g(), from.b());
    let (l1, c1, h1) = rgb_to_oklch(to.r(), to.g(), to.b());
    let hue_delta = (h1 - h0 + 180.0).rem_euclid(360.0) - 180.0;
    let color = oklch_to_color(
        egui::lerp(l0..=l1, t),
        egui::lerp(c0..=c1, t),
        (h0 + t * hue_delta).rem_euclid(360.0),
    );
    Color32::from_rgb(color.r(), color.g(), color.b())
}

const WAVE_LEFT: f32 = -80.0;
const WAVE_RIGHT: f32 = 1680.0;
const WAVE_TOP: f32 = -40.0;
const WAVE_BOTTOM: f32 = 940.0;

fn backdrop_x(x: f32, flip_x: bool) -> f32 {
    if flip_x { BACKDROP_VIEWBOX.x - x } else { x }
}

fn compute_backdrop_wave_contours(p: OpaqueBackdropParams) -> [Vec<Pos2>; 5] {
    use super::art_geometry::{PathSegment::Cubic, sample_path};

    let mut top = sample_path(
        [860.0, WAVE_TOP],
        &[
            Cubic([700.0, 205.0], [390.0, 115.0], [160.0, 310.0]),
            Cubic([30.0, 420.0], [-30.0, 455.0], [WAVE_LEFT, 480.0]),
        ],
    );
    top.reverse();

    let [d1, d2, d3, d4] = [p.dy1, p.dy2, p.dy3, p.dy4];
    let mut waves = [
        top,
        sample_path(
            [WAVE_LEFT, 650.0 + d1],
            &[
                Cubic([290.0, 270.0 + d1], [640.0, 800.0 + d1], [1100.0, 330.0 + d1]),
                Cubic([1310.0, 115.0 + d1], [1480.0, 175.0 + d1], [WAVE_RIGHT, 85.0 + d1]),
            ],
        ),
        sample_path(
            [WAVE_LEFT, 770.0 + d2],
            &[
                Cubic([340.0, 410.0 + d2], [690.0, 860.0 + d2], [1150.0, 435.0 + d2]),
                Cubic([1365.0, 235.0 + d2], [1525.0, 305.0 + d2], [WAVE_RIGHT, 225.0 + d2]),
            ],
        ),
        sample_path(
            [560.0, WAVE_BOTTOM],
            &[Cubic([860.0, 680.0 + d3], [1160.0, 615.0 + d3], [WAVE_RIGHT, 420.0 + d3])],
        ),
        if p.tier_count == 4 {
            sample_path(
                [860.0, WAVE_BOTTOM],
                &[Cubic([1100.0, 770.0 + d4], [1340.0, 720.0 + d4], [WAVE_RIGHT, 575.0 + d4])],
            )
        } else {
            Vec::new()
        },
    ];
    if p.flip_x {
        for contour in &mut waves {
            for point in &mut *contour {
                point.x = backdrop_x(point.x, true);
            }
            contour.reverse();
        }
    }
    waves
}

fn backdrop_wave_contours(p: OpaqueBackdropParams) -> [Vec<Pos2>; 5] {
    let key = BackdropWaveKey {
        flip_x: p.flip_x,
        tier_count: p.tier_count,
        dy_bits: [
            f32_canon_bits(p.dy1),
            f32_canon_bits(p.dy2),
            f32_canon_bits(p.dy3),
            f32_canon_bits(p.dy4),
        ],
    };
    BACKDROP_WAVE_CONTOURS_LRU.with(|cell| {
        cell.borrow_mut()
            .get_or_build(key, || compute_backdrop_wave_contours(p))
            .clone()
    })
}

fn wave_anchor(index: usize) -> f32 {
    if index == 0 { WAVE_TOP } else { WAVE_BOTTOM }
}

fn anchored_wave(mut points: Vec<Pos2>, anchor: f32, color: Color32) -> OpaqueBackdropLayer {
    let first = points[0];
    let last = points[points.len() - 1];
    if last.y != anchor {
        points.push(pos2(last.x, anchor));
    }
    if first.y != anchor {
        points.push(pos2(first.x, anchor));
    }
    OpaqueBackdropLayer { points, color }
}

fn wave_y_at(contour: &[Pos2], x: f32, anchor: f32) -> f32 {
    let right = contour.partition_point(|point| point.x < x);
    if let Some(point) = contour.get(right).filter(|point| point.x == x) {
        return point.y;
    }
    if right == 0 || right == contour.len() {
        return anchor;
    }

    let [a, b] = [contour[right - 1], contour[right]];
    egui::lerp(a.y..=b.y, (x - a.x) / (b.x - a.x))
}

fn morph_wave_contour(from: &[Pos2], to: &[Pos2], anchor: f32, t: f32) -> Vec<Pos2> {
    // The union of both sampled contours captures every bend of the piecewise
    // linear blend and preserves the exact crest geometry at either endpoint.
    let mut xs: Vec<f32> = [WAVE_LEFT, WAVE_RIGHT]
        .into_iter()
        .chain(from.iter().chain(to).map(|point| point.x))
        .collect();
    xs.sort_unstable_by(f32::total_cmp);
    xs.dedup();
    xs.into_iter()
        .map(|x| {
            let y0 = wave_y_at(from, x, anchor);
            let y1 = wave_y_at(to, x, anchor);
            pos2(x, if y0 == y1 { y0 } else { egui::lerp(y0..=y1, t) })
        })
        .collect()
}

#[derive(Clone, Copy)]
struct BackdropBlobMotion {
    offset_x: f32,
    spin: f32,
    scale: f32,
}

impl BackdropBlobMotion {
    const REST: Self = Self { offset_x: 0.0, spin: 0.0, scale: 1.0 };
}

const HERO_CENTER_X: f32 = 1425.0;
const HERO_RADIUS: f32 = 330.0;
const SECONDARY_CENTER_X: f32 = 165.0;
const SECONDARY_RADIUS: f32 = 285.0;
const BLOB_TUCK_SCALE: f32 = 0.88;

fn backdrop_blob_layers(
    from: OpaqueBackdropParams,
    to: OpaqueBackdropParams,
    t: f32,
    colors: [Color32; 3],
    motion: BackdropBlobMotion,
) -> [OpaqueBackdropLayer; 3] {
    let blob = |poly: ShapePolygon, center: Pos2, radius: f32, rotation_deg: f32, color| {
        let points = rotate_polygon(&poly, rotation_deg.to_radians())
            .points
            .into_iter()
            .map(|[x, y]| {
                let pt = center + vec2(x, y) * (radius * motion.scale);
                pos2(backdrop_x(pt.x, from.flip_x) + motion.offset_x, pt.y)
            })
            .collect();
        OpaqueBackdropLayer { points, color }
    };
    let hero_center = pos2(HERO_CENTER_X, 150.0);
    let hero_rot = egui::lerp(from.hero_rot_deg..=to.hero_rot_deg, t);
    let sec_rot = egui::lerp(from.sec_rot_deg..=to.sec_rot_deg, t);
    [
        blob(
            from.hero_shape.morph(to.hero_shape, 288.0 / HERO_RADIUS, t),
            hero_center, HERO_RADIUS, hero_rot + 68.0 * motion.spin, colors[0],
        ),
        blob(
            from.hero_shape.morph(to.hero_shape, 152.0 / 178.0, t),
            hero_center, 178.0, hero_rot + 15.0 + 96.0 * motion.spin, colors[1],
        ),
        blob(
            from.sec_shape.morph(to.sec_shape, t),
            pos2(SECONDARY_CENTER_X, 780.0), SECONDARY_RADIUS,
            sec_rot - 56.0 * motion.spin, colors[2],
        ),
    ]
}

fn static_backdrop_geometry(p: OpaqueBackdropParams, colors: [Color32; 8]) -> Vec<OpaqueBackdropLayer> {
    let mut layers = Vec::with_capacity(8);
    for (i, contour) in backdrop_wave_contours(p).into_iter().enumerate() {
        if !contour.is_empty() {
            layers.push(anchored_wave(contour, wave_anchor(i), colors[i]));
        }
    }
    layers.extend(backdrop_blob_layers(
        p, p, 0.0, [colors[5], colors[6], colors[7]], BackdropBlobMotion::REST,
    ));
    layers
}

fn morph_backdrop_geometry(
    from: OpaqueBackdropParams,
    to: OpaqueBackdropParams,
    c0: [Color32; 8],
    c1: [Color32; 8],
    t: f32,
    viewport_width: f32,
) -> Vec<OpaqueBackdropLayer> {
    if t <= 0.0 {
        return static_backdrop_geometry(from, c0);
    }
    if t >= 1.0 {
        return static_backdrop_geometry(to, c1);
    }

    let eased = t * t * (3.0 - 2.0 * t);
    let colors: [Color32; 8] = std::array::from_fn(|i| mix_backdrop_tones(c0[i], c1[i], eased));
    let mut layers = Vec::with_capacity(12);
    let from_waves = backdrop_wave_contours(from);
    let to_waves = backdrop_wave_contours(to);
    for (i, (a, b)) in from_waves.iter().zip(&to_waves).enumerate() {
        if a.is_empty() && b.is_empty() {
            continue;
        }
        let anchor = wave_anchor(i);
        let contour = morph_wave_contour(a, b, anchor, eased);
        // A partial wave can touch the anchor between crests. Close each visible
        // lobe separately so the triangulator only receives simple polygons.
        let mut start = 0;
        while start < contour.len() {
            let rest = &contour[start..];
            let Some(first) = rest.iter().position(|point| point.y != anchor) else {
                break;
            };
            let first = start + first;
            let end = contour[first..]
                .iter()
                .position(|point| point.y == anchor)
                .map_or(contour.len(), |offset| first + offset);
            let lobe = &contour[first.saturating_sub(1)..(end + 1).min(contour.len())];
            layers.push(anchored_wave(lobe.to_vec(), anchor, colors[i]));
            start = end;
        }
    }

    if from.flip_x == to.flip_x {
        layers.extend(backdrop_blob_layers(
            from, to, eased, [colors[5], colors[6], colors[7]], BackdropBlobMotion::REST,
        ));
    } else {
        let spin_dir = if from.flip_x { -1.0 } else { 1.0 };
        // The secondary starts on the far side of the exit edge. Allow enough
        // travel to clear it fully even at the widest cover aspect ratio.
        let far_extent = BACKDROP_VIEWBOX.x * 0.5 - SECONDARY_CENTER_X
            + SECONDARY_RADIUS * BLOB_TUCK_SCALE;
        let travel = (viewport_width * 0.65 + 420.0).max(viewport_width * 0.5 + far_extent);
        let enter_t = ((t - 0.10) / 0.90).clamp(0.0, 1.0);
        let enter_remaining = (1.0 - enter_t).powi(3);
        let exit = BackdropBlobMotion {
            offset_x: spin_dir * travel * eased,
            spin: spin_dir * eased,
            scale: egui::lerp(1.0..=BLOB_TUCK_SCALE, eased),
        };
        let enter = BackdropBlobMotion {
            offset_x: -spin_dir * travel * enter_remaining,
            spin: -spin_dir * enter_remaining,
            scale: egui::lerp(1.0..=BLOB_TUCK_SCALE, enter_remaining),
        };
        layers.extend(backdrop_blob_layers(from, from, 0.0, [c0[5], c0[6], c0[7]], exit));
        layers.extend(backdrop_blob_layers(to, to, 0.0, [c1[5], c1[6], c1[7]], enter));
    }
    layers
}

fn backdrop_cover(rect: Rect) -> (Pos2, f32) {
    let scale = (rect.width() / BACKDROP_VIEWBOX.x).max(rect.height() / BACKDROP_VIEWBOX.y);
    (rect.center() - BACKDROP_VIEWBOX * (scale * 0.5), scale)
}

fn map_backdrop_layers(layers: &mut [OpaqueBackdropLayer], origin: Pos2, scale: f32) {
    for layer in layers {
        for point in &mut layer.points {
            *point = origin + point.to_vec2() * scale;
        }
    }
}

pub(super) fn build_opaque_backdrop_layers(
    rect: Rect,
    palette: &M3ePalette,
    seed: u64,
) -> (Color32, Vec<OpaqueBackdropLayer>) {
    let (is_dark, _) = hash_backdrop_palette(palette);
    let p = resolve_opaque_backdrop_params(seed);
    let mut layers = static_backdrop_geometry(p, backdrop_role_colors(palette, p.role_perm, is_dark));
    let (origin, scale) = backdrop_cover(rect);
    map_backdrop_layers(&mut layers, origin, scale);
    (opaque_backdrop_base(palette, is_dark), layers)
}

/// Paints the locked Bản 1 (`100% Opaque HCT`) backdrop normalized to `viewBox 0 0 1600 900`
/// with `xMidYMid slice` aspect-preserving cover mapping and zero semi-transparent fills,
/// zero dashed contours, and zero blur/gradient.
pub fn paint_opaque_hct_backdrop(
    painter: &Painter,
    rect: Rect,
    rounding: CornerRadius,
    palette: &M3ePalette,
    seed: u64,
) {
    if rect.width() <= 1.0 || rect.height() <= 1.0 {
        return;
    }
    let clipped = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
    let (is_dark, palette_hash) = hash_backdrop_palette(palette);
    let base_col = opaque_backdrop_base(palette, is_dark);
    clipped.rect_filled(rect, rounding, base_col);

    let key = BackdropCacheKey {
        w_bits: f32_canon_bits(rect.width()),
        h_bits: f32_canon_bits(rect.height()),
        rounding,
        seed,
        is_dark,
        palette_hash,
    };

    BACKDROP_GEOMETRY_CACHE.with(|cell| {
        let mut lru = cell.borrow_mut();
        let cached = lru.get_or_build(key, || {
            use super::art_geometry::{Polygon, rounded_rect};

            let local_rect = Rect::from_min_size(Pos2::ZERO, rect.size());
            let (_, layers) = build_opaque_backdrop_layers(local_rect, palette, seed);
            let clip = rounded_rect(
                local_rect,
                [
                    f32::from(rounding.nw),
                    f32::from(rounding.ne),
                    f32::from(rounding.se),
                    f32::from(rounding.sw),
                ],
            );

            let mut out = Vec::with_capacity(layers.len());
            for layer in layers {
                let mesh = Polygon::new(layer.points).mesh(|pt| pt, &clip, layer.color);
                if !mesh.indices.is_empty() {
                    out.push(mesh);
                }
            }
            out
        });

        let offset = rect.min.to_vec2();
        for mesh in cached {
            let mut translated = mesh.clone();
            if offset != Vec2::ZERO {
                translated.translate(offset);
            }
            clipped.add(Shape::mesh(translated));
        }
    });
}

/// Paints the live seed transition with the cached backdrop's cover mapping and layer geometry.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_morphed_opaque_hct_backdrop(
    painter: &Painter,
    rect: Rect,
    clip_rect: Rect,
    palette: &M3ePalette,
    from_seed: u64,
    to_seed: u64,
    t: f32,
    overlay_tint_a: u8,
) {
    if rect.width() <= 1.0 || rect.height() <= 1.0 {
        return;
    }
    let clipped = painter.with_clip_rect(clip_rect.intersect(painter.clip_rect()));
    let (is_dark, palette_hash) = hash_backdrop_palette(palette);
    let tint = |color| mix_rgb(color, palette.surface, f32::from(overlay_tint_a) / 255.0);
    let base = tint(opaque_backdrop_base(palette, is_dark));
    clipped.rect_filled(clip_rect, CornerRadius::ZERO, base);

    let t_clamped = if t.is_finite() { t.clamp(0.0, 1.0) } else { 0.0 };
    let key = MorphedBackdropCacheKey {
        rect_x_bits: f32_canon_bits(rect.left()),
        rect_y_bits: f32_canon_bits(rect.top()),
        rect_w_bits: f32_canon_bits(rect.width()),
        rect_h_bits: f32_canon_bits(rect.height()),
        clip_x_bits: f32_canon_bits(clip_rect.left()),
        clip_y_bits: f32_canon_bits(clip_rect.top()),
        clip_w_bits: f32_canon_bits(clip_rect.width()),
        clip_h_bits: f32_canon_bits(clip_rect.height()),
        from_seed,
        to_seed,
        t_bits: f32_canon_bits(t_clamped),
        is_dark,
        palette_hash,
        overlay_tint_a,
    };

    MORPHED_BACKDROP_LRU.with(|cell| {
        let mut lru = cell.borrow_mut();
        let cached = lru.get_or_build(key, || {
            use super::art_geometry::{Polygon, rounded_rect};

            let clip_poly = rounded_rect(clip_rect, [0.0; 4]);
            let p0 = resolve_opaque_backdrop_params(from_seed);
            let p1 = resolve_opaque_backdrop_params(to_seed);
            let c0 = backdrop_role_colors(palette, p0.role_perm, is_dark);
            let c1 = backdrop_role_colors(palette, p1.role_perm, is_dark);
            let (origin, scale) = backdrop_cover(rect);
            let mut layers =
                morph_backdrop_geometry(p0, p1, c0, c1, t_clamped, rect.width() / scale);
            map_backdrop_layers(&mut layers, origin, scale);

            let mut out = Vec::with_capacity(layers.len());
            for layer in layers {
                let mesh = Polygon::new(layer.points).mesh(|pt| pt, &clip_poly, tint(layer.color));
                if !mesh.indices.is_empty() {
                    out.push(mesh);
                }
            }
            out
        });

        for mesh in cached {
            clipped.add(Shape::mesh(mesh.clone()));
        }
    });
}

/// Paints the locked Bản 1 (`100% Opaque HCT`) app backdrop over `viewport_rect`.
#[cfg(test)]
pub fn paint_m3e_backdrop(
    painter: &Painter,
    viewport_rect: Rect,
    palette: &M3ePalette,
    preset: M3eBackdropPreset,
    seed: u64,
) {
    let _ = preset;
    paint_opaque_hct_backdrop(painter, viewport_rect, CornerRadius::ZERO, palette, seed);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct SculptedPlaybarCacheKey {
    w_q: i32,
    h_q: i32,
    breath_q: i32,
}

thread_local! {
    static SCULPTED_PLAYBAR_LRU: RefCell<BoundedMeshLru<SculptedPlaybarCacheKey, 32>> =
        RefCell::new(BoundedMeshLru::new());
}

/// Symmetric Infinity Ribbon vertical inset from top/bottom at local `x` in `0..=w`
/// (`breath` in px, positive breathes slightly inward).
fn infinity_ribbon_inset(w: f32, h: f32, x: f32, breath: f32) -> f32 {
    let cx = w * 0.5;
    let dx = (x - cx).abs();
    let wing_inset = (h * 0.068).clamp(4.5, 7.0);
    let waist_inset = (h * 0.128).clamp(8.5, 12.5);
    let swell_inset = (1.2 + breath.max(0.0) * 0.55).clamp(1.0, 3.2);
    let wing_h = (h - 2.0 * wing_inset).max(32.0);
    let end_r = (wing_h * 0.5).min(38.0);
    let max_body_dx = (cx - end_r).max(40.0);

    // Broad central swell safely enclosing all 5 transport controls, gently pinching at the zone seam.
    let pinch_dx = (w * 0.255).clamp(172.0, 290.0).min(max_body_dx * 0.72);
    let shoulder_dx = (pinch_dx + (max_body_dx - pinch_dx) * 0.55).min(max_body_dx);

    let smoothstep = |t: f32| {
        let u = t.clamp(0.0, 1.0);
        u * u * (3.0 - 2.0 * u)
    };
    if dx <= pinch_dx {
        // Central swell -> symmetric pinch waist (wide plateau over ±135px, smooth transition to pinch).
        let plateau_dx = (pinch_dx * 0.56).min(148.0);
        if dx <= plateau_dx {
            let t = smoothstep(dx / plateau_dx.max(1.0));
            swell_inset + (swell_inset + 1.4 - swell_inset) * t
        } else {
            let t = smoothstep((dx - plateau_dx) / (pinch_dx - plateau_dx).max(1.0));
            (swell_inset + 1.4) + (waist_inset - (swell_inset + 1.4)) * t
        }
    } else if dx <= shoulder_dx {
        let t = smoothstep((dx - pinch_dx) / (shoulder_dx - pinch_dx).max(1.0));
        waist_inset + (wing_inset - waist_inset) * t
    } else {
        wing_inset
    }
}

/// Returns `(top_y, bottom_y)` of the symmetric Infinity Ribbon silhouette in local `bar_rect`
/// coordinates at local horizontal offset `x` (resting `breath = 0.0`).
#[cfg(test)]
pub fn sculpted_wave_bounds_at(w: f32, h: f32, x: f32) -> (f32, f32) {
    let inset = infinity_ribbon_inset(w, h, x, 0.0);
    (inset, (h - inset).max(inset + 1.0))
}

impl SculptedPlaybarCacheKey {
    pub(super) fn new(size: Vec2, is_playing: bool, breath_phase: f32) -> Self {
        let breath_q = if is_playing && breath_phase.is_finite() {
            ((breath_phase.sin() * 0.5 + 0.5) * 8.0).round() as i32
        } else {
            0
        };
        Self {
            w_q: (size.x * 2.0).floor() as i32,
            h_q: (size.y * 2.0).floor() as i32,
            breath_q,
        }
    }

    pub(super) fn size(self) -> Vec2 {
        vec2(self.w_q as f32 * 0.5, self.h_q as f32 * 0.5)
    }

    pub(super) fn visible(self) -> bool {
        let size = self.size();
        size.x >= 120.0 && size.y >= 44.0
    }

    pub(super) fn top_edge(self) -> Vec<Pos2> {
        const BODY_SEGS: usize = 72;
        const HALF_CAP_SEGS: usize = 9;
        let Vec2 { x: w, y: h } = self.size();
        let mid_y = h * 0.5;
        let wing_inset = (h * 0.068).clamp(4.5, 7.0);
        let cap_ry = (mid_y - wing_inset).max(16.0);
        let cap_rx = cap_ry.min(38.0);
        let right_x = w - cap_rx;
        let breath = self.breath_q as f32 * 0.25;
        let mut edge = Vec::with_capacity(BODY_SEGS + 2 * HALF_CAP_SEGS + 1);
        let cap = |s: usize| {
            let a = FRAC_PI_2 * s as f32 / HALF_CAP_SEGS as f32;
            vec2(cap_rx * a.sin(), cap_ry * a.cos())
        };
        for s in (1..=HALF_CAP_SEGS).rev() {
            let d = cap(s);
            edge.push(pos2(cap_rx - d.x, mid_y - d.y));
        }
        for s in 0..=BODY_SEGS {
            let x = egui::lerp(cap_rx..=right_x, s as f32 / BODY_SEGS as f32);
            edge.push(pos2(x, infinity_ribbon_inset(w, h, x, breath)));
        }
        for s in 1..=HALF_CAP_SEGS {
            let d = cap(s);
            edge.push(pos2(right_x + d.x, mid_y - d.y));
        }
        edge
    }
}

/// Paints the symmetric Infinity Ribbon with a feathered edge.
pub(super) fn paint_sculpted_wave_playbar(
    painter: &Painter,
    bar_rect: Rect,
    fill: Color32,
    key: SculptedPlaybarCacheKey,
) {
    if !key.visible() {
        return;
    }
    SCULPTED_PLAYBAR_LRU.with(|cell| {
        let mut lru = cell.borrow_mut();
        let cached = lru.get_or_build(key, || {
            let rect = Rect::from_min_size(Pos2::ZERO, key.size());
            let mut boundary = key.top_edge();
            let bottom: Vec<_> = boundary[1..boundary.len() - 1]
                .iter()
                .rev()
                .map(|p| pos2(p.x, rect.height() - p.y))
                .collect();
            boundary.extend(bottom);
            finalize_clipped_boundary(rect, CornerRadius::ZERO, rect.center(), &boundary)
        });
        emit_cached_clipped_mesh(painter, bar_rect.min, cached, fill);
    });
}

/// Masks the solid and antialiased triangles against the same piecewise-linear ribbon as the fill.
pub(super) fn clip_sculpted_wave_decor(
    shape_rect: Rect,
    poly: &ShapePolygon,
    rotation: f32,
    top_edge: &[Pos2],
    height: f32,
) -> Mesh {
    let center = shape_rect.center();
    let half = shape_rect.size() * 0.5;
    let (sin, cos) = rotation.sin_cos();
    let stride = (SHAPE_POINTS / polygon_lod_points(half.max_elem() * 2.0)).max(1);
    let boundary = poly.points.iter().step_by(stride).map(|&[x, y]| {
        center + vec2(x * cos - y * sin, x * sin + y * cos) * half
    }).collect();
    let source = super::art_geometry::Polygon::new(boundary).mesh(|p| p, &[], Color32::WHITE);
    let mut clipped = Mesh::default();
    let mut visible = Vec::with_capacity(8);
    let mut scratch = Vec::with_capacity(8);

    for [a, b, c] in source.triangles() {
        let triangle = [a, b, c].map(|i| source.vertices[i as usize]);
        let left = triangle.iter().map(|v| v.pos.x).fold(f32::INFINITY, f32::min);
        let right = triangle.iter().map(|v| v.pos.x).fold(f32::NEG_INFINITY, f32::max);
        let start = top_edge.partition_point(|p| p.x < left).saturating_sub(1);

        for edge in top_edge[start..].windows(2).take_while(|edge| edge[0].x < right) {
            // Leave an interior margin for the ribbon's feather and fractional pixel positions.
            let inset = |p: Pos2| pos2(p.x, (p.y + 0.6).min(height * 0.5));
            let (tl, tr) = (inset(edge[0]), inset(edge[1]));
            let bl = pos2(tl.x, height - tl.y);
            let br = pos2(tr.x, height - tr.y);
            visible.clear();
            visible.extend(triangle.iter().map(|v| (v.pos, f32::from(v.color.a()) / 255.0)));
            for (from, to) in [(tl, tr), (tr, br), (br, bl), (bl, tl)] {
                if visible.is_empty() {
                    break;
                }
                scratch.clear();
                let distance = |p| cross2d(from, to, p);
                let (mut previous, mut previous_alpha) = *visible.last().unwrap();
                let mut dp = distance(previous);
                for &(point, alpha) in &visible {
                    let d = distance(point);
                    if (d >= 0.0) != (dp >= 0.0) {
                        let t = dp / (dp - d);
                        scratch.push((previous.lerp(point, t), egui::lerp(previous_alpha..=alpha, t)));
                    }
                    if d >= 0.0 {
                        scratch.push((point, alpha));
                    }
                    (previous, previous_alpha, dp) = (point, alpha, d);
                }
                std::mem::swap(&mut visible, &mut scratch);
            }
            if visible.len() >= 3 {
                let first = clipped.vertices.len() as u32;
                for &(pos, alpha) in &visible {
                    clipped.colored_vertex(pos, unorm_tint(Color32::WHITE, alpha));
                }
                for i in 1..visible.len() as u32 - 1 {
                    clipped.add_triangle(first, first + i, first + i + 1);
                }
            }
        }
    }
    clipped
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

/// Cached rounded-rect polygon matching `r_frac` (`corner_radius / dim`) in `[-1.0, 1.0]` box space.
fn build_rounded_rect_polygon(r_frac: f32) -> ShapePolygon {
    let r = (r_frac * 2.0).clamp(0.02, 0.99);
    let inner = 1.0 - r;
    let mut raw = Vec::with_capacity(512);
    let push_line = |pts: &mut Vec<[f32; 2]>, a: [f32; 2], b: [f32; 2], steps: usize| {
        for i in 0..steps {
            let u = i as f32 / steps as f32;
            pts.push([a[0] + (b[0] - a[0]) * u, a[1] + (b[1] - a[1]) * u]);
        }
    };
    let push_arc = |pts: &mut Vec<[f32; 2]>, c: [f32; 2], a0: f32, a1: f32, steps: usize| {
        for i in 0..steps {
            let a = a0 + (a1 - a0) * (i as f32 / steps as f32);
            pts.push([c[0] + r * a.cos(), c[1] + r * a.sin()]);
        }
    };
    push_line(&mut raw, [0.0, -1.0], [inner, -1.0], 32);
    push_arc(&mut raw, [inner, -inner], -FRAC_PI_2, 0.0, 48);
    push_line(&mut raw, [1.0, -inner], [1.0, inner], 64);
    push_arc(&mut raw, [inner, inner], 0.0, FRAC_PI_2, 48);
    push_line(&mut raw, [inner, 1.0], [-inner, 1.0], 64);
    push_arc(&mut raw, [-inner, inner], FRAC_PI_2, PI, 48);
    push_line(&mut raw, [-1.0, inner], [-1.0, -inner], 64);
    push_arc(&mut raw, [-inner, -inner], PI, PI + FRAC_PI_2, 48);
    push_line(&mut raw, [-inner, -1.0], [0.0, -1.0], 32);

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
        *dst = [a[0] + (b[0] - a[0]) * frac, a[1] + (b[1] - a[1]) * frac];
    }
    ShapePolygon { points }
}

/// Box-space `r_frac = 0.22` rounded-rect polygon matching `paint_rounded_artwork` pixel-for-pixel
/// at rest (`t = 0.0`) so hover morph transitions start with zero scale/corner snap.
pub(crate) fn hover_rest_rounded_rect_polygon() -> &'static ShapePolygon {
    static REST_POLY: OnceLock<ShapePolygon> = OnceLock::new();
    REST_POLY.get_or_init(|| build_rounded_rect_polygon(0.22))
}

/// Box-space `r_frac = 10.0 / 52.0` rounded-square polygon matching Playbar idle `CornerRadius::same(10)`.
pub(crate) fn playbar_rest_rounded_rect_polygon() -> &'static ShapePolygon {
    static PLAYBAR_REST_POLY: OnceLock<ShapePolygon> = OnceLock::new();
    PLAYBAR_REST_POLY.get_or_init(|| build_rounded_rect_polygon(10.0 / 52.0))
}

/// Paints a square cover tile that rests in `Squircle` and spring-morphs into `target_shape`
/// on hover with subtle scale-up and a centered `primary` circular play badge pop-in.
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
        && (t_clamped <= 0.002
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
        let rest_poly = if rest_shape == M3eShapeKind::Squircle {
            hover_rest_rounded_rect_polygon()
        } else {
            rest_shape.polygon()
        };
        let poly = morph_shapes(rest_poly, target_shape.polygon(), t);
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
        let badge_bg = unorm_tint(palette.primary, 0.94 * t_clamped);
        let badge_fg = unorm_tint(palette.on_primary, t_clamped);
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
    EAR_CLIP_CALL_COUNT.with(|c| c.set(c.get() + 1));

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

fn build_lod_tri_cache(lod_pts: usize) -> [Vec<[u32; 3]>; SHAPE_COUNT] {
    let stride = (SHAPE_POINTS / lod_pts).max(1);
    let mut out: [Vec<[u32; 3]>; SHAPE_COUNT] = std::array::from_fn(|_| Vec::new());
    for &kind in M3eShapeKind::ALL {
        let poly = kind.polygon();
        let pts: Vec<Pos2> = (0..lod_pts)
            .map(|i| {
                let [x, y] = poly.points[i * stride];
                pos2(x, y)
            })
            .collect();
        out[kind as usize] = ear_clip_triangulate(&pts);
    }
    out
}

fn cached_tiny_shape_triangles() -> &'static [Vec<[u32; 3]>; SHAPE_COUNT] {
    static TRI_CACHE_TINY: OnceLock<[Vec<[u32; 3]>; SHAPE_COUNT]> = OnceLock::new();
    TRI_CACHE_TINY.get_or_init(|| build_lod_tri_cache(TINY_SHAPE_POINTS))
}

fn cached_full_shape_triangles() -> &'static [Vec<[u32; 3]>; SHAPE_COUNT] {
    static TRI_CACHE_FULL: OnceLock<[Vec<[u32; 3]>; SHAPE_COUNT]> = OnceLock::new();
    TRI_CACHE_FULL.get_or_init(|| build_lod_tri_cache(SHAPE_POINTS))
}

/// Signed distance to a rounded rectangle with per-corner radii (`<= 0.0` strictly inside).
#[cfg(test)]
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
    clip_width_bits: u32,
    clip_height_bits: u32,
    corners: [u8; 4],
    rot_q: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct ClippedPolygonCacheKey {
    poly_hash_lo: u64,
    poly_hash_hi: u64,
    off_x_q: i32,
    off_y_q: i32,
    shape_w_q: i32,
    shape_h_q: i32,
    clip_width_bits: u32,
    clip_height_bits: u32,
    corners: [u8; 4],
    rot_q: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct PolygonTriCacheKey {
    poly_hash_lo: u64,
    poly_hash_hi: u64,
    lod: u16,
    half_w_q: i32,
    half_h_q: i32,
}

type ClippedMeshParts = (Vec<[f32; 2]>, Vec<[f32; 2]>, Option<[f32; 2]>, Vec<[u32; 3]>);

struct CachedMesh<T> {
    geometry: T,
    last_tick: u64,
}

pub(super) struct BoundedMeshLru<K, const MAX: usize, T = ClippedMeshParts> {
    entries: HashMap<K, CachedMesh<T>>,
    tick: u64,
}

impl<K: Copy + Eq + std::hash::Hash, const MAX: usize, T> BoundedMeshLru<K, MAX, T> {
    pub(super) fn new() -> Self {
        Self {
            entries: HashMap::with_capacity(MAX),
            tick: 0,
        }
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }

    #[cfg(test)]
    pub(super) fn clear(&mut self) {
        self.entries.clear();
        self.tick = 0;
    }

    pub(super) fn get_or_build(&mut self, key: K, build: impl FnOnce() -> T) -> &T {
        self.tick = self.tick.wrapping_add(1);
        let now_tick = self.tick;
        if self.entries.contains_key(&key) {
            let entry = self.entries.get_mut(&key).expect("checked contains_key");
            entry.last_tick = now_tick;
            return &self.entries.get(&key).expect("checked contains_key").geometry;
        }
        if self.entries.len() >= MAX {
            if let Some(evict_key) = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.last_tick)
                .map(|(key, _)| *key)
            {
                self.entries.remove(&evict_key);
            }
        }
        &self.entries
            .entry(key)
            .or_insert_with(|| CachedMesh { geometry: build(), last_tick: now_tick })
            .geometry
    }
}

thread_local! {
    static CLIPPED_SHAPE_LRU: RefCell<BoundedMeshLru<ClippedShapeCacheKey, 128, Mesh>> =
        RefCell::new(BoundedMeshLru::new());
    static CLIPPED_POLYGON_LRU: RefCell<BoundedMeshLru<ClippedPolygonCacheKey, 128, Mesh>> =
        RefCell::new(BoundedMeshLru::new());
    static POLYGON_TRI_LRU: RefCell<BoundedMeshLru<PolygonTriCacheKey, 128, Vec<[u32; 3]>>> =
        RefCell::new(BoundedMeshLru::new());
}

fn finalize_clipped_boundary(
    clip_rect: Rect,
    corner_radius: CornerRadius,
    center: Pos2,
    boundary: &[Pos2],
) -> ClippedMeshParts {
    let origin = clip_rect.min;
    let n = boundary.len();
    let star_shaped = n >= 3
        && (0..n).all(|i| {
            let a = boundary[i];
            let b = boundary[(i + 1) % n];
            cross2d(center, a, b) > 1e-2
        });
    let rel_pts: Vec<[f32; 2]> = boundary
        .iter()
        .map(|p| [p.x - origin.x, p.y - origin.y])
        .collect();
    let norm_or_zero = |v: Vec2| -> Vec2 {
        let len = v.length();
        if len > 1e-6 { v / len } else { Vec2::ZERO }
    };
    let mut rel_feather_pts = Vec::with_capacity(n);
    for i in 0..n {
        let p_prev = boundary[(i + n - 1) % n];
        let p_curr = boundary[i];
        let p_next = boundary[(i + 1) % n];
        let e0 = p_curr - p_prev;
        let e1 = p_next - p_curr;
        let n0 = norm_or_zero(vec2(e0.y, -e0.x));
        let n1 = norm_or_zero(vec2(e1.y, -e1.x));
        let mut out_n = norm_or_zero(n0 + n1);
        if out_n == Vec2::ZERO {
            out_n = norm_or_zero(p_curr - center);
        }
        let fp = clamp_inside_rounded_rect_per_corner(
            clip_rect,
            corner_radius,
            p_curr + out_n * FEATHER_PX,
        );
        rel_feather_pts.push([fp.x - origin.x, fp.y - origin.y]);
    }
    if star_shaped {
        let n_u = n as u32;
        let center_idx = 2 * n_u;
        let tris: Vec<[u32; 3]> = (0..n_u).map(|i| [center_idx, i, (i + 1) % n_u]).collect();
        (
            rel_pts,
            rel_feather_pts,
            Some([center.x - origin.x, center.y - origin.y]),
            tris,
        )
    } else {
        let tris = ear_clip_triangulate(boundary);
        (rel_pts, rel_feather_pts, None, tris)
    }
}

fn emit_cached_clipped_mesh(
    painter: &Painter,
    origin: Pos2,
    cached: &ClippedMeshParts,
    fill: Color32,
) {
    let (points, feather, center, triangles) = cached;
    if triangles.is_empty() || points.is_empty() {
        return;
    }
    let n = points.len();
    let mut mesh = Mesh::default();
    mesh.vertices
        .reserve(n * 2 + usize::from(center.is_some()));
    mesh.indices.reserve(triangles.len() * 3 + n * 6);
    for &[rx, ry] in points {
        mesh.vertices.push(Vertex {
            pos: pos2(origin.x + rx, origin.y + ry),
            uv: WHITE_UV,
            color: fill,
        });
    }
    for &[fx, fy] in feather {
        mesh.vertices.push(Vertex {
            pos: pos2(origin.x + fx, origin.y + fy),
            uv: WHITE_UV,
            color: Color32::TRANSPARENT,
        });
    }
    if let Some([cx, cy]) = *center {
        mesh.vertices.push(Vertex {
            pos: pos2(origin.x + cx, origin.y + cy),
            uv: WHITE_UV,
            color: fill,
        });
    }
    for &[a, b, c] in triangles {
        mesh.indices.extend_from_slice(&[a, b, c]);
    }
    let n_u = n as u32;
    for i in 0..n_u {
        let next = (i + 1) % n_u;
        let outer_curr = n_u + i;
        let outer_next = n_u + next;
        mesh.indices.extend_from_slice(&[i, outer_curr, outer_next]);
        mesh.indices.extend_from_slice(&[i, outer_next, next]);
    }
    painter.add(Shape::mesh(mesh));
}

fn build_clipped_mesh_geometry_from_polygon(
    clip_rect: Rect,
    shape_rect: Rect,
    poly: &ShapePolygon,
    rotation_rad: f32,
    corner_radius: CornerRadius,
) -> Mesh {
    use super::art_geometry::{Polygon, rounded_rect};

    let local_clip = Rect::from_min_size(Pos2::ZERO, clip_rect.size());
    let center = shape_rect.center() - clip_rect.min.to_vec2();
    let half = shape_rect.size() * 0.5;
    let (sin, cos) = rotation_rad.sin_cos();
    let lod = polygon_lod_points(shape_rect.width().max(shape_rect.height()));
    let stride = (SHAPE_POINTS / lod).max(1);
    let boundary = poly
        .points
        .iter()
        .step_by(stride)
        .map(|&[x, y]| {
            let rotated = vec2(x * cos - y * sin, x * sin + y * cos);
            center + rotated * half
        })
        .collect();
    let clip = rounded_rect(
        local_clip,
        [corner_radius.nw, corner_radius.ne, corner_radius.se, corner_radius.sw].map(f32::from),
    );

    // Clip the fill and fringe together, preserving concave and disconnected silhouettes.
    Polygon::new(boundary).mesh(|point| point, &clip, Color32::WHITE)
}

fn build_clipped_mesh_geometry(
    clip_rect: Rect,
    shape_rect: Rect,
    kind: M3eShapeKind,
    rotation_rad: f32,
    corner_radius: CornerRadius,
) -> Mesh {
    build_clipped_mesh_geometry_from_polygon(
        clip_rect,
        shape_rect,
        kind.polygon(),
        rotation_rad,
        corner_radius,
    )
}

/// Paints any rotated `ShapePolygon` (including live morphed shapes) clipped strictly inside
/// `(card_rect, corner_radius)`.
pub fn paint_rounded_clipped_polygon_rotated(
    painter: &Painter,
    shape_rect: Rect,
    poly: &ShapePolygon,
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
    let rot_norm = if rotation_rad.is_finite() {
        rotation_rad.rem_euclid(TAU)
    } else {
        0.0
    };
    let q_half = |v: f32| (v * 2.0).round().clamp(-32768.0, 32767.0) as i32;
    let lod = polygon_lod_points(shape_rect.width().max(shape_rect.height()));
    let stride = (SHAPE_POINTS / lod).max(1);
    let (poly_hash_lo, poly_hash_hi) = hash_polygon_lod(poly, stride);
    let key = ClippedPolygonCacheKey {
        poly_hash_lo,
        poly_hash_hi,
        off_x_q: q_half(shape_rect.center().x - clip_rect.left()),
        off_y_q: q_half(shape_rect.center().y - clip_rect.top()),
        shape_w_q: q_half(shape_rect.width()),
        shape_h_q: q_half(shape_rect.height()),
        clip_width_bits: clip_rect.width().to_bits(),
        clip_height_bits: clip_rect.height().to_bits(),
        corners: [
            corner_radius.nw,
            corner_radius.ne,
            corner_radius.sw,
            corner_radius.se,
        ],
        rot_q: (rot_norm * 1000.0).round() as i32,
    };

    CLIPPED_POLYGON_LRU.with(|cell| {
        let mut lru = cell.borrow_mut();
        let cached = lru.get_or_build(key, || {
            build_clipped_mesh_geometry_from_polygon(
                clip_rect,
                shape_rect,
                poly,
                rot_norm,
                corner_radius,
            )
        });
        if !cached.indices.is_empty() {
            let mut mesh = cached.clone();
            mesh.translate(clip_rect.min.to_vec2());
            for vertex in &mut mesh.vertices {
                if vertex.color == Color32::WHITE {
                    vertex.color = fill;
                }
            }
            painter.add(Shape::mesh(mesh));
        }
    });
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
        // A cache hit must use the same clip boundary, even after a fractional resize.
        clip_width_bits: clip_rect.width().to_bits(),
        clip_height_bits: clip_rect.height().to_bits(),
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
        if !cached.indices.is_empty() {
            let mut mesh = cached.clone();
            mesh.translate(clip_rect.min.to_vec2());
            for vertex in &mut mesh.vertices {
                if vertex.color == Color32::WHITE {
                    vertex.color = fill;
                }
            }
            painter.add(Shape::mesh(mesh));
        }
    });
}

fn build_polygon_mesh_shape(
    rect: Rect,
    poly: &ShapePolygon,
    static_kind: Option<M3eShapeKind>,
    texture_id: Option<TextureId>,
    fallback_fill: Color32,
    tint: Color32,
) -> Option<Shape> {
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return None;
    }

    let center = rect.center();
    let half_w = rect.width() * 0.5;
    let half_h = rect.height() * 0.5;
    let lod = polygon_lod_points(rect.width().max(rect.height()));
    let stride = (SHAPE_POINTS / lod).max(1);

    let (mut mesh, color, textured) = match texture_id {
        Some(tex) => (Mesh::with_texture(tex), tint, true),
        None => (Mesh::default(), fallback_fill, false),
    };

    let use_center_fan = static_kind.is_none() && poly.is_origin_star_shaped_lod(stride);
    mesh.vertices
        .reserve(2 * lod + usize::from(use_center_fan));
    mesh.indices.reserve((3 * lod) * 3);

    let mut inner_pos = [Pos2::ZERO; SHAPE_POINTS];
    let mut inner_uv = [WHITE_UV; SHAPE_POINTS];

    for i in 0..lod {
        let [px, py] = poly.points[i * stride];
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

    for i in 0..lod {
        let p_prev = inner_pos[(i + lod - 1) % lod];
        let p_curr = inner_pos[i];
        let p_next = inner_pos[(i + 1) % lod];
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

    if let Some(kind) = static_kind {
        for &[a, b, c] in kind.triangles_for_lod(lod) {
            mesh.indices.extend_from_slice(&[a, b, c]);
        }
    } else if use_center_fan {
        // O(n) center-fan fast path for star-shaped/convex polygons (zero ear-clipping).
        let center_idx = (2 * lod) as u32;
        mesh.vertices.push(Vertex {
            pos: center,
            uv: if textured { pos2(0.5, 0.5) } else { WHITE_UV },
            color,
        });
        for i in 0..lod {
            mesh.indices.extend_from_slice(&[
                center_idx,
                i as u32,
                ((i + 1) % lod) as u32,
            ]);
        }
    } else {
        let (poly_hash_lo, poly_hash_hi) = hash_polygon_lod(poly, stride);
        let q_half = |v: f32| (v * 2.0).round().clamp(-32768.0, 32767.0) as i32;
        let key = PolygonTriCacheKey {
            poly_hash_lo,
            poly_hash_hi,
            lod: lod as u16,
            half_w_q: q_half(half_w),
            half_h_q: q_half(half_h),
        };
        POLYGON_TRI_LRU.with(|cell| {
            let mut lru = cell.borrow_mut();
            let tris = lru.get_or_build(key, || ear_clip_triangulate(&inner_pos[..lod]));
            for &[a, b, c] in tris {
                mesh.indices.extend_from_slice(&[a, b, c]);
            }
        });
    }

    for i in 0..lod {
        let next_i = (i + 1) % lod;
        let curr = i as u32;
        let next = next_i as u32;
        let outer_curr = (lod + i) as u32;
        let outer_next = (lod + next_i) as u32;
        mesh.indices.extend_from_slice(&[curr, outer_curr, outer_next]);
        mesh.indices.extend_from_slice(&[curr, outer_next, next]);
    }

    Some(Shape::mesh(mesh))
}

fn paint_polygon_mesh_with_kind(
    painter: &Painter,
    rect: Rect,
    poly: &ShapePolygon,
    static_kind: Option<M3eShapeKind>,
    texture_id: Option<TextureId>,
    fallback_fill: Color32,
    tint: Color32,
) {
    if let Some(shape) =
        build_polygon_mesh_shape(rect, poly, static_kind, texture_id, fallback_fill, tint)
    {
        painter.add(shape);
    }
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
    paint_polygon_mesh_with_kind(painter, rect, poly, None, texture_id, fallback_fill, tint);
}

/// Paints a filled M3E shape inside `rect` with `1.25 px` anti-aliased feathering using the
/// statically cached `OnceLock` LOD triangulation (zero per-frame ear-clipping).
pub fn paint_filled_shape(painter: &Painter, rect: Rect, kind: M3eShapeKind, fill: Color32) {
    paint_polygon_mesh_with_kind(
        painter,
        rect,
        kind.polygon(),
        Some(kind),
        None,
        fill,
        Color32::WHITE,
    );
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TimeOfDay {
    Morning,
    Midday,
    Evening,
    Night,
}

impl TimeOfDay {
    pub(super) fn from_hour(hour: u8) -> Self {
        match hour {
            5..=10 => Self::Morning,
            11..=16 => Self::Midday,
            17..=20 => Self::Evening,
            _ => Self::Night,
        }
    }
}

/// Paints the four clean floating 2-tone M3E time-of-day weather emblems (zero halo, zero blur).
pub fn paint_time_of_day_emblem(
    painter: &Painter,
    center: Pos2,
    radius: f32,
    hour: u8,
    _badge_fill: Color32,
    icon_color: Color32,
) {
    let r = radius.max(8.0);

    match TimeOfDay::from_hour(hour) {
        TimeOfDay::Morning => {
            let horizon_y = center.y + r * 0.38;
            let sun_c = pos2(center.x, horizon_y - r * 0.17);
            let glow_dome: Vec<Pos2> = (0..=24)
                .map(|step| {
                    let (s, c) = (PI + PI * step as f32 / 24.0).sin_cos();
                    sun_c + vec2(c * r * 0.54, s * r * 0.54)
                })
                .collect();
            painter.add(Shape::convex_polygon(
                glow_dome,
                unorm_tint(icon_color, 0.24),
                Stroke::NONE,
            ));
            let dome: Vec<Pos2> = (0..=24)
                .map(|step| {
                    let (s, c) = (PI + PI * step as f32 / 24.0).sin_cos();
                    sun_c + vec2(c * r * 0.38, s * r * 0.38)
                })
                .collect();
            painter.add(Shape::convex_polygon(dome, icon_color, Stroke::NONE));
            let bar = Rect::from_center_size(
                pos2(center.x, horizon_y),
                vec2(r * 1.44, r * 0.16),
            );
            painter.rect_filled(bar, bar.height() * 0.5, icon_color);
            let ray_col = unorm_tint(icon_color, 0.78);
            let ray_hw = (r * 0.075).max(1.1);
            for deg in [-48.0_f32, 0.0, 48.0] {
                let (s, c) = (-FRAC_PI_2 + deg.to_radians()).sin_cos();
                let dir = vec2(c, s);
                paint_rounded_capsule(
                    painter,
                    sun_c + dir * (r * 0.64),
                    sun_c + dir * (r * 0.84),
                    ray_hw,
                    ray_col,
                );
            }
        }
        TimeOfDay::Midday => {
            paint_filled_shape(
                painter,
                Rect::from_center_size(center, Vec2::splat(r * 1.72)),
                M3eShapeKind::Sunny,
                unorm_tint(icon_color, 0.32),
            );
            painter.circle_filled(center, r * 0.51, icon_color);
            painter.circle_filled(
                center + vec2(-r * 0.17, -r * 0.17),
                (r * 0.12).max(1.4),
                unorm_tint(Color32::WHITE, 0.24),
            );
        }
        TimeOfDay::Evening => {
            painter.circle_filled(
                center + vec2(r * 0.28, -r * 0.24),
                r * 0.38,
                unorm_tint(icon_color, 0.46),
            );
            let base_pill = Rect::from_center_size(
                center + vec2(-r * 0.06, r * 0.26),
                vec2(r * 1.24, r * 0.36),
            );
            painter.rect_filled(base_pill, base_pill.height() * 0.5, icon_color);
            painter.circle_filled(center + vec2(-r * 0.36, r * 0.12), r * 0.24, icon_color);
            painter.circle_filled(center + vec2(-r * 0.04, -r * 0.02), r * 0.32, icon_color);
            painter.circle_filled(center + vec2(r * 0.28, r * 0.14), r * 0.22, icon_color);
        }
        TimeOfDay::Night => paint_night_emblem(painter, center, r, icon_color),
    }
}

fn paint_rounded_capsule(
    painter: &Painter,
    a: Pos2,
    b: Pos2,
    half_w: f32,
    color: Color32,
) {
    let d = b - a;
    let len = d.length();
    if len <= 1e-3 || half_w <= 0.1 {
        return;
    }
    let base_ang = d.y.atan2(d.x);
    let mut pts = Vec::with_capacity(18);
    for step in 0..=8 {
        let ang = base_ang - FRAC_PI_2 + PI * (step as f32 / 8.0);
        let (s, c) = ang.sin_cos();
        pts.push(b + vec2(c * half_w, s * half_w));
    }
    for step in 0..=8 {
        let ang = base_ang + FRAC_PI_2 + PI * (step as f32 / 8.0);
        let (s, c) = ang.sin_cos();
        pts.push(a + vec2(c * half_w, s * half_w));
    }
    painter.add(Shape::convex_polygon(pts, color, Stroke::NONE));
}

fn cached_four_point_star() -> &'static [Vec2; 32] {
    static STAR: OnceLock<[Vec2; 32]> = OnceLock::new();
    STAR.get_or_init(|| {
        let tips = [vec2(0.0, -1.0), vec2(1.0, 0.0), vec2(0.0, 1.0), vec2(-1.0, 0.0)];
        let controls = [vec2(0.24, -0.24), vec2(0.24, 0.24), vec2(-0.24, 0.24), vec2(-0.24, -0.24)];
        let curves: [CubicBezier; 4] = std::array::from_fn(|seg| {
            let p0 = tips[seg];
            let p3 = tips[(seg + 1) % 4];
            let control = controls[seg];
            CubicBezier {
                p0: [p0.x, p0.y],
                p1: (p0 + (control - p0) * 0.72).into(),
                p2: (p3 + (control - p3) * 0.72).into(),
                p3: [p3.x, p3.y],
            }
        });
        std::array::from_fn(|i| curves[i / 8].eval((i % 8) as f32 / 8.0).into())
    })
}

fn paint_four_point_star(painter: &Painter, star_c: Pos2, sr: f32, star_color: Color32) {
    let stride = if sr <= 48.0 { 2 } else { 1 };
    let ring: Vec<_> = cached_four_point_star().iter().step_by(stride)
        .map(|&point| star_c + point * sr).collect();
    let rn = ring.len();
    let mut star_mesh = Mesh::default();
    star_mesh.vertices.reserve(2 * rn + 1);
    for &pt in &ring {
        star_mesh.vertices.push(Vertex {
            pos: pt,
            uv: WHITE_UV,
            color: star_color,
        });
    }
    for &pt in &ring {
        let out_dir = (pt - star_c).normalized();
        star_mesh.vertices.push(Vertex {
            pos: pt + out_dir * 0.9,
            uv: WHITE_UV,
            color: Color32::TRANSPARENT,
        });
    }
    let c_idx = (2 * rn) as u32;
    star_mesh.vertices.push(Vertex {
        pos: star_c,
        uv: WHITE_UV,
        color: star_color,
    });
    let rn_u = rn as u32;
    for i in 0..rn_u {
        let next = (i + 1) % rn_u;
        let oc = rn_u + i;
        let on = rn_u + next;
        star_mesh.indices.extend_from_slice(&[c_idx, i, next]);
        star_mesh
            .indices
            .extend_from_slice(&[i, oc, on, i, on, next]);
    }
    painter.add(Shape::mesh(star_mesh));
}

type CrescentGeometry = (Vec<Vec2>, Vec<Vec2>, Vec<[u32; 3]>);

fn cached_night_crescent() -> &'static CrescentGeometry {
    static CRESCENT: OnceLock<CrescentGeometry> = OnceLock::new();
    CRESCENT.get_or_init(|| {
        let outer_r = 0.54_f32;
        let inner_r = outer_r * 0.80;
        let d = outer_r * 0.50;
        let ix = (outer_r * outer_r + d * d - inner_r * inner_r) / (2.0 * d);
        let iy = (outer_r * outer_r - ix * ix).max(0.0).sqrt();
        let a0 = iy.atan2(ix);
        let b_top = (-iy).atan2(ix - d);
        let b_bot = iy.atan2(ix - d) - TAU;
        let (st, ct) = (-0.68_f32).sin_cos();
        let xform = |lx: f32, ly: f32| vec2(lx * ct - ly * st, lx * st + ly * ct);

        let mut unit_pts = Vec::with_capacity(36);
        for step in 0..=20 {
            let ang = a0 + (TAU - 2.0 * a0) * (step as f32 / 20.0);
            let (s, c) = ang.sin_cos();
            unit_pts.push(xform(c * outer_r, s * outer_r));
        }
        for step in 1..16 {
            let ang = b_top + (b_bot - b_top) * (step as f32 / 16.0);
            let (s, c) = ang.sin_cos();
            unit_pts.push(xform(d + c * inner_r, s * inner_r));
        }
        let cn = unit_pts.len();
        let mut unit_normals = Vec::with_capacity(cn);
        for i in 0..cn {
            let p_prev = unit_pts[(i + cn - 1) % cn];
            let p_curr = unit_pts[i];
            let p_next = unit_pts[(i + 1) % cn];
            let e0 = p_curr - p_prev;
            let e1 = p_next - p_curr;
            let n0 = vec2(e0.y, -e0.x).normalized();
            let n1 = vec2(e1.y, -e1.x).normalized();
            unit_normals.push((n0 + n1).normalized());
        }
        let unit_pos: Vec<Pos2> = unit_pts.iter().map(|&v| Pos2::ZERO + v).collect();
        let tris = ear_clip_triangulate(&unit_pos);
        (unit_pts, unit_normals, tris)
    })
}

fn paint_night_emblem(painter: &Painter, center: Pos2, r: f32, icon_color: Color32) {
    // True concave crescent polygon (zero background cutout circle / halo artifacts).
    let moon_c = pos2(center.x - r * 0.10, center.y + r * 0.04);
    let (unit_pts, unit_normals, tris) = cached_night_crescent();
    let cn = unit_pts.len();
    if r > 0.0 && r.is_finite() && !tris.is_empty() && cn >= 3 {
        let mut moon_mesh = Mesh::default();
        moon_mesh.vertices.reserve(2 * cn);
        moon_mesh.indices.reserve(tris.len() * 3 + cn * 6);
        for &u in unit_pts {
            moon_mesh.vertices.push(Vertex {
                pos: moon_c + u * r,
                uv: WHITE_UV,
                color: icon_color,
            });
        }
        for (&u, &out_n) in unit_pts.iter().zip(unit_normals) {
            moon_mesh.vertices.push(Vertex {
                pos: moon_c + u * r + out_n * 0.75,
                uv: WHITE_UV,
                color: Color32::TRANSPARENT,
            });
        }
        for &[a, b, c] in tris {
            moon_mesh.indices.extend_from_slice(&[a, b, c]);
        }
        let cn_u = cn as u32;
        for i in 0..cn_u {
            let next = (i + 1) % cn_u;
            let oc = cn_u + i;
            let on = cn_u + next;
            moon_mesh
                .indices
                .extend_from_slice(&[i, oc, on, i, on, next]);
        }
        painter.add(Shape::mesh(moon_mesh));
    }

    // Smooth cubic-Bézier 4-point star sparkles with AA feather ring.
    paint_four_point_star(
        painter,
        pos2(center.x + r * 0.38, center.y - r * 0.30),
        (r * 0.25).max(3.0),
        unorm_tint(icon_color, 0.82),
    );
    paint_four_point_star(
        painter,
        pos2(center.x + r * 0.56, center.y + r * 0.14),
        (r * 0.13).max(2.0),
        unorm_tint(icon_color, 0.48),
    );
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

#[derive(Clone, Copy)]
struct PointNRound {
    o: [f32; 2],
    r: CornerRounding,
}

impl PointNRound {
    const fn new(x: f32, y: f32, r: CornerRounding) -> Self {
        Self { o: [x, y], r }
    }
}

// Rotates or reflects the source section, carrying its corner rounding with each point.
fn do_repeat(
    points: &[PointNRound],
    reps: usize,
    center: [f32; 2],
    mirroring: bool,
) -> Vec<PointNRound> {
    let [cx, cy] = center;
    if !mirroring {
        let mut repeated = Vec::with_capacity(reps * points.len());
        for rep in 0..reps {
            let angle = (rep as f32 * 360.0 / reps as f32).to_radians();
            let (sin, cos) = angle.sin_cos();
            for &PointNRound { o: [x, y], r } in points {
                let dx = x - cx;
                let dy = y - cy;
                repeated.push(PointNRound::new(
                    dx * cos - dy * sin + cx,
                    dx * sin + dy * cos + cy,
                    r,
                ));
            }
        }
        return repeated;
    }

    let (angles, distances): (Vec<_>, Vec<_>) = points
        .iter()
        .map(|point| {
            let [x, y] = point.o;
            let dx = x - cx;
            let dy = y - cy;
            (dy.atan2(dx).to_degrees(), dx.hypot(dy))
        })
        .unzip();
    let actual_reps = reps * 2;
    let section_angle = 360.0 / actual_reps as f32;
    let mut repeated = Vec::with_capacity(reps * (2 * points.len() - 1));
    for rep in 0..actual_reps {
        let reflected = rep % 2 != 0;
        for index in 0..points.len() {
            let i = if reflected {
                points.len() - 1 - index
            } else {
                index
            };
            // The next section supplies the reflected copy of its first point.
            if reflected && i == 0 {
                continue;
            }
            let angle = if reflected {
                section_angle - angles[i] + 2.0 * angles[0]
            } else {
                angles[i]
            };
            let (sin, cos) = (section_angle * rep as f32 + angle).to_radians().sin_cos();
            repeated.push(PointNRound::new(
                cx + distances[i] * cos,
                cy + distances[i] * sin,
                points[i].r,
            ));
        }
    }
    repeated
}

fn custom_polygon(points: &[PointNRound], reps: usize, mirroring: bool) -> RoundedPolygon {
    let (vertices, rounding) = do_repeat(points, reps, [0.5, 0.5], mirroring)
        .into_iter()
        .map(|point| ([point.o[0] - 0.5, point.o[1] - 0.5], point.r))
        .unzip();
    RoundedPolygon { vertices, rounding }
}

fn rectangle(width: f32, height: f32, rounding: &[CornerRounding; 4]) -> RoundedPolygon {
    let x = width * 0.5;
    let y = height * 0.5;
    // AndroidX starts with the two bottom corners, then the two top corners.
    RoundedPolygon::from_vertices(&[[x, y], [-x, y], [-x, -y], [x, -y]], rounding)
}

fn build_shape_polygon(kind: M3eShapeKind) -> ShapePolygon {
    const ROUND_15: CornerRounding = CornerRounding::new(0.15, 0.0);
    const ROUND_20: CornerRounding = CornerRounding::new(0.20, 0.0);
    const ROUND_30: CornerRounding = CornerRounding::new(0.30, 0.0);
    const ROUND_50: CornerRounding = CornerRounding::new(0.50, 0.0);
    const ROUND_100: CornerRounding = CornerRounding::new(1.0, 0.0);
    const UNROUNDED: CornerRounding = CornerRounding::UNROUNDED;

    let rounded = |x, y, radius| PointNRound::new(x, y, CornerRounding::new(radius, 0.0));
    let smooth =
        |x, y, radius, smoothing| PointNRound::new(x, y, CornerRounding::new(radius, smoothing));
    let point = |x, y| PointNRound::new(x, y, UNROUNDED);

    // MaterialShapes.kt geometry, sampled with BONG's unit-radius morph convention.
    let polygon = match kind {
        M3eShapeKind::Circle => return resample_uniform(&sample_polar(|_| 1.0)),
        M3eShapeKind::Square => rectangle(1.0, 1.0, &[ROUND_30; 4]),
        M3eShapeKind::Slanted => custom_polygon(
            &[
                smooth(0.926, 0.970, 0.189, 0.811),
                smooth(-0.021, 0.967, 0.187, 0.057),
            ],
            2,
            false,
        ),
        M3eShapeKind::Arch => {
            let mut polygon = RoundedPolygon::regular(4, 1.0, ROUND_20, -3.0 * FRAC_PI_4);
            polygon.rounding[..2].fill(ROUND_100);
            polygon
        }
        M3eShapeKind::Fan => custom_polygon(
            &[
                smooth(1.004, 1.000, 0.148, 0.417),
                rounded(0.000, 1.000, 0.151),
                rounded(0.000, -0.003, 0.148),
                rounded(0.978, 0.020, 0.803),
            ],
            1,
            false,
        ),
        M3eShapeKind::Arrow => custom_polygon(
            &[
                rounded(0.500, 0.892, 0.313),
                rounded(-0.216, 1.050, 0.207),
                smooth(0.499, -0.160, 0.215, 1.000),
                rounded(1.225, 1.060, 0.211),
            ],
            1,
            false,
        ),
        M3eShapeKind::SemiCircle => {
            rectangle(1.6, 1.0, &[ROUND_20, ROUND_20, ROUND_100, ROUND_100])
        }
        M3eShapeKind::Oval => {
            let (sin, cos) = (-FRAC_PI_4).sin_cos();
            let mut raw = sample_polar(|_| 1.0);
            for [x, y] in &mut raw {
                let scaled_y = *y * 0.64;
                [*x, *y] = [*x * cos - scaled_y * sin, *x * sin + scaled_y * cos];
            }
            let mut raw = raw.to_vec();
            reindex_to_top(&mut raw);
            return resample_uniform(&raw);
        }
        M3eShapeKind::Pill => custom_polygon(
            &[
                rounded(0.961, 0.039, 0.426),
                point(1.001, 0.428),
                PointNRound::new(1.000, 0.609, ROUND_100),
            ],
            2,
            true,
        ),
        M3eShapeKind::Triangle => RoundedPolygon::regular(3, 1.0, ROUND_20, -FRAC_PI_2),
        M3eShapeKind::Diamond => custom_polygon(
            &[
                smooth(0.500, 1.096, 0.151, 0.524),
                rounded(0.040, 0.500, 0.159),
            ],
            2,
            false,
        ),
        M3eShapeKind::ClamShell => custom_polygon(
            &[
                rounded(0.171, 0.841, 0.159),
                rounded(-0.020, 0.500, 0.140),
                rounded(0.170, 0.159, 0.159),
            ],
            2,
            false,
        ),
        M3eShapeKind::Pentagon => custom_polygon(
            &[
                rounded(0.500, -0.009, 0.172),
                rounded(1.030, 0.365, 0.164),
                rounded(0.828, 0.970, 0.169),
            ],
            1,
            true,
        ),
        M3eShapeKind::Gem => custom_polygon(
            &[
                smooth(0.499, 1.023, 0.241, 0.778),
                rounded(-0.005, 0.792, 0.208),
                rounded(0.073, 0.258, 0.228),
                rounded(0.433, 0.000, 0.491),
            ],
            1,
            true,
        ),
        M3eShapeKind::Sunny => RoundedPolygon::star(8, 1.0, 0.8, ROUND_15, ROUND_15),
        M3eShapeKind::VerySunny => custom_polygon(
            &[rounded(0.500, 1.080, 0.085), rounded(0.358, 0.843, 0.085)],
            8,
            false,
        ),
        M3eShapeKind::Cookie4 => custom_polygon(
            &[rounded(1.237, 1.236, 0.258), rounded(0.500, 0.918, 0.233)],
            4,
            false,
        ),
        M3eShapeKind::Cookie6Sided => custom_polygon(
            &[rounded(0.723, 0.884, 0.394), rounded(0.500, 1.099, 0.398)],
            6,
            false,
        ),
        M3eShapeKind::Cookie7 => RoundedPolygon::star(7, 1.0, 0.75, ROUND_50, ROUND_50),
        M3eShapeKind::Cookie9 => RoundedPolygon::star(9, 1.0, 0.80, ROUND_50, ROUND_50),
        M3eShapeKind::Cookie12 => RoundedPolygon::star(12, 1.0, 0.80, ROUND_50, ROUND_50),
        M3eShapeKind::Ghostish => custom_polygon(
            &[
                PointNRound::new(0.500, 0.0, ROUND_100),
                PointNRound::new(1.0, 0.0, ROUND_100),
                smooth(1.0, 1.140, 0.254, 0.106),
                rounded(0.575, 0.906, 0.253),
            ],
            1,
            true,
        ),
        M3eShapeKind::Clover4 => custom_polygon(
            &[point(0.500, 0.074), rounded(0.725, -0.099, 0.476)],
            4,
            true,
        ),
        M3eShapeKind::Clover8 => custom_polygon(
            &[point(0.500, 0.036), rounded(0.758, -0.101, 0.209)],
            8,
            false,
        ),
        M3eShapeKind::Burst => custom_polygon(
            &[rounded(0.500, -0.006, 0.006), rounded(0.592, 0.158, 0.006)],
            12,
            false,
        ),
        M3eShapeKind::SoftBurst => custom_polygon(
            &[rounded(0.193, 0.277, 0.053), rounded(0.176, 0.055, 0.053)],
            10,
            false,
        ),
        M3eShapeKind::Boom => custom_polygon(
            &[rounded(0.457, 0.296, 0.007), rounded(0.500, -0.051, 0.007)],
            15,
            false,
        ),
        M3eShapeKind::SoftBoom => custom_polygon(
            &[
                point(0.733, 0.454),
                rounded(0.839, 0.437, 0.532),
                smooth(0.949, 0.449, 0.439, 1.000),
                rounded(0.998, 0.478, 0.174),
            ],
            16,
            true,
        ),
        M3eShapeKind::Flower => custom_polygon(
            &[
                point(0.370, 0.187),
                rounded(0.416, 0.049, 0.381),
                rounded(0.479, 0.001, 0.095),
            ],
            8,
            true,
        ),
        M3eShapeKind::Puffy => custom_polygon(
            &[
                point(0.500, 0.053),
                rounded(0.545, -0.040, 0.405),
                rounded(0.670, -0.035, 0.426),
                rounded(0.717, 0.066, 0.574),
                point(0.722, 0.128),
                rounded(0.777, 0.002, 0.360),
                rounded(0.914, 0.149, 0.660),
                rounded(0.926, 0.289, 0.660),
                point(0.881, 0.346),
                rounded(0.940, 0.344, 0.126),
                rounded(1.003, 0.437, 0.255),
            ],
            2,
            true,
        ),
        M3eShapeKind::PuffyDiamond => custom_polygon(
            &[
                rounded(0.870, 0.130, 0.146),
                point(0.818, 0.357),
                rounded(1.000, 0.332, 0.853),
            ],
            4,
            true,
        ),
        M3eShapeKind::PixelCircle => custom_polygon(
            &[
                point(0.500, 0.000),
                point(0.704, 0.000),
                point(0.704, 0.065),
                point(0.843, 0.065),
                point(0.843, 0.148),
                point(0.926, 0.148),
                point(0.926, 0.296),
                point(1.000, 0.296),
            ],
            2,
            true,
        ),
        M3eShapeKind::PixelTriangle => custom_polygon(
            &[
                point(0.110, 0.500),
                point(0.113, 0.000),
                point(0.287, 0.000),
                point(0.287, 0.087),
                point(0.421, 0.087),
                point(0.421, 0.170),
                point(0.560, 0.170),
                point(0.560, 0.265),
                point(0.674, 0.265),
                point(0.675, 0.344),
                point(0.789, 0.344),
                point(0.789, 0.439),
                point(0.888, 0.439),
            ],
            1,
            true,
        ),
        M3eShapeKind::Bun => custom_polygon(
            &[
                point(0.796, 0.500),
                PointNRound::new(0.853, 0.518, ROUND_100),
                PointNRound::new(0.992, 0.631, ROUND_100),
                PointNRound::new(0.968, 1.000, ROUND_100),
            ],
            2,
            true,
        ),
        M3eShapeKind::Heart => custom_polygon(
            &[
                rounded(0.500, 0.268, 0.016),
                rounded(0.792, -0.066, 0.958),
                PointNRound::new(1.064, 0.276, ROUND_100),
                rounded(0.501, 0.946, 0.129),
            ],
            1,
            true,
        ),
        M3eShapeKind::Squircle => {
            return resample_uniform(
                &RoundedPolygon::regular(
                    4,
                    1.0,
                    CornerRounding::new(0.46, 0.70),
                    -FRAC_PI_2 + std::f32::consts::FRAC_PI_4,
                )
                .sample_dense(20),
            );
        }
        M3eShapeKind::Hexagon => {
            return resample_uniform(
                &RoundedPolygon::regular(6, 1.0, CornerRounding::new(0.28, 0.45), -FRAC_PI_2)
                    .sample_dense(20),
            );
        }
    };
    let mut raw = polygon.sample_dense(24);
    if kind == M3eShapeKind::Puffy {
        for point in &mut raw {
            point[1] *= 0.742;
        }
    }
    resample_uniform(&raw)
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
    fn backdrop_morph_endpoint_matches_static_geometry_in_both_orientations() {
        let ctx = egui::Context::default();
        let palette = generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let viewport = Rect::from_min_size(pos2(12.0, 36.0), vec2(700.0, 480.0));
        let rect = super::super::backdrop_cache::overscan_rect(viewport, 1.10);
        let from = 0;
        for flip in [false, true] {
            let target = (1..100).find(|&seed| resolve_opaque_backdrop_params(seed).flip_x == flip).unwrap();
            let frame = ctx.run(egui::RawInput::default(), |ctx| {
                let painter = ctx.layer_painter(egui::LayerId::background());
                paint_morphed_opaque_hct_backdrop(
                    &painter, rect, viewport, &palette, from, target, 1.0, 0,
                );
            });
            let morphed = frame.shapes.into_iter().filter_map(|shape| match shape.shape {
                Shape::Mesh(mesh) => Some(mesh),
                _ => None,
            }).collect::<Vec<_>>();
            // Compare the live endpoint against the static builder with the same clip.
            use super::super::art_geometry::{Polygon, rounded_rect};
            let (_, static_layers) = build_opaque_backdrop_layers(rect, &palette, target);
            let clip = rounded_rect(viewport, [0.0; 4]);
            let expected = static_layers.into_iter().map(|layer| {
                Polygon::new(layer.points).mesh(|point| point, &clip, layer.color)
            }).filter(|mesh| !mesh.indices.is_empty()).collect::<Vec<_>>();
            assert_eq!(morphed.len(), expected.len());
            for (actual, expected) in morphed.iter().zip(expected) {
                assert_eq!(actual.as_ref(), &expected);
            }
        }
    }

    #[test]
    fn backdrop_flip_morph_keeps_waves_full_width_and_spins_both_blob_groups() {
        let viewport = Rect::from_min_size(pos2(12.0, 36.0), vec2(1000.0, 600.0));
        let (origin, scale) = backdrop_cover(viewport);
        let unflipped = resolve_opaque_backdrop_params(0);
        let flipped = (1..100)
            .map(resolve_opaque_backdrop_params)
            .find(|p| p.flip_x && p.tier_count == 4)
            .unwrap();
        let c0 = [Color32::from_rgb(55, 70, 94); 8];
        let c1 = [Color32::from_rgb(82, 63, 91); 8];

        for (from, to) in [(unflipped, flipped), (flipped, unflipped)] {
            let mut layers = morph_backdrop_geometry(from, to, c0, c1, 0.5, viewport.width() / scale);
            map_backdrop_layers(&mut layers, origin, scale);

            for wave in &layers[1..=2] {
                let bounds = Rect::from_points(&wave.points);
                assert!(bounds.left() <= viewport.left() && bounds.right() >= viewport.right());
                assert_eq!(wave.color, mix_backdrop_tones(c0[1], c1[1], 0.5));
            }

            let static_blobs = [from, to].into_iter().flat_map(|p| {
                backdrop_blob_layers(p, p, 0.0, [Color32::WHITE; 3], BackdropBlobMotion::REST)
            });
            let remaining = (5.0_f32 / 9.0).powi(3);
            let expected_turns = [34.0, 48.0, -28.0, 68.0 * remaining, 96.0 * remaining, -56.0 * remaining];
            let chord = |layer: &OpaqueBackdropLayer| layer.points[8] - layer.points[0];
            let moving_blobs = &layers[layers.len() - 6..];
            for ((moving, rest), expected) in moving_blobs.iter().zip(static_blobs).zip(expected_turns) {
                let a = chord(&rest);
                let b = chord(moving);
                let turn = (a.x * b.y - a.y * b.x).atan2(a.dot(b)).to_degrees();
                assert!((turn - expected).abs() < 0.01, "expected {expected}°, got {turn}°");
            }
        }
    }

    #[test]
    fn smooth_shape_contours_bound_the_turn_per_resampled_vertex() {
        for &kind in M3eShapeKind::ALL {
            let contour = &kind.polygon().points;
            let mut max_turn = 0.0_f32;
            for i in 0..SHAPE_POINTS {
                let [ax, ay] = contour[(i + SHAPE_POINTS - 1) % SHAPE_POINTS];
                let [bx, by] = contour[i];
                let [cx, cy] = contour[(i + 1) % SHAPE_POINTS];
                let incoming = vec2(bx - ax, by - ay);
                let outgoing = vec2(cx - bx, cy - by);
                let cross = incoming.x * outgoing.y - incoming.y * outgoing.x;
                let turn = cross.abs().atan2(incoming.dot(outgoing)).to_degrees();
                max_turn = max_turn.max(turn);
            }
            match kind {
                // These definitions have unrounded or very small-radius corners.
                M3eShapeKind::Clover4
                | M3eShapeKind::Clover8
                | M3eShapeKind::Flower
                | M3eShapeKind::Puffy
                | M3eShapeKind::Burst
                | M3eShapeKind::Boom
                | M3eShapeKind::SoftBoom
                | M3eShapeKind::PuffyDiamond
                | M3eShapeKind::PixelCircle
                | M3eShapeKind::PixelTriangle
                | M3eShapeKind::Bun
                | M3eShapeKind::Heart => {
                    assert!(
                        max_turn > 28.0,
                        "{kind:?} lost its tight corners: {max_turn}"
                    );
                }
                _ => assert!(max_turn <= 28.0, "{kind:?} contour turn {max_turn}"),
            }
        }
    }

    #[test]
    fn all_37_shapes_have_240_finite_points_unit_radius_cw_winding_and_top_phase() {
        const { assert!(SHAPE_POINTS == 240) };
        const { assert!(M3eShapeKind::ALL.len() == 37) };

        for &kind in M3eShapeKind::ALL {
            let poly = kind.polygon();
            assert_eq!(poly.points.len(), SHAPE_POINTS);

            let mut max_r = 0.0_f32;
            for (idx, &[x, y]) in poly.points.iter().enumerate() {
                assert!(
                    x.is_finite() && y.is_finite(),
                    "{kind:?} point {idx} not finite: ({x}, {y})"
                );
                max_r = max_r.max(x.hypot(y));
            }
            assert!(
                (0.99..=1.01).contains(&max_r),
                "{kind:?} max radius {max_r}"
            );
            assert_simple_contour(kind, &poly.points);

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

            // Chords that cross sharp corners can be shorter than their contour arcs.
            let chords: [f32; SHAPE_POINTS] = std::array::from_fn(|i| {
                let a = poly.points[i];
                let b = poly.points[(i + 1) % SHAPE_POINTS];
                (b[0] - a[0]).hypot(b[1] - a[1])
            });
            let max_seg = chords.iter().copied().fold(0.0, f32::max);
            let short_chords = chords.iter().filter(|&&d| d < max_seg / 1.25).count();
            assert!(
                short_chords <= SHAPE_POINTS / 8 && chords.iter().all(|&d| d > 1e-6),
                "{kind:?} non-uniform resampling: {short_chords} short chords"
            );
        }
    }

    fn assert_simple_contour(kind: M3eShapeKind, contour: &[[f32; 2]]) {
        let orient = |[ax, ay]: [f32; 2], [bx, by]: [f32; 2], [cx, cy]: [f32; 2]| {
            let (ax, ay) = (f64::from(ax), f64::from(ay));
            (f64::from(bx) - ax) * (f64::from(cy) - ay)
                - (f64::from(by) - ay) * (f64::from(cx) - ax)
        };
        let ranges_overlap =
            |a: f32, b: f32, c: f32, d: f32| a.min(b) <= c.max(d) && c.min(d) <= a.max(b);
        let n = contour.len();
        for (i, &a) in contour.iter().enumerate() {
            let b = contour[(i + 1) % n];
            for j in (i + 2)..(if i == 0 { n - 1 } else { n }) {
                let c = contour[j];
                let d = contour[(j + 1) % n];
                let intersects = ranges_overlap(a[0], b[0], c[0], d[0])
                    && ranges_overlap(a[1], b[1], c[1], d[1])
                    && orient(a, b, c) * orient(a, b, d) <= 0.0
                    && orient(c, d, a) * orient(c, d, b) <= 0.0;
                assert!(!intersects, "{kind:?} edges {i} and {j} intersect");
            }
        }
    }

    #[test]
    fn sharp_shape_peaks_are_uniform_at_playbar_lod_and_full_resolution() {
        for lod in [polygon_lod_points(88.0), SHAPE_POINTS] {
            let stride = SHAPE_POINTS / lod;
            for (kind, expected_peaks) in [
                (M3eShapeKind::Boom, 15),
                (M3eShapeKind::SoftBoom, 16),
                (M3eShapeKind::Burst, 12),
                (M3eShapeKind::Flower, 8),
            ] {
                let radii: Vec<_> = kind
                    .polygon()
                    .points
                    .iter()
                    .step_by(stride)
                    .map(|&[x, y]| x.hypot(y))
                    .collect();
                let peaks: Vec<_> = (0..lod)
                    .filter(|&i| {
                        radii[i] > radii[(i + lod - 1) % lod] && radii[i] >= radii[(i + 1) % lod]
                    })
                    .map(|i| radii[i])
                    .collect();
                assert_eq!(peaks.len(), expected_peaks, "{kind:?} at LOD {lod}");
                let min = peaks.iter().copied().fold(f32::INFINITY, f32::min);
                let max = peaks.iter().copied().fold(0.0, f32::max);
                assert!(max - min <= 0.02, "{kind:?} at LOD {lod}: {peaks:?}");
            }
        }
    }

    #[test]
    fn material_shapes_have_the_expected_lobes_and_clefts() {
        for (kind, expected_peaks, max_cleft_ratio) in [
            (M3eShapeKind::Flower, 8, 0.72),
            (M3eShapeKind::Cookie6Sided, 6, 1.0),
            (M3eShapeKind::Clover4, 4, 0.90),
            (M3eShapeKind::Clover8, 8, 0.90),
            (M3eShapeKind::VerySunny, 8, 1.0),
            (M3eShapeKind::Burst, 12, 1.0),
            (M3eShapeKind::Boom, 15, 1.0),
            (M3eShapeKind::SoftBoom, 16, 1.0),
        ] {
            let radii = kind.polygon().points.map(|[x, y]| x.hypot(y));
            let peaks = (0..SHAPE_POINTS)
                .filter(|&i| {
                    radii[i] > radii[(i + SHAPE_POINTS - 1) % SHAPE_POINTS]
                        && radii[i] >= radii[(i + 1) % SHAPE_POINTS]
                })
                .count();
            let min_r = radii.iter().copied().fold(f32::INFINITY, f32::min);
            let max_r = radii.iter().copied().fold(0.0, f32::max);
            assert_eq!(peaks, expected_peaks, "{kind:?} radial peaks");
            assert!(
                min_r / max_r < max_cleft_ratio,
                "{kind:?} cleft ratio {}",
                min_r / max_r
            );
        }

        let bounds = Rect::from_points(
            &M3eShapeKind::Puffy
                .polygon()
                .points
                .map(|[x, y]| pos2(x, y)),
        );
        assert!(
            bounds.width() > bounds.height() * 1.15,
            "Puffy bounds {bounds:?}"
        );
    }

    #[test]
    fn large_adjacent_rounding_cuts_share_an_edge_proportionally() {
        let polygon = rectangle(
            1.0,
            1.6,
            &[
                CornerRounding::new(1.0, 0.0),
                CornerRounding::new(0.5, 0.0),
                CornerRounding::UNROUNDED,
                CornerRounding::UNROUNDED,
            ],
        );
        let cubics = polygon.to_cubics();
        let bottom_right_cut = polygon.vertices[0][0] - cubics[0].p3[0];
        let bottom_left_cut = cubics[2].p0[0] - polygon.vertices[1][0];
        assert!((bottom_right_cut / bottom_left_cut - 2.0).abs() < 1e-5);
        assert!((0.99..=1.0).contains(&(bottom_right_cut + bottom_left_cut)));
        assert_simple_contour(M3eShapeKind::SemiCircle, &polygon.sample_dense(24));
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
                paint_m3e_backdrop(
                    ui.painter(),
                    rect,
                    &palette,
                    M3eBackdropPreset::Editorial,
                    0,
                );
            });
        });

        let mut textured_found = false;
        let mut mesh_count = 0usize;
        for clipped in &output.shapes {
            if let Shape::Mesh(mesh) = &clipped.shape {
                mesh_count += 1;
                for &idx in &mesh.indices {
                    assert!((idx as usize) < mesh.vertices.len());
                }
                if mesh.texture_id == tex_id {
                    textured_found = true;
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
        assert!(mesh_count >= 5, "expected textured + fallback + backdrop meshes, got {mesh_count}");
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
                let mut sx = 0.0_f32;
                let mut sy = 0.0_f32;
                for &[x, y] in &morphed.points {
                    sx += x;
                    sy += y;
                }
                let lcx = sx / SHAPE_POINTS as f32;
                let lcy = sy / SHAPE_POINTS as f32;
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
                paint_m3e_backdrop(
                    ui.painter(),
                    viewport,
                    &palette,
                    M3eBackdropPreset::Editorial,
                    0,
                );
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
                        assert!(
                            v.color.a() == 255 || v.color == Color32::TRANSPARENT,
                            "opaque backdrop must have zero semi-transparent fills, got {:?}",
                            v.color
                        );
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
        assert_eq!(mesh_count, 7, "canonical Bản 1 must emit 7 solid layers over base");
        assert_eq!(dash_lines, 0, "opaque Bản 1 backdrop must emit 0 dashed contour paths");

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
    fn official_decor_catalog_matches_material_shapes() {
        assert_eq!(OFFICIAL_M3E_SHAPES.len(), 35);
        let official = OFFICIAL_M3E_SHAPES
            .into_iter()
            .collect::<std::collections::HashSet<_>>();
        let expected = M3eShapeKind::ALL
            .iter()
            .copied()
            .filter(|kind| !matches!(kind, M3eShapeKind::Squircle | M3eShapeKind::Hexagon))
            .collect();
        assert_eq!(official, expected);
    }

    #[test]
    fn ear_clipping_triangulates_concave_shapes_without_folding() {
        for kind in [
            M3eShapeKind::Heart,
            M3eShapeKind::Arrow,
            M3eShapeKind::Ghostish,
            M3eShapeKind::Boom,
            M3eShapeKind::SoftBoom,
            M3eShapeKind::PixelCircle,
            M3eShapeKind::PixelTriangle,
            M3eShapeKind::Bun,
            M3eShapeKind::Fan,
        ] {
            let poly = kind.polygon();
            let pts: Vec<Pos2> = poly.points.iter().map(|&[x, y]| pos2(x, y)).collect();
            let tris = ear_clip_triangulate(&pts);
            assert_eq!(tris.len(), SHAPE_POINTS - 2, "{kind:?} triangle count mismatch");
            let edges: Vec<_> = (0..pts.len()).map(|i| (i, (i + 1) % pts.len())).collect();
            for (edge_idx, &(ia, ib)) in edges.iter().enumerate() {
                for &(ic, id) in &edges[edge_idx + 1..] {
                    if ib == ic || ia == id {
                        continue;
                    }
                    let (a, b, c, d) = (pts[ia], pts[ib], pts[ic], pts[id]);
                    assert!(
                        cross2d(a, b, c) * cross2d(a, b, d) >= 0.0
                            || cross2d(c, d, a) * cross2d(c, d, b) >= 0.0,
                        "{kind:?} contour crosses between edges {ia} and {ic}",
                    );
                }
            }
            let rotated = rotate_polygon(poly, 0.45);
            let pts = rotated.points.map(|[x, y]| pos2(x * 40.0, y * 40.0));
            let mut sum_area = 0.0_f32;
            for [ia, ib, ic] in tris {
                let a = pts[ia as usize];
                let b = pts[ib as usize];
                let c = pts[ic as usize];
                let tri_area = 0.5 * cross2d(a, b, c) / (40.0 * 40.0);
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
    fn rotated_block_decor_fill_and_feather_stay_inside_rounded_clip() {
        let ctx = egui::Context::default();
        let rounding = CornerRadius {
            nw: 12,
            ne: 20,
            se: 28,
            sw: 16,
        };
        let kind = M3eShapeKind::Heart;
        let shape = Rect::from_center_size(pos2(206.0, 110.0), Vec2::splat(80.0));

        for trim in [0.0, 0.2] {
            let card = Rect::from_min_size(pos2(40.0, 30.0), vec2(180.0 - trim, 90.0 - trim));
            let clip = card.shrink(0.5);
            let out = ctx.run(egui::RawInput::default(), |ctx| {
                let painter = ctx.layer_painter(egui::LayerId::background());
                paint_rounded_clipped_shape_rotated(
                    &painter,
                    shape,
                    kind,
                    0.35,
                    card,
                    rounding,
                    Color32::WHITE,
                );
                paint_rounded_clipped_polygon_rotated(
                    &painter,
                    shape,
                    kind.polygon(),
                    0.35,
                    card,
                    rounding,
                    Color32::WHITE,
                );
            });
            assert_eq!(out.shapes.len(), 2);
            for entry in &out.shapes {
                let Shape::Mesh(mesh) = &entry.shape else {
                    panic!("expected a clipped decor mesh");
                };
                assert!(mesh.is_valid() && !mesh.indices.is_empty());
                assert!(mesh.vertices.iter().any(|v| v.color == Color32::TRANSPARENT));
                for v in &mesh.vertices {
                    let sdf = rounded_rect_sdf_per_corner(clip, rounding, v.pos);
                    assert!(sdf <= 1e-3, "decor vertex outside rounded clip: {v:?}, {sdf}");
                }
            }
        }
    }

    #[test]
    fn distinctive_decor_stays_unfolded_at_rounded_card_edges() {
        let card = Rect::from_min_size(Pos2::ZERO, vec2(180.0, 90.0));
        for kind in [
            M3eShapeKind::Ghostish,
            M3eShapeKind::Boom,
            M3eShapeKind::SoftBoom,
            M3eShapeKind::PixelCircle,
            M3eShapeKind::PixelTriangle,
            M3eShapeKind::Bun,
            M3eShapeKind::Heart,
        ] {
            for center in [
                pos2(154.0, 14.0),
                pos2(154.0, 76.0),
                pos2(25.0, 14.0),
                pos2(170.0, 45.0),
            ] {
                for rotation in [-0.45, 0.0, 0.45] {
                    let shape = Rect::from_center_size(center, Vec2::splat(70.0));
                    let mesh = build_clipped_mesh_geometry(
                        card, shape, kind, rotation, CornerRadius::same(16),
                    );
                    assert!(mesh.is_valid() && !mesh.indices.is_empty());
                    let mut solid_count = 0;
                    for &triangle in mesh.indices.as_chunks::<3>().0 {
                        let vertices = triangle.map(|index| mesh.vertices[index as usize]);
                        if vertices.iter().all(|vertex| vertex.color == Color32::WHITE) {
                            solid_count += 1;
                            let [a, b, c] = vertices.map(|vertex| vertex.pos);
                            assert!(
                                cross2d(a, b, c) >= -0.005,
                                "{kind:?} at {center:?}, rotation {rotation} folded after clipping"
                            );
                            for point in [a, b, c] {
                                assert!(
                                    rounded_rect_sdf_per_corner(card, CornerRadius::same(16), point) < 0.01
                                );
                            }
                        }
                    }
                    assert!(solid_count > 0);
                }
            }
        }
    }

    #[test]
    fn opaque_hct_backdrop_is_canonical_low_chroma_and_parametrically_deterministic() {
        let skin_palette = generate_palette(
            [0x7A, 0x55, 0x3B],
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let base_dark = opaque_backdrop_base(&skin_palette, true);
        assert_eq!(base_dark.a(), 255);
        let (_, base_chroma, _) =
            crate::ui::artwork::rgb_to_oklch(base_dark.r(), base_dark.g(), base_dark.b());
        assert!(
            base_chroma <= 0.016,
            "base surface chroma must be clamped low (OKLCH <= 0.016), got {base_chroma}"
        );

        let p0 = resolve_opaque_backdrop_params(0);
        assert!(!p0.flip_x);
        assert_eq!(p0.tier_count, 3);
        assert_eq!(p0.hero_shape, BackdropHeroShape::Cookie12);
        assert_eq!(p0.sec_shape, BackdropSecondaryShape::Clover4);
        assert_eq!(p0.hero_rot_deg, 12.0);
        assert_eq!(p0.sec_rot_deg, 42.0);

        let mut saw_flip = false;
        let mut saw_tier4 = false;
        for seed in 1..=32_u64 {
            let p = resolve_opaque_backdrop_params(seed);
            let p_again = resolve_opaque_backdrop_params(seed);
            assert_eq!(p.flip_x, p_again.flip_x);
            assert_eq!(p.tier_count, p_again.tier_count);
            assert_eq!(p.hero_shape, p_again.hero_shape);
            assert_eq!(p.sec_shape, p_again.sec_shape);
            saw_flip |= p.flip_x;
            saw_tier4 |= p.tier_count == 4;
            assert!((12.0..=42.0).contains(&p.hero_rot_deg));
            assert!((42.0..=72.0).contains(&p.sec_rot_deg));
            assert!(
                650.0 + p.dy1 < 770.0 + p.dy2,
                "seed={seed}: wave1 must stay strictly above wave2"
            );
            assert!(
                330.0 + p.dy1 < 435.0 + p.dy2,
                "seed={seed}: wave1 peak must stay strictly above wave2 peak"
            );
            assert!(
                435.0 + p.dy2 < 615.0 + p.dy3,
                "seed={seed}: wave2 must stay strictly above wave3"
            );
            if p.tier_count == 4 {
                assert!(
                    615.0 + p.dy3 < 720.0 + p.dy4,
                    "seed={seed}: wave3 must stay strictly above wave4"
                );
            }
        }
        assert!(saw_flip, "parametric seeds must include horizontal flip");
        assert!(saw_tier4, "parametric seeds must include 4-tier wave variant");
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
    fn hover_morph_rest_continuity_matches_between_t0_and_t001() {
        let ctx = egui::Context::default();
        let palette = generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let rect = Rect::from_min_size(pos2(24.0, 24.0), Vec2::splat(128.0));
        let out_rest = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                paint_hover_morph_tile(
                    ui.painter(),
                    rect,
                    M3eShapeKind::Squircle,
                    M3eShapeKind::Cookie9,
                    0.0,
                    None,
                    palette.secondary_container,
                    &palette,
                );
            });
        });
        let out_start = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                paint_hover_morph_tile(
                    ui.painter(),
                    rect,
                    M3eShapeKind::Squircle,
                    M3eShapeKind::Cookie9,
                    0.01,
                    None,
                    palette.secondary_container,
                    &palette,
                );
            });
        });
        let r0 = out_rest
            .shapes
            .iter()
            .find_map(|c| match &c.shape {
                Shape::Rect(rs) if rs.fill == palette.secondary_container => Some(rs.rect),
                _ => None,
            })
            .expect("t=0.0 RectShape");
        let r1 = out_start
            .shapes
            .iter()
            .find_map(|c| match &c.shape {
                Shape::Mesh(m) => Some(m.calc_bounds()),
                _ => None,
            })
            .expect("t=0.01 morphed Mesh");
        // Mesh includes 1.25px feather ring; inner contour must match rest RectShape within <2.5px.
        assert!((r0.left() - r1.left()).abs() < 2.5);
        assert!((r0.right() - r1.right()).abs() < 2.5);
        assert!((r0.top() - r1.top()).abs() < 2.5);
        assert!((r0.bottom() - r1.bottom()).abs() < 2.5);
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
    fn time_of_day_emblems_cover_all_hours_and_use_filled_shapes() {
        let periods = [
            (5..=10, TimeOfDay::Morning),
            (11..=16, TimeOfDay::Midday),
            (17..=20, TimeOfDay::Evening),
        ];
        for hour in 0..24 {
            let expected = periods.iter().find(|(hours, _)| hours.contains(&hour))
                .map_or(TimeOfDay::Night, |(_, period)| *period);
            assert_eq!(TimeOfDay::from_hour(hour), expected);
        }
        let ctx = egui::Context::default();
        let mut emblems = Vec::new();
        for (hour, min_shapes) in [(5, 6), (11, 3), (17, 5), (21, 3)] {
            let output = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    paint_time_of_day_emblem(ui.painter(), pos2(50.0, 50.0), 17.0, hour, Color32::BLUE, Color32::WHITE);
                });
            });
            let emblem: Vec<_> = output.shapes.into_iter().skip(1).map(|s| s.shape).collect();
            assert!(
                emblem.len() >= min_shapes,
                "hour={hour}: expected >= {min_shapes} filled shapes, got {}",
                emblem.len()
            );
            assert!(emblem.iter().all(|shape| !matches!(shape, Shape::LineSegment { .. })));
            let halo_color = unorm_tint(Color32::BLUE, 0.16);
            assert!(
                emblem.iter().all(|shape| !matches!(
                    shape,
                    Shape::Circle(c) if (c.radius - 17.0).abs() < 0.1 && c.fill == halo_color
                )),
                "hour={hour}: must not draw outer circular halo"
            );
            assert!(!emblems.contains(&emblem));
            emblems.push(emblem);
        }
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
        let star_meshes = out
            .shapes
            .iter()
            .filter(|c| matches!(&c.shape, Shape::Mesh(m) if m.vertices.len() == 33 && m.indices.len() == 144))
            .count();
        assert_eq!(star_meshes, 2, "night sparkles must render as 2 33-vertex AA-feathered cubic meshes");
        let has_concave_path_8 = out.shapes.iter().any(|c| match &c.shape {
            Shape::Path(p) => p.points.len() == 8 && p.fill != Color32::TRANSPARENT,
            _ => false,
        });
        assert!(!has_concave_path_8, "must never pass 8-vertex concave star to convex_polygon");
    }

    #[test]
    fn official_polygon_cache_matches_unit_geometry() {
        for kind in OFFICIAL_M3E_SHAPES {
            assert!(std::ptr::eq(kind.polygon(), kind.polygon()));
            assert_eq!(*kind.polygon(), build_shape_polygon(kind));
        }
        assert_eq!(polygon_lod_points(32.0), 120);
        assert_eq!(polygon_lod_points(64.0), 120);
        assert_eq!(polygon_lod_points(64.01), SHAPE_POINTS);
        assert_eq!(polygon_lod_points(96.0), SHAPE_POINTS);
        assert_eq!(polygon_lod_points(240.0), SHAPE_POINTS);
        let star = cached_four_point_star();
        assert!(std::ptr::eq(star, cached_four_point_star()));
        assert_eq!([star[0], star[8], star[16], star[24]], [
            vec2(0.0, -1.0), vec2(1.0, 0.0), vec2(0.0, 1.0), vec2(-1.0, 0.0),
        ]);
    }

    #[test]
    fn polygon_lod_mesh_integrity_across_all_shapes_and_sizes() {
        for &kind in M3eShapeKind::ALL {
            for size in [32.0_f32, 100.0, 260.0] {
                let rect = Rect::from_min_size(pos2(10.0, 10.0), Vec2::splat(size));
                let shape = build_polygon_mesh_shape(
                    rect,
                    kind.polygon(),
                    Some(kind),
                    None,
                    Color32::WHITE,
                    Color32::WHITE,
                )
                .expect("valid mesh");
                let Shape::Mesh(mesh) = shape else {
                    panic!("expected Shape::Mesh");
                };
                let expected_lod = polygon_lod_points(size);
                assert_eq!(mesh.vertices.len(), expected_lod * 2);
                assert!(!mesh.indices.is_empty());
                for &idx in &mesh.indices {
                    assert!(
                        (idx as usize) < mesh.vertices.len(),
                        "{kind:?} at size={size} index {idx} >= vertices.len() {}",
                        mesh.vertices.len()
                    );
                }
            }
        }
    }

    #[test]
    fn expressive_disc_motion_pause_resume_has_zero_jump() {
        let mut disc = ExpressiveDiscMotion::default();
        let _ = disc.step(true, Some(1), false, M3eMotionPreset::Expressive, 0.016);
        for _ in 0..30 {
            let _ = disc.step(true, Some(1), false, M3eMotionPreset::Expressive, 0.016);
        }
        // Pause and let it settle.
        for _ in 0..90 {
            let _ = disc.step(false, Some(1), false, M3eMotionPreset::Expressive, 0.016);
        }
        let rot_paused = disc.curr_rotation_rad;

        // Resume with a large elapsed frame dt = 0.05s: must reset accum/ema and clamp first step
        // so zero angular jump occurs.
        let _ = disc.step(true, Some(1), false, M3eMotionPreset::Expressive, 0.05);
        let delta = (disc.curr_rotation_rad - rot_paused + PI).rem_euclid(TAU) - PI;
        assert!(
            delta.abs() <= 0.03,
            "pause->resume jumped by {delta} rad (expected <= 0.03 rad)"
        );
    }

    #[test]
    fn expressive_disc_motion_sync_on_reveal_suppresses_stale_track_burst_and_zero_dt_is_noop() {
        let mut disc = ExpressiveDiscMotion::default();
        // Prime playing state on track 1 so target_kind is initialized and disc is spinning.
        for _ in 0..10 {
            let _ = disc.step(true, Some(1), false, M3eMotionPreset::Expressive, 1.0 / 60.0);
        }
        assert!(!disc.burst_active && !disc.windup_active);

        // Simulate track changing to 2 while Focus was hidden, then revealing Focus.
        disc.sync_on_reveal(Some(2));
        let rot_on_reveal = disc.curr_rotation_rad;
        assert_eq!(disc.accum_secs, 0.0);
        assert_eq!(disc.ema_dt, 0.0);
        assert_eq!(disc.last_track_id, Some(2));
        assert_eq!(disc.prev_rotation_rad, rot_on_reveal);

        let (poly_p0, kind_p0, moving_p0) =
            disc.step(true, Some(2), false, M3eMotionPreset::Expressive, 1.0 / 60.0);
        assert!(
            !disc.burst_active && !disc.windup_active,
            "sync_on_reveal must suppress stale track-change wind-up burst on Focus reveal"
        );
        let accum_after_p0 = disc.accum_secs;

        // Pass >= 1 (dt == 0.0) must preserve polygon/rotation and not advance accum_secs.
        let (poly_p1, kind_p1, moving_p1) =
            disc.step(true, Some(2), false, M3eMotionPreset::Expressive, 0.0);
        assert_eq!(poly_p1, poly_p0);
        assert_eq!(kind_p1, kind_p0);
        assert_eq!(moving_p1, moving_p0);
        assert_eq!(disc.accum_secs, accum_after_p0);

        // A subsequent track change while visible must still trigger the +90 deg wind-up burst.
        let (_, _, moving_burst) =
            disc.step(true, Some(3), false, M3eMotionPreset::Expressive, 1.0 / 60.0);
        assert!(
            disc.burst_active && disc.windup_active && moving_burst,
            "track change while Focus is visible must still trigger wind-up burst"
        );
        // Zero-dt pass during active burst must still report high_freq_moving == true.
        let (_, _, moving_burst_p1) =
            disc.step(true, Some(3), false, M3eMotionPreset::Expressive, 0.0);
        assert!(moving_burst_p1);
    }

    #[test]
    fn backdrop_geometry_cache_reuses_identical_shapes_across_frames() {
        let ctx = egui::Context::default();
        let palette = crate::ui::m3e::color::palette_for_preset(
            bong::config::M3eColorPreset::Indigo,
            bong::config::M3eColorScheme::Expressive,
            bong::config::M3eContrast::Standard,
            true,
        );
        let vp = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));
        let paint_once = |seed: u64| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(vp),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        paint_m3e_backdrop(
                            ui.painter(),
                            vp,
                            &palette,
                            M3eBackdropPreset::Gallery,
                            seed,
                        );
                    });
                },
            )
            .shapes
        };

        let f1 = paint_once(7);
        let f2 = paint_once(7);
        assert_eq!(f1.len(), f2.len());
        assert!(f1.len() >= 6);
        let f3 = paint_once(8);
        assert_ne!(
            format!("{f1:?}"),
            format!("{f3:?}"),
            "changing backdrop_seed must produce a distinct cached backdrop geometry"
        );
    }

    #[test]
    fn sculpted_wave_infinity_ribbon_is_symmetric_and_encloses_all_5_transport_controls() {
        let w = 1120.0_f32;
        let h = 90.0_f32;
        let cx = w * 0.5;
        for dx in [0.0_f32, 60.0, 122.0, 220.0, 285.0, 420.0] {
            let (tl, bl) = sculpted_wave_bounds_at(w, h, cx - dx);
            let (tr, br) = sculpted_wave_bounds_at(w, h, cx + dx);
            assert!((tl - tr).abs() < 1e-4, "left/right top asymmetry at dx={dx}");
            assert!((bl - br).abs() < 1e-4, "left/right bottom asymmetry at dx={dx}");
            assert!(
                ((tl + bl) * 0.5 - h * 0.5).abs() < 1e-4,
                "top/bottom asymmetry around mid_y at dx={dx}: top={tl}, bot={bl}"
            );
        }

        // Center swell must be taller than the zone-seam pinch waist, and every transport
        // button (Shuffle..Repeat spanning ±122px) + seek row (8px..82px) sits safely inside.
        let (c_top, c_bot) = sculpted_wave_bounds_at(w, h, cx);
        let (shuf_top, shuf_bot) = sculpted_wave_bounds_at(w, h, cx - 122.0);
        let (pinch_top, pinch_bot) = sculpted_wave_bounds_at(w, h, cx - w * 0.255);
        assert!((c_bot - c_top) > (pinch_bot - pinch_top) + 12.0, "expected distinct pinch waist");
        assert!(shuf_top <= 4.0 && shuf_bot >= h - 4.0, "Shuffle/Repeat must fit inside central swell: top={shuf_top}, bot={shuf_bot}");
        assert!(8.0 - shuf_top >= 4.0 && shuf_bot - (h - 8.0) >= 4.0, "expected >= 4px margin around transport controls");
    }

    fn make_non_star_crescent_polygon(phase: f32) -> ShapePolygon {
        // Concave C-ring shifted off the origin so is_origin_star_shaped_lod() is guaranteed false.
        let half = SHAPE_POINTS / 2;
        let mut pts = [[0.0_f32; 2]; SHAPE_POINTS];
        let offset_x = 0.28 + 0.02 * phase.sin();
        for (i, slot) in pts.iter_mut().take(half).enumerate() {
            let t = i as f32 / (half - 1) as f32;
            let a = -2.3 + t * 4.6 + phase * 0.05;
            *slot = [offset_x + 0.68 * a.cos(), 0.68 * a.sin()];
        }
        for i in 0..half {
            let t = i as f32 / (half - 1) as f32;
            let a = 2.3 - t * 4.6 + phase * 0.05;
            pts[half + i] = [offset_x + 0.42 * a.cos(), 0.42 * a.sin()];
        }
        ShapePolygon { points: pts }
    }

    #[test]
    fn cached_shapes_geometry_matches_uncached_and_eliminates_repeat_ear_clipping() {
        BACKDROP_WAVE_CONTOURS_LRU.with(|c| c.borrow_mut().clear());
        BACKDROP_GEOMETRY_CACHE.with(|c| c.borrow_mut().clear());
        MORPHED_BACKDROP_LRU.with(|c| c.borrow_mut().clear());
        CLIPPED_POLYGON_LRU.with(|c| c.borrow_mut().clear());
        POLYGON_TRI_LRU.with(|c| c.borrow_mut().clear());

        // 1. Wave contours cache matches uncached computation bit-for-bit for both orientations.
        let seed_unflipped = (1..100).find(|&s| !resolve_opaque_backdrop_params(s).flip_x).unwrap();
        let seed_flipped = (1..100).find(|&s| resolve_opaque_backdrop_params(s).flip_x).unwrap();
        for seed in [seed_unflipped, seed_flipped] {
            let params = resolve_opaque_backdrop_params(seed);
            let uncached = compute_backdrop_wave_contours(params);
            let miss = backdrop_wave_contours(params);
            let hit = backdrop_wave_contours(params);
            assert_eq!(miss, uncached);
            assert_eq!(hit, uncached);
        }

        let ctx = egui::Context::default();
        let palette = generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let vp = Rect::from_min_size(Pos2::ZERO, vec2(960.0, 600.0));
        let card_rect = Rect::from_min_size(pos2(30.0, 40.0), vec2(260.0, 160.0));
        let card_r = CornerRadius::same(24);
        let shape_rect = Rect::from_center_size(pos2(250.0, 175.0), Vec2::splat(112.0));
        let morphed_poly = morph_shapes(
            M3eShapeKind::Heart.polygon(),
            M3eShapeKind::Ghostish.polygon(),
            0.42,
        );
        let non_star_poly = make_non_star_crescent_polygon(0.0);
        assert!(
            !non_star_poly.is_origin_star_shaped_lod(1),
            "test fixture must exercise the ear_clip_triangulate path"
        );

        // Compute uncached reference mesh for paint_rounded_clipped_polygon_rotated.
        let mut expected_clipped = build_clipped_mesh_geometry_from_polygon(
            card_rect.shrink(0.5),
            shape_rect,
            &morphed_poly,
            0.37,
            card_r,
        );
        expected_clipped.translate(card_rect.shrink(0.5).min.to_vec2());
        for v in &mut expected_clipped.vertices {
            if v.color == Color32::WHITE {
                v.color = palette.primary;
            }
        }

        let run_frame = |scroll: Vec2| {
            let shifted_card = card_rect.translate(scroll);
            let shifted_shape = shape_rect.translate(scroll);
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(-200.0, -200.0), vec2(2000.0, 1600.0))),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        paint_morphed_opaque_hct_backdrop(
                            ui.painter(),
                            vp,
                            vp,
                            &palette,
                            seed_unflipped,
                            seed_flipped,
                            0.35,
                            24,
                        );
                        paint_opaque_hct_backdrop(ui.painter(), shifted_card, card_r, &palette, seed_flipped);
                        paint_rounded_clipped_polygon_rotated(
                            ui.painter(),
                            shifted_shape,
                            &morphed_poly,
                            0.37,
                            shifted_card,
                            card_r,
                            palette.primary,
                        );
                        paint_morphed_artwork(
                            ui.painter(),
                            shifted_shape,
                            &non_star_poly,
                            None,
                            palette.secondary,
                            Color32::WHITE,
                        );
                        paint_night_emblem(ui.painter(), shifted_shape.center(), 18.0, palette.tertiary);
                    });
                },
            )
            .shapes
        };

        // Frame 1 primes caches; verify clipped polygon matches uncached reference exactly.
        let frame1 = run_frame(Vec2::ZERO);
        let found_clipped = frame1.iter().any(|cs| {
            if let Shape::Mesh(mesh) = &cs.shape {
                mesh.indices == expected_clipped.indices && mesh.vertices == expected_clipped.vertices
            } else {
                false
            }
        });
        assert!(found_clipped, "cached clipped polygon mesh must match uncached geometry exactly");

        // Frame 2 with identical parameters must emit identical shapes with ZERO ear-clipping.
        reset_ear_clip_call_count();
        let frame2 = run_frame(Vec2::ZERO);
        assert_eq!(
            ear_clip_call_count(),
            0,
            "repeated morphed backdrop, clipped polygon, non-star artwork, and night emblem must hit caches"
        );
        assert_eq!(format!("{frame1:?}"), format!("{frame2:?}"));

        // Frame 3 scrolled by a translation delta must also hit all caches with ZERO ear-clipping.
        reset_ear_clip_call_count();
        let _frame3 = run_frame(vec2(17.0, -33.0));
        assert_eq!(
            ear_clip_call_count(),
            0,
            "translated/scrolled frames must reuse local-space geometry caches with zero ear-clipping"
        );
    }

    #[test]
    fn geometry_caches_stay_strictly_bounded_under_randomized_seeds_and_inputs() {
        BACKDROP_WAVE_CONTOURS_LRU.with(|c| c.borrow_mut().clear());
        BACKDROP_GEOMETRY_CACHE.with(|c| c.borrow_mut().clear());
        MORPHED_BACKDROP_LRU.with(|c| c.borrow_mut().clear());
        CLIPPED_POLYGON_LRU.with(|c| c.borrow_mut().clear());
        POLYGON_TRI_LRU.with(|c| c.borrow_mut().clear());

        let ctx = egui::Context::default();
        let palette = generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let vp = Rect::from_min_size(Pos2::ZERO, vec2(640.0, 400.0));
        let card_rect = Rect::from_min_size(pos2(16.0, 16.0), vec2(220.0, 140.0));
        let card_r = CornerRadius::same(20);
        let mut rng = SplitMix64::new(0xB13B_2026_CAFE_BABEu64);

        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                for i in 0..40_u64 {
                    let seed_a = rng.next_u64().max(1);
                    let seed_b = rng.next_u64().max(1);
                    let t = ((i % 19) as f32 + 0.5) / 20.0;
                    let _ = backdrop_wave_contours(resolve_opaque_backdrop_params(seed_a));
                    paint_opaque_hct_backdrop(ui.painter(), vp, CornerRadius::same(16), &palette, seed_a);
                    paint_morphed_opaque_hct_backdrop(
                        ui.painter(),
                        vp,
                        vp,
                        &palette,
                        seed_a,
                        seed_b,
                        t,
                        16,
                    );
                }

                for i in 0..160_usize {
                    let phase = rng.range(0.0, TAU);
                    let poly = make_non_star_crescent_polygon(phase + i as f32 * 0.031);
                    let shape_rect = Rect::from_center_size(
                        pos2(140.0 + rng.range(-30.0, 30.0), 90.0 + rng.range(-20.0, 20.0)),
                        Vec2::splat(64.0 + rng.range(0.0, 40.0)),
                    );
                    paint_rounded_clipped_polygon_rotated(
                        ui.painter(),
                        shape_rect,
                        &poly,
                        phase,
                        card_rect,
                        card_r,
                        palette.primary,
                    );
                    paint_morphed_artwork(
                        ui.painter(),
                        shape_rect,
                        &poly,
                        None,
                        palette.secondary,
                        Color32::WHITE,
                    );
                }
            });
        });

        BACKDROP_WAVE_CONTOURS_LRU.with(|c| assert!(c.borrow().len() <= 16));
        BACKDROP_GEOMETRY_CACHE.with(|c| assert!(c.borrow().len() <= 8));
        MORPHED_BACKDROP_LRU.with(|c| assert!(c.borrow().len() <= 16));
        CLIPPED_POLYGON_LRU.with(|c| assert!(c.borrow().len() <= 128));
        POLYGON_TRI_LRU.with(|c| assert!(c.borrow().len() <= 128));
    }

    #[test]
    fn cached_flip_x_mirror_and_rounded_clip_bounds_remain_exact() {
        BACKDROP_WAVE_CONTOURS_LRU.with(|c| c.borrow_mut().clear());
        BACKDROP_GEOMETRY_CACHE.with(|c| c.borrow_mut().clear());
        CLIPPED_POLYGON_LRU.with(|c| c.borrow_mut().clear());

        // 1. flip_x mirror-flip stays exact across cache miss and cache hit.
        let mut p_normal = resolve_opaque_backdrop_params(13);
        p_normal.flip_x = false;
        let mut p_flipped = p_normal;
        p_flipped.flip_x = true;

        let normal_waves = backdrop_wave_contours(p_normal);
        let flipped_miss = backdrop_wave_contours(p_flipped);
        let flipped_hit = backdrop_wave_contours(p_flipped);
        assert_eq!(flipped_miss, flipped_hit);
        for (a, b) in normal_waves.iter().zip(&flipped_hit) {
            assert_eq!(a.len(), b.len());
            for (pa, pb) in a.iter().zip(b.iter().rev()) {
                assert!(
                    (pa.x + pb.x - BACKDROP_VIEWBOX.x).abs() < 1e-3,
                    "flip_x mirror X mismatch: pa={pa:?}, pb={pb:?}"
                );
                assert!(
                    (pa.y - pb.y).abs() < 1e-3,
                    "flip_x mirror Y mismatch: pa={pa:?}, pb={pb:?}"
                );
            }
        }

        // 2. Cached rounded-clipped polygon & rounded backdrop meshes stay strictly inside clip bounds.
        let ctx = egui::Context::default();
        let palette = generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let card_rect = Rect::from_min_size(pos2(48.0, 64.0), vec2(260.0, 170.0));
        let card_r = CornerRadius::same(28);
        let shape_rect = Rect::from_center_size(card_rect.right_bottom(), Vec2::splat(140.0));
        let poly = morph_shapes(
            M3eShapeKind::Cookie9.polygon(),
            M3eShapeKind::Heart.polygon(),
            0.5,
        );

        for scroll in [Vec2::ZERO, vec2(-19.5, 42.25)] {
            let shifted_card = card_rect.translate(scroll);
            let shifted_shape = shape_rect.translate(scroll);
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(-200.0, -200.0), vec2(2000.0, 1600.0))),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        paint_opaque_hct_backdrop(ui.painter(), shifted_card, card_r, &palette, 13);
                        paint_rounded_clipped_polygon_rotated(
                            ui.painter(),
                            shifted_shape,
                            &poly,
                            0.61,
                            shifted_card,
                            card_r,
                            palette.primary,
                        );
                    });
                },
            );
            let mut mesh_count = 0usize;
            for cs in &output.shapes {
                if let Shape::Mesh(mesh) = &cs.shape {
                    mesh_count += 1;
                    for v in &mesh.vertices {
                        let sdf = rounded_rect_sdf_per_corner(shifted_card, card_r, v.pos);
                        assert!(
                            sdf <= 0.05,
                            "cached mesh vertex leaked outside rounded clip_rect: pos={:?}, sdf={sdf}",
                            v.pos
                        );
                    }
                }
            }
            assert!(mesh_count >= 2, "expected backdrop + clipped polygon meshes");
        }
    }
}
