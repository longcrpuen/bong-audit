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

use bong::config::{M3eBackdropDashMode, M3eBackdropPreset, M3eMotionPreset};
use egui::epaint::{Vertex, WHITE_UV};
use egui::{Color32, CornerRadius, Mesh, Painter, Pos2, Rect, Shape, Stroke, TextureId, Vec2, pos2, vec2};

use crate::ui::color::unorm_tint;
use crate::ui::m3e::color::M3ePalette;
use crate::ui::m3e::motion::{LOADING_MORPH, Spring1D, SpringSpec, eval_cubic_bezier};

/// Fixed vertex count for every resampled M3E polygon (`>= 192` for smooth large morph discs).
pub const SHAPE_POINTS: usize = 192;
pub const BACKDROP_MIN_GAP_PX: f32 = 28.0;
pub const DASH_OUTER_HALO_SCALE: f32 = 1.075;
pub const DASH_EXACT_CONTOUR_SCALE: f32 = 1.0;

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

    /// Canonical snake_case identifier persisted in `M3eConfig::album_shape`.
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

    /// Returns the precomputed, arc-length-uniform 192-point unit polygon for this shape.
    #[inline]
    pub fn polygon(self) -> &'static ShapePolygon {
        &cached_polygons()[self as usize]
    }

    /// Returns the statically cached ear-clipped triangle index buffer for the requested LOD (`48`, `96`, or `192`).
    #[inline]
    pub fn triangles_for_lod(self, lod_pts: usize) -> &'static [[u32; 3]] {
        match lod_pts {
            48 => &cached_shape_triangles_48()[self as usize],
            96 => &cached_shape_triangles_96()[self as usize],
            _ => &cached_shape_triangles_192()[self as usize],
        }
    }
}

/// Selects polygon vertex LOD (`48` / `96` / `192`) from the shape's pixel extent.
#[inline]
pub(crate) fn polygon_lod_points(max_dim_px: f32) -> usize {
    if max_dim_px < 48.0 {
        48
    } else if max_dim_px < 140.0 {
        96
    } else {
        SHAPE_POINTS
    }
}

/// 192-point unit polygon centered at `(0.0, 0.0)` with radius `<= 1.0`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShapePolygon {
    pub points: [[f32; 2]; SHAPE_POINTS],
}

impl ShapePolygon {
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

/// Smoothly morphs between two 192-point polygons with cyclic phase alignment and zero heap allocations.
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

/// Walks a closed world-space polyline and collects crisp dashed line segments.
fn push_dashed_closed_loop_shapes(
    out: &mut Vec<Shape>,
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
                        out.push(Shape::line(std::mem::take(&mut active_seg), stroke));
                    } else {
                        active_seg.clear();
                    }
                }
            } else {
                if active_seg.len() >= 2 {
                    out.push(Shape::line(std::mem::take(&mut active_seg), stroke));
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
        out.push(Shape::line(active_seg, stroke));
    }
}

/// A single deterministic shape placed in the M3E backdrop composition.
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

/// Deterministically generates M3E backdrop anchor shapes with strict `BACKDROP_MIN_GAP_PX`
/// zero-overlap spacing across all 5 presets, pairing cleanly with 35–65% sweeping wave ribbons.
pub fn generate_backdrop_composition(
    viewport_rect: Rect,
    preset: M3eBackdropPreset,
    seed: u64,
) -> Vec<BackdropShapeInstance> {
    if viewport_rect.width() <= 1.0 || viewport_rect.height() <= 1.0 {
        return Vec::new();
    }

    let w = viewport_rect.width();
    let h = viewport_rect.height();
    let min_dim = w.min(h);
    let enforce_zero_overlap = true;

    let preset_salt: u64 = match preset {
        M3eBackdropPreset::Editorial => 0x1111_2222_3333_4444,
        M3eBackdropPreset::Tension => 0x5555_6666_7777_8888,
        M3eBackdropPreset::Gallery => 0x9999_AAAA_BBBB_CCCC,
        M3eBackdropPreset::Minimal => 0xDDDD_EEEE_FFFF_0000,
        M3eBackdropPreset::Flow => 0x2468_ACE0_1357_9BDF,
    };
    let mut rng = SplitMix64::new(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ preset_salt);

    // Non-overlapping oversized perimeter anchors paired with sweeping 35–65% wave ribbons.
    let anchor_specs: &[(f32, f32, f32, bool, u8)] = match preset {
        M3eBackdropPreset::Editorial => &[
            (0.02, 0.10, 0.28, false, 0),
            (0.98, 0.12, 0.27, true, 1),
            (0.95, 0.90, 0.29, false, 2),
            (0.08, 0.90, 0.24, false, 0),
        ],
        M3eBackdropPreset::Tension => &[
            (0.02, 0.11, 0.28, true, 1),
            (0.98, 0.12, 0.27, false, 0),
            (0.92, 0.92, 0.29, false, 2),
            (0.07, 0.89, 0.25, false, 1),
        ],
        M3eBackdropPreset::Gallery => &[
            (0.01, 0.12, 0.25, false, 0),
            (0.99, 0.14, 0.25, true, 1),
            (0.04, 0.92, 0.26, false, 2),
            (0.96, 0.90, 0.25, false, 0),
            (0.50, 0.02, 0.19, false, 1),
        ],
        M3eBackdropPreset::Minimal => &[
            (0.00, 0.10, 0.30, false, 0),
            (1.00, 0.92, 0.32, true, 1),
        ],
        M3eBackdropPreset::Flow => &[
            (0.03, 0.12, 0.28, true, 0),
            (0.96, 0.88, 0.30, false, 2),
            (0.92, 0.10, 0.25, false, 1),
        ],
    };

    let flip_x = seed > 0 && (seed & 1) == 1;
    let flip_y = seed > 0 && (seed & 2) == 2;

    let mut placed = Vec::with_capacity(anchor_specs.len());
    for (slot_idx, &(raw_nx, raw_ny, r_frac, dashed, tone_slot)) in anchor_specs.iter().enumerate() {
        let nx = if flip_x { 1.0 - raw_nx } else { raw_nx };
        let ny = if flip_y { 1.0 - raw_ny } else { raw_ny };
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

        let radius_jitter = if seed == 0 { 1.0 } else { rng.range(0.92, 1.06) };
        let base_r = (min_dim * r_frac * radius_jitter).clamp(24.0, (min_dim * 0.38).max(24.0));
        let rot = rng.range(-0.65, 0.65);

        for attempt in 0..8usize {
            let jitter_scale = if attempt == 0 { 0.015 } else { 0.03 };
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct BackdropCacheKey {
    origin_x_q: i32,
    origin_y_q: i32,
    w_q: i32,
    h_q: i32,
    preset: u8,
    dash_mode: u8,
    seed: u64,
    is_dark: bool,
    palette_hash: u64,
}

struct BackdropGeometryCache {
    entries: HashMap<BackdropCacheKey, (Vec<Shape>, u64)>,
    tick: u64,
}

impl BackdropGeometryCache {
    fn new() -> Self {
        Self {
            entries: HashMap::with_capacity(8),
            tick: 0,
        }
    }

    fn get_or_build(&mut self, key: BackdropCacheKey, build: impl FnOnce() -> Vec<Shape>) -> Vec<Shape> {
        self.tick = self.tick.wrapping_add(1);
        let now_tick = self.tick;
        if let Some((shapes, last_tick)) = self.entries.get_mut(&key) {
            *last_tick = now_tick;
            return shapes.clone();
        }
        if self.entries.len() >= 8 {
            if let Some(evict) = self
                .entries
                .iter()
                .min_by_key(|(_, (_, t))| *t)
                .map(|(k, _)| *k)
            {
                self.entries.remove(&evict);
            }
        }
        let built = build();
        self.entries.insert(key, (built.clone(), now_tick));
        built
    }
}

thread_local! {
    static BACKDROP_GEOMETRY_CACHE: RefCell<BackdropGeometryCache> =
        RefCell::new(BackdropGeometryCache::new());
}

#[inline]
fn hash_backdrop_palette(palette: &M3ePalette) -> (bool, u64) {
    let is_dark =
        (u16::from(palette.bg_base.r()) + u16::from(palette.bg_base.g()) + u16::from(palette.bg_base.b()))
            < 384;
    let mut h = 0xCBF2_9CE4_8422_2325_u64;
    for c in [
        palette.bg_base,
        palette.bg_pastel,
        palette.bg_lobe,
        palette.bg_scallop,
        palette.bg_dash,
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

/// Builds an AA-feathered sweeping curved ribbon spanning a cubic Bézier spine with variable thickness.
fn build_aa_wave_ribbon_shape(
    ctrl: [Pos2; 4],
    half_width_start: f32,
    half_width_end: f32,
    steps: usize,
    fill: Color32,
) -> Shape {
    let steps = steps.max(12);
    let cb = CubicBezier {
        p0: [ctrl[0].x, ctrl[0].y],
        p1: [ctrl[1].x, ctrl[1].y],
        p2: [ctrl[2].x, ctrl[2].y],
        p3: [ctrl[3].x, ctrl[3].y],
    };
    let mut spine = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let pt = cb.eval(i as f32 / steps as f32);
        spine.push(pos2(pt[0], pt[1]));
    }

    let n = spine.len();
    let mut top_in = Vec::with_capacity(n);
    let mut bot_in = Vec::with_capacity(n);
    let mut top_out = Vec::with_capacity(n);
    let mut bot_out = Vec::with_capacity(n);
    for i in 0..n {
        let t = i as f32 / (n - 1) as f32;
        let prev = spine[i.saturating_sub(1)];
        let next = spine[(i + 1).min(n - 1)];
        let tan = next - prev;
        let len = tan.length();
        let normal = if len > 1e-5 {
            vec2(-tan.y / len, tan.x / len)
        } else {
            vec2(0.0, -1.0)
        };
        let end_taper = ((t * 5.0).min(1.0) * ((1.0 - t) * 5.0).min(1.0)).clamp(0.18, 1.0);
        let hw = (half_width_start + (half_width_end - half_width_start) * t) * end_taper;
        top_in.push(spine[i] + normal * hw);
        bot_in.push(spine[i] - normal * hw);
        top_out.push(spine[i] + normal * (hw + FEATHER_PX));
        bot_out.push(spine[i] - normal * (hw + FEATHER_PX));
    }

    // Order: [0..n) top_in, [n..2n) bot_in, [2n..3n) top_out, [3n..4n) bot_out.
    let mut mesh = Mesh::default();
    mesh.vertices.reserve(n * 4);
    mesh.indices.reserve((n - 1) * 18);
    for &p in &top_in {
        mesh.vertices.push(Vertex { pos: p, uv: WHITE_UV, color: fill });
    }
    for &p in &bot_in {
        mesh.vertices.push(Vertex { pos: p, uv: WHITE_UV, color: fill });
    }
    for &p in &top_out {
        mesh.vertices.push(Vertex { pos: p, uv: WHITE_UV, color: Color32::TRANSPARENT });
    }
    for &p in &bot_out {
        mesh.vertices.push(Vertex { pos: p, uv: WHITE_UV, color: Color32::TRANSPARENT });
    }

    let n_u = n as u32;
    for i in 0..(n_u - 1) {
        let ti0 = i;
        let ti1 = i + 1;
        let bi0 = n_u + i;
        let bi1 = n_u + i + 1;
        let to0 = 2 * n_u + i;
        let to1 = 2 * n_u + i + 1;
        let bo0 = 3 * n_u + i;
        let bo1 = 3 * n_u + i + 1;

        mesh.indices.extend_from_slice(&[ti0, ti1, bi1, ti0, bi1, bi0]);
        mesh.indices.extend_from_slice(&[to0, to1, ti1, to0, ti1, ti0]);
        mesh.indices.extend_from_slice(&[bi0, bi1, bo1, bi0, bo1, bo0]);
    }
    Shape::mesh(mesh)
}

/// Paints a clean M3E editorial poster backdrop using cached 35–65% sweeping curved wave ribbons,
/// pre-tessellated organic meshes, and subtle dashed contours (strictly `unorm_tint`).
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

    let (is_dark, palette_hash) = hash_backdrop_palette(palette);
    let q = |v: f32| v.round().clamp(-32768.0, 32767.0) as i32;
    let key = BackdropCacheKey {
        origin_x_q: q(viewport_rect.left()),
        origin_y_q: q(viewport_rect.top()),
        w_q: q(viewport_rect.width()),
        h_q: q(viewport_rect.height()),
        preset: preset as u8,
        dash_mode: dash_mode as u8,
        seed,
        is_dark,
        palette_hash,
    };

    let shapes = BACKDROP_GEOMETRY_CACHE.with(|cell| {
        cell.borrow_mut().get_or_build(key, || {
            let instances = generate_backdrop_composition(viewport_rect, preset, seed);
            let mut out = Vec::with_capacity(instances.len() + 24);
            let w = viewport_rect.width();
            let h = viewport_rect.height();
            let min_dim = w.min(h);
            let mut rng = SplitMix64::new(
                seed.wrapping_mul(0x517C_C1B7_2722_0A95) ^ (preset as u64).wrapping_add(1),
            );
            let flip_x = seed > 0 && (seed & 1) == 1;
            let flip_y = seed > 0 && (seed & 2) == 2;
            let map_pt = |nx: f32, ny: f32| -> Pos2 {
                let fx = if flip_x { 1.0 - nx } else { nx };
                let fy = if flip_y { 1.0 - ny } else { ny };
                pos2(viewport_rect.left() + fx * w, viewport_rect.top() + fy * h)
            };

            // 1) Clean sweeping oversized organic ribbons (35–65% viewport coverage) with clear tonal depth.
            let j0 = if seed == 0 { 0.0 } else { rng.range(-0.05, 0.05) };
            let j1 = if seed == 0 { 0.0 } else { rng.range(-0.05, 0.05) };
            let wave_specs: &[(Pos2, Pos2, Pos2, Pos2, f32, f32, Color32)] = match preset {
                M3eBackdropPreset::Flow => &[
                    (
                        map_pt(-0.08, 0.76 + j0),
                        map_pt(0.28, 0.20 + j1),
                        map_pt(0.68, 0.86 - j0),
                        map_pt(1.08, 0.30 - j1),
                        min_dim * 0.29,
                        min_dim * 0.21,
                        unorm_tint(palette.bg_pastel, 0.46),
                    ),
                    (
                        map_pt(0.06, 1.06 + j1),
                        map_pt(0.36, 0.56 - j0),
                        map_pt(0.74, 0.40 + j1),
                        map_pt(1.08, 0.08 - j0),
                        min_dim * 0.18,
                        min_dim * 0.22,
                        unorm_tint(palette.bg_lobe, 0.36),
                    ),
                ],
                M3eBackdropPreset::Editorial => &[
                    (
                        map_pt(-0.08, 0.84 + j0),
                        map_pt(0.30, 0.42 - j1),
                        map_pt(0.64, 0.92 + j0),
                        map_pt(1.08, 0.46 - j1),
                        min_dim * 0.28,
                        min_dim * 0.19,
                        unorm_tint(palette.bg_pastel, 0.44),
                    ),
                    (
                        map_pt(-0.06, 0.30 - j1),
                        map_pt(0.38, 0.08 + j0),
                        map_pt(0.74, 0.38 - j1),
                        map_pt(1.08, 0.14 + j0),
                        min_dim * 0.17,
                        min_dim * 0.15,
                        unorm_tint(palette.bg_scallop, 0.34),
                    ),
                ],
                M3eBackdropPreset::Tension => &[
                    (
                        map_pt(-0.08, 0.20 + j0),
                        map_pt(0.32, 0.68 - j1),
                        map_pt(0.70, 0.12 + j0),
                        map_pt(1.08, 0.62 - j1),
                        min_dim * 0.26,
                        min_dim * 0.20,
                        unorm_tint(palette.bg_lobe, 0.44),
                    ),
                    (
                        map_pt(-0.06, 0.96 - j1),
                        map_pt(0.42, 0.72 + j0),
                        map_pt(0.76, 0.98 - j1),
                        map_pt(1.08, 0.74 + j0),
                        min_dim * 0.16,
                        min_dim * 0.18,
                        unorm_tint(palette.bg_pastel, 0.34),
                    ),
                ],
                M3eBackdropPreset::Gallery => &[
                    (
                        map_pt(-0.08, 0.56 + j0),
                        map_pt(0.28, 0.16 + j1),
                        map_pt(0.72, 0.80 - j0),
                        map_pt(1.08, 0.28 + j1),
                        min_dim * 0.27,
                        min_dim * 0.22,
                        unorm_tint(palette.bg_scallop, 0.42),
                    ),
                    (
                        map_pt(0.08, 1.04 - j0),
                        map_pt(0.44, 0.66 + j1),
                        map_pt(0.78, 0.56 - j0),
                        map_pt(1.08, 0.82 + j1),
                        min_dim * 0.16,
                        min_dim * 0.19,
                        unorm_tint(palette.bg_lobe, 0.34),
                    ),
                ],
                M3eBackdropPreset::Minimal => &[
                    (
                        map_pt(0.10, 1.06 + j0),
                        map_pt(0.38, 0.58 - j1),
                        map_pt(0.72, 0.74 + j0),
                        map_pt(1.08, 0.32 - j1),
                        min_dim * 0.22,
                        min_dim * 0.17,
                        unorm_tint(palette.bg_pastel, 0.34),
                    ),
                ],
            };
            for &(p0, p1, p2, p3, w0, w1, col) in wave_specs {
                out.push(build_aa_wave_ribbon_shape([p0, p1, p2, p3], w0, w1, 64, col));
            }

            // 2) Soft dashed accent ribbon curve for Flow (or single subtle perimeter contour).
            if preset == M3eBackdropPreset::Flow {
                let dash_cb = CubicBezier {
                    p0: [map_pt(0.02, 0.44 + j0).x, map_pt(0.02, 0.44 + j0).y],
                    p1: [map_pt(0.34, 0.12 - j1).x, map_pt(0.34, 0.12 - j1).y],
                    p2: [map_pt(0.68, 0.74 + j0).x, map_pt(0.68, 0.74 + j0).y],
                    p3: [map_pt(0.98, 0.22 - j1).x, map_pt(0.98, 0.22 - j1).y],
                };
                let curve_pts: Vec<Pos2> = (0..=48)
                    .map(|i| {
                        let pt = dash_cb.eval(i as f32 / 48.0);
                        pos2(pt[0], pt[1])
                    })
                    .collect();
                push_dashed_closed_loop_shapes(
                    &mut out,
                    &curve_pts,
                    12.0,
                    10.0,
                    Stroke::new(1.5_f32, unorm_tint(palette.bg_dash, 0.30)),
                );
            }

            let mut contour_drawn = preset == M3eBackdropPreset::Flow;
            for inst in &instances {
                let poly = rotate_polygon(inst.kind.polygon(), inst.rotation_rad);
                let rect = Rect::from_center_size(inst.center, Vec2::splat(inst.radius * 2.0));
                let fill = match inst.tone_slot {
                    0 => unorm_tint(palette.bg_pastel, 0.32),
                    1 => unorm_tint(palette.bg_lobe, 0.29),
                    _ => unorm_tint(palette.bg_scallop, 0.27),
                };
                if let Some(shape) = build_polygon_mesh_shape(
                    rect,
                    &poly,
                    Some(inst.kind),
                    None,
                    fill,
                    Color32::WHITE,
                ) {
                    out.push(shape);
                }

                // Draw at most 1 subtle low-segment contour ring across the entire backdrop.
                if inst.dashed && !contour_drawn {
                    contour_drawn = true;
                    let dash_px = (inst.radius * 0.085).clamp(8.0, 14.0);
                    let pts = dashed_contour_vertices(inst.center, inst.radius, &poly, dash_mode);
                    let low_seg: Vec<Pos2> = pts.iter().step_by(3).copied().collect();
                    push_dashed_closed_loop_shapes(
                        &mut out,
                        &low_seg,
                        dash_px,
                        dash_px,
                        Stroke::new(1.4_f32, unorm_tint(palette.bg_dash, 0.26)),
                    );
                }
            }
            out
        })
    });

    for shape in shapes {
        clipped.add(shape);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct SubmergedCacheKey {
    width: u32,
    height: u32,
    rounding: CornerRadius,
    shape: SubmergedShape,
    layer: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum SubmergedShape {
    Today,
    Week,
    Streak,
    Tracks,
    Heatmap,
    Note,
}

thread_local! {
    static SUBMERGED_LRU: RefCell<BoundedMeshLru<SubmergedCacheKey, 64>> =
        RefCell::new(BoundedMeshLru::new());
}

/// Evaluates normalized top-edge Y (`0.0 = top`, `1.0 = bottom`) of a smooth cubic-Bézier
/// submerged wave crest across `u` in `0.0..=1.0`.
fn submerged_wave_crest_y(crest: [f32; 4], layer: u8, u: f32) -> f32 {
    let shift = if layer == 0 { 0.0_f32 } else { 0.11_f32 };
    let [y0, y1, y2, y3] = crest;
    let cb = CubicBezier {
        p0: [0.0, (y0 + shift).clamp(0.18, 0.88)],
        p1: [0.34, (y1 + shift).clamp(0.18, 0.88)],
        p2: [0.66, (y2 + shift).clamp(0.18, 0.88)],
        p3: [1.0, (y3 + shift).clamp(0.18, 0.88)],
    };
    cb.eval(u.clamp(0.0, 1.0))[1]
}

fn build_submerged_wave_mesh(
    w: f32,
    h: f32,
    corner_radius: CornerRadius,
    crest: [f32; 4],
    layer: u8,
) -> ClippedMeshParts {
    let local_rect = Rect::from_min_size(Pos2::ZERO, vec2(w, h));
    let clip_rect = local_rect.shrink(0.5);
    let segs = 40usize;
    let mut raw = Vec::with_capacity(segs + 24);
    let mut max_crest_y = clip_rect.top();
    for i in 0..=segs {
        let u = i as f32 / segs as f32;
        let x = clip_rect.left() + clip_rect.width() * u;
        let y = clip_rect.top() + clip_rect.height() * submerged_wave_crest_y(crest, layer, u);
        max_crest_y = max_crest_y.max(y);
        raw.push(pos2(x, y));
    }
    let first_crest_y = raw[0].y;
    let last_crest_y = raw[raw.len() - 1].y;
    // Trace bottom-right and bottom-left rounded corners only below the crest endpoints
    // so short tiles with large corner radii never fold upward.
    let r_se = f32::from(corner_radius.se)
        .min(clip_rect.width() * 0.5)
        .min(clip_rect.height() * 0.5);
    let r_sw = f32::from(corner_radius.sw)
        .min(clip_rect.width() * 0.5)
        .min(clip_rect.height() * 0.5);
    let se_c = pos2(clip_rect.right() - r_se, clip_rect.bottom() - r_se);
    let se_start_a = if r_se > 1e-3 && last_crest_y > se_c.y {
        ((last_crest_y - se_c.y) / r_se).clamp(0.0, 1.0).asin()
    } else {
        0.0
    };
    for s in 0..=8 {
        let a = se_start_a + (FRAC_PI_2 - se_start_a) * (s as f32 / 8.0);
        raw.push(pos2(se_c.x + r_se * a.cos(), se_c.y + r_se * a.sin()));
    }
    let sw_c = pos2(clip_rect.left() + r_sw, clip_rect.bottom() - r_sw);
    let sw_end_a = if r_sw > 1e-3 && first_crest_y > sw_c.y {
        PI - ((first_crest_y - sw_c.y) / r_sw).clamp(0.0, 1.0).asin()
    } else {
        PI
    };
    for s in 0..=8 {
        let a = FRAC_PI_2 + (sw_end_a - FRAC_PI_2) * (s as f32 / 8.0);
        raw.push(pos2(sw_c.x + r_sw * a.cos(), sw_c.y + r_sw * a.sin()));
    }
    // Keep fan center strictly inside the lower wave body and clip_rect.
    let center_y = ((max_crest_y + clip_rect.bottom()) * 0.5)
        .clamp(clip_rect.top() + 2.0, clip_rect.bottom() - 2.0);
    let center = pos2(clip_rect.center().x, center_y);
    let mut boundary = Vec::with_capacity(raw.len());
    for pt in raw {
        if rounded_rect_sdf_per_corner(clip_rect, corner_radius, pt) <= 0.0 {
            boundary.push(pt);
        } else {
            let mut lo = 0.0_f32;
            let mut hi = 1.0_f32;
            for _ in 0..10 {
                let mid = 0.5 * (lo + hi);
                let probe = center + (pt - center) * mid;
                if rounded_rect_sdf_per_corner(clip_rect, corner_radius, probe) <= 0.0 {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            boundary.push(center + (pt - center) * lo);
        }
    }
    finalize_clipped_boundary(clip_rect, corner_radius, center, &boundary)
}

fn submerged_subject_rect(rect: Rect, inset: bool) -> Rect {
    // Lock 1:1 square aspect ratio anchored off-corner for bottom-right bleed.
    let side = rect
        .height()
        .max(rect.width() * 0.72)
        .clamp(rect.height() * 0.88, rect.height() * 1.28);
    let origin = pos2(rect.right() - side * 0.76, rect.bottom() - side * 0.82);
    let subject = Rect::from_min_size(origin, Vec2::splat(side));
    if inset {
        Rect::from_center_size(subject.center(), Vec2::splat(side * 0.80))
    } else {
        subject
    }
}

fn build_submerged_subject_mesh(
    rect: Rect,
    rounding: CornerRadius,
    start: [f32; 2],
    curves: &[[[f32; 2]; 3]],
    inset: bool,
) -> ClippedMeshParts {
    let subject = submerged_subject_rect(rect, inset);
    let inner = rect.shrink(0.5);
    let mut boundary = Vec::with_capacity(curves.len() * 8);
    let mut p0 = start;
    for &[p1, p2, p3] in curves {
        let curve = CubicBezier { p0, p1, p2, p3 };
        for step in 0..8 {
            let [x, y] = curve.eval(step as f32 / 8.0);
            let point = subject.min + subject.size() * vec2(x, y);
            boundary.push(
                if rounded_rect_sdf_per_corner(inner, rounding, point) <= 0.0 {
                    point
                } else {
                    clamp_inside_rounded_rect_per_corner(inner, rounding, point)
                },
            );
        }
        p0 = p3;
    }
    let center = clamp_inside_rounded_rect_per_corner(inner, rounding, subject.center());
    finalize_clipped_boundary(inner, rounding, center, &boundary)
}

fn build_submerged_mesh(
    size: Vec2,
    rounding: CornerRadius,
    shape: SubmergedShape,
    layer: u8,
) -> ClippedMeshParts {
    use SubmergedShape::*;
    let (start, curves): (_, &[_]) = match shape {
        Today if layer == 0 => (
            [0.55, 0.06],
            &[
                [[0.83, 0.06], [1.03, 0.28], [1.03, 0.55]],
                [[1.03, 0.82], [0.83, 1.04], [0.55, 1.04]],
                [[0.27, 1.04], [0.07, 0.82], [0.07, 0.55]],
                [[0.07, 0.28], [0.27, 0.06], [0.55, 0.06]],
            ],
        ),
        Today => (
            [0.49, 0.30],
            &[
                [[0.49, 0.21], [0.62, 0.21], [0.62, 0.30]],
                [[0.62, 0.39], [0.62, 0.45], [0.62, 0.49]],
                [[0.67, 0.51], [0.74, 0.56], [0.80, 0.60]],
                [[0.88, 0.65], [0.81, 0.76], [0.73, 0.71]],
                [[0.66, 0.67], [0.59, 0.63], [0.54, 0.60]],
                [[0.50, 0.57], [0.49, 0.54], [0.49, 0.50]],
                [[0.49, 0.43], [0.49, 0.37], [0.49, 0.30]],
            ],
        ),
        Week => (
            [0.05, 0.68],
            &[
                [[0.05, 0.43], [0.12, 0.42], [0.20, 0.42]],
                [[0.29, 0.42], [0.29, 0.60], [0.34, 0.60]],
                [[0.43, 0.60], [0.31, 0.05], [0.53, 0.05]],
                [[0.74, 0.05], [0.62, 0.57], [0.70, 0.57]],
                [[0.76, 0.57], [0.73, 0.30], [0.87, 0.30]],
                [[1.02, 0.30], [1.03, 0.49], [1.03, 0.64]],
                [[1.03, 0.89], [0.91, 1.03], [0.78, 0.98]],
                [[0.68, 0.94], [0.68, 0.81], [0.63, 0.81]],
                [[0.57, 0.81], [0.57, 1.02], [0.43, 1.02]],
                [[0.32, 1.02], [0.32, 0.81], [0.26, 0.81]],
                [[0.20, 0.81], [0.24, 0.94], [0.15, 0.93]],
                [[0.08, 0.92], [0.05, 0.81], [0.05, 0.68]],
            ],
        ),
        Streak => (
            [0.71, 0.06],
            &[
                [[0.76, 0.03], [0.74, 0.14], [0.77, 0.22]],
                [[0.83, 0.41], [1.02, 0.53], [1.02, 0.74]],
                [[1.02, 0.93], [0.84, 1.04], [0.56, 1.04]],
                [[0.29, 1.04], [0.09, 0.96], [0.09, 0.75]],
                [[0.09, 0.62], [0.22, 0.42], [0.31, 0.37]],
                [[0.42, 0.30], [0.25, 0.58], [0.40, 0.55]],
                [[0.51, 0.53], [0.46, 0.22], [0.71, 0.06]],
            ],
        ),
        Tracks => (
            [0.53, 0.13],
            &[
                [[0.53, 0.02], [0.65, 0.01], [0.72, 0.08]],
                [[0.80, 0.16], [0.89, 0.22], [0.98, 0.25]],
                [[1.07, 0.28], [1.05, 0.44], [0.94, 0.43]],
                [[0.86, 0.42], [0.77, 0.38], [0.71, 0.34]],
                [[0.71, 0.51], [0.71, 0.66], [0.71, 0.77]],
                [[0.71, 0.94], [0.53, 1.04], [0.32, 1.04]],
                [[0.12, 1.04], [0.04, 0.96], [0.04, 0.82]],
                [[0.04, 0.65], [0.26, 0.54], [0.53, 0.59]],
                [[0.53, 0.47], [0.53, 0.27], [0.53, 0.13]],
            ],
        ),
        Heatmap => {
            return build_submerged_wave_mesh(
                size.x,
                size.y,
                rounding,
                [0.48, 0.71, 0.18, 0.36],
                layer,
            );
        }
        Note => {
            return build_submerged_wave_mesh(
                size.x,
                size.y,
                rounding,
                [0.88, 0.98, 0.88, 0.25],
                layer,
            );
        }
    };
    let rect = Rect::from_min_size(Pos2::ZERO, size);
    build_submerged_subject_mesh(rect, rounding, start, curves, layer == 1 && shape != Today)
}

/// Paints a two-tone watermark with rounded-rectangle SDF clipping and cached AA geometry.
pub(super) fn paint_submerged_shape(
    painter: &Painter,
    card_rect: Rect,
    corner_radius: CornerRadius,
    shape: SubmergedShape,
    back_fill: Color32,
    front_fill: Color32,
) {
    if card_rect.width() <= 6.0 || card_rect.height() <= 6.0 {
        return;
    }
    for (layer, fill) in [(0_u8, back_fill), (1_u8, front_fill)] {
        if fill == Color32::TRANSPARENT {
            continue;
        }
        let key = SubmergedCacheKey {
            width: card_rect.width().to_bits(),
            height: card_rect.height().to_bits(),
            rounding: corner_radius,
            shape,
            layer,
        };
        SUBMERGED_LRU.with(|cell| {
            let mut lru = cell.borrow_mut();
            let cached = lru.get_or_build(key, || {
                build_submerged_mesh(card_rect.size(), corner_radius, shape, layer)
            });
            emit_cached_clipped_mesh(painter, card_rect.min, cached, fill);
        });
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct SculptedPlaybarCacheKey {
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

/// Paints the 4th M3E player bar silhouette (`Sculpted Wave`):
/// a symmetric top-and-bottom **Infinity Ribbon** with continuous cubic Bézier contours that
/// gently pinch between Left Track | Center Transport | Right Seek/Vol zones and swell broadly
/// around the entire 5-button center transport cluster, with a `1.25px` AA feather ring.
pub fn paint_sculpted_wave_playbar(
    painter: &Painter,
    bar_rect: Rect,
    fill: Color32,
    is_playing: bool,
    breath_phase: f32,
) {
    if bar_rect.width() < 120.0 || bar_rect.height() < 44.0 {
        return;
    }
    let w = bar_rect.width();
    let h = bar_rect.height();
    let breath = if is_playing && breath_phase.is_finite() {
        (breath_phase.sin() * 0.5 + 0.5) * 2.0
    } else {
        0.0
    };
    let breath_q = if is_playing {
        (breath * 4.0).round() as i32
    } else {
        0
    };
    let key = SculptedPlaybarCacheKey {
        w_q: (w * 2.0).round() as i32,
        h_q: (h * 2.0).round() as i32,
        breath_q,
    };
    let quant_breath = (breath_q as f32) * 0.25;

    SCULPTED_PLAYBAR_LRU.with(|cell| {
        let mut lru = cell.borrow_mut();
        let cached = lru.get_or_build(key, || {
            let local_rect = Rect::from_min_size(Pos2::ZERO, vec2(w, h));
            let cx = local_rect.center().x;
            let wing_inset = (h * 0.068).clamp(4.5, 7.0);
            let wing_h = (h - 2.0 * wing_inset).max(32.0);
            let end_r = (wing_h * 0.5).min(38.0);
            let left_x = end_r;
            let right_x = w - end_r;

            let body_segs = 72usize;
            let cap_segs = 18usize;
            let mut boundary: Vec<Pos2> = Vec::with_capacity(body_segs * 2 + cap_segs * 2 + 4);

            // Top contour: left wing -> left pinch -> broad center swell -> right pinch -> right wing.
            for s in 0..=body_segs {
                let u = s as f32 / body_segs as f32;
                let x = left_x + (right_x - left_x) * u;
                let top_y = infinity_ribbon_inset(w, h, x, quant_breath);
                boundary.push(pos2(x, top_y));
            }

            // Right semicircular cap centered on mid_y.
            let mid_y = h * 0.5;
            let cap_rx = end_r;
            let cap_ry = wing_h * 0.5;
            for s in 1..cap_segs {
                let a = -FRAC_PI_2 + PI * (s as f32 / cap_segs as f32);
                boundary.push(pos2(right_x + cap_rx * a.cos(), mid_y + cap_ry * a.sin()));
            }

            // Bottom contour: exact mirror of top contour right-to-left.
            for s in 0..=body_segs {
                let u = 1.0 - (s as f32 / body_segs as f32);
                let x = left_x + (right_x - left_x) * u;
                let bot_y = h - infinity_ribbon_inset(w, h, x, quant_breath);
                boundary.push(pos2(x, bot_y));
            }

            // Left semicircular cap centered on mid_y.
            for s in 1..cap_segs {
                let a = FRAC_PI_2 + PI * (s as f32 / cap_segs as f32);
                boundary.push(pos2(left_x + cap_rx * a.cos(), mid_y + cap_ry * a.sin()));
            }

            let center = pos2(cx, mid_y);
            finalize_clipped_boundary(local_rect, CornerRadius::same(0), center, &boundary)
        });
        emit_cached_clipped_mesh(painter, bar_rect.min, cached, fill);
    });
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

/// Box-space `r_frac = 0.22` rounded-rect polygon matching `paint_rounded_artwork` pixel-for-pixel
/// at rest (`t = 0.0`) so hover morph transitions start with zero scale/corner snap.
pub(crate) fn hover_rest_rounded_rect_polygon() -> &'static ShapePolygon {
    static REST_POLY: OnceLock<ShapePolygon> = OnceLock::new();
    REST_POLY.get_or_init(|| {
        let r = 0.44_f32; // 0.22 * 2.0 in [-1.0, 1.0] box coordinates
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
    })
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

fn cached_shape_triangles_48() -> &'static [Vec<[u32; 3]>; SHAPE_COUNT] {
    static TRI_CACHE_48: OnceLock<[Vec<[u32; 3]>; SHAPE_COUNT]> = OnceLock::new();
    TRI_CACHE_48.get_or_init(|| build_lod_tri_cache(48))
}

fn cached_shape_triangles_96() -> &'static [Vec<[u32; 3]>; SHAPE_COUNT] {
    static TRI_CACHE_96: OnceLock<[Vec<[u32; 3]>; SHAPE_COUNT]> = OnceLock::new();
    TRI_CACHE_96.get_or_init(|| build_lod_tri_cache(96))
}

fn cached_shape_triangles_192() -> &'static [Vec<[u32; 3]>; SHAPE_COUNT] {
    static TRI_CACHE_192: OnceLock<[Vec<[u32; 3]>; SHAPE_COUNT]> = OnceLock::new();
    TRI_CACHE_192.get_or_init(|| build_lod_tri_cache(SHAPE_POINTS))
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

type ClippedMeshParts = (Vec<[f32; 2]>, Vec<[f32; 2]>, Option<[f32; 2]>, Vec<[u32; 3]>);

#[derive(Clone)]
struct CachedClippedMesh {
    rel_pts: Vec<[f32; 2]>,
    rel_feather_pts: Vec<[f32; 2]>,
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
        let (rel_pts, rel_feather_pts, rel_center, tris) = build();
        self.entries.insert(
            key,
            CachedClippedMesh {
                rel_pts,
                rel_feather_pts,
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
    clip_rect: Rect,
    corner_radius: CornerRadius,
    center: Pos2,
    boundary: &[Pos2],
) -> ClippedMeshParts {
    let origin = clip_rect.min;
    let feather_bounds = clip_rect.expand(0.5);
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
            feather_bounds,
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
    cached: &CachedClippedMesh,
    fill: Color32,
) {
    if cached.tris.is_empty() || cached.rel_pts.is_empty() {
        return;
    }
    let n = cached.rel_pts.len();
    let mut mesh = Mesh::default();
    mesh.vertices
        .reserve(n * 2 + usize::from(cached.rel_center.is_some()));
    mesh.indices.reserve(cached.tris.len() * 3 + n * 6);
    for &[rx, ry] in &cached.rel_pts {
        mesh.vertices.push(Vertex {
            pos: pos2(origin.x + rx, origin.y + ry),
            uv: WHITE_UV,
            color: fill,
        });
    }
    for &[fx, fy] in &cached.rel_feather_pts {
        mesh.vertices.push(Vertex {
            pos: pos2(origin.x + fx, origin.y + fy),
            uv: WHITE_UV,
            color: Color32::TRANSPARENT,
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

    let lod = polygon_lod_points(shape_rect.width().max(shape_rect.height()));
    let stride = (SHAPE_POINTS / lod).max(1);
    let mut boundary = Vec::with_capacity(lod);
    for i in 0..lod {
        let [px, py] = poly.points[i * stride];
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

    finalize_clipped_boundary(clip_rect, corner_radius, center, &boundary)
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
        for [a, b, c] in ear_clip_triangulate(&inner_pos[..lod]) {
            mesh.indices.extend_from_slice(&[a, b, c]);
        }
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

fn paint_four_point_star(painter: &Painter, star_c: Pos2, sr: f32, star_color: Color32) {
    let si = sr * 0.24;
    let tips = [
        pos2(star_c.x, star_c.y - sr),
        pos2(star_c.x + sr, star_c.y),
        pos2(star_c.x, star_c.y + sr),
        pos2(star_c.x - sr, star_c.y),
    ];
    let mut ring = Vec::with_capacity(32);
    for seg in 0..4usize {
        let p0 = tips[seg];
        let p3 = tips[(seg + 1) % 4];
        let ctrl = pos2(
            star_c.x + (if seg == 0 || seg == 1 { si } else { -si }),
            star_c.y + (if seg == 1 || seg == 2 { si } else { -si }),
        );
        let cb = CubicBezier {
            p0: [p0.x, p0.y],
            p1: [p0.x + (ctrl.x - p0.x) * 0.72, p0.y + (ctrl.y - p0.y) * 0.72],
            p2: [p3.x + (ctrl.x - p3.x) * 0.72, p3.y + (ctrl.y - p3.y) * 0.72],
            p3: [p3.x, p3.y],
        };
        for s in 0..8usize {
            let pt = cb.eval(s as f32 / 8.0);
            ring.push(pos2(pt[0], pt[1]));
        }
    }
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

fn paint_night_emblem(painter: &Painter, center: Pos2, r: f32, icon_color: Color32) {
    // True concave crescent polygon (zero background cutout circle / halo artifacts).
    let moon_c = pos2(center.x - r * 0.10, center.y + r * 0.04);
    let outer_r = r * 0.54;
    let inner_r = outer_r * 0.80;
    let d = outer_r * 0.50;
    let ix = (outer_r * outer_r + d * d - inner_r * inner_r) / (2.0 * d);
    let iy = (outer_r * outer_r - ix * ix).max(0.0).sqrt();
    let a0 = iy.atan2(ix);
    let b_top = (-iy).atan2(ix - d);
    let b_bot = iy.atan2(ix - d) - TAU;
    let (st, ct) = (-0.68_f32).sin_cos();
    let xform = |lx: f32, ly: f32| pos2(moon_c.x + lx * ct - ly * st, moon_c.y + lx * st + ly * ct);

    let mut crescent = Vec::with_capacity(36);
    for step in 0..=20 {
        let ang = a0 + (TAU - 2.0 * a0) * (step as f32 / 20.0);
        let (s, c) = ang.sin_cos();
        crescent.push(xform(c * outer_r, s * outer_r));
    }
    for step in 1..16 {
        let ang = b_top + (b_bot - b_top) * (step as f32 / 16.0);
        let (s, c) = ang.sin_cos();
        crescent.push(xform(d + c * inner_r, s * inner_r));
    }
    let tris = ear_clip_triangulate(&crescent);
    let cn = crescent.len();
    if !tris.is_empty() && cn >= 3 {
        let mut moon_mesh = Mesh::default();
        moon_mesh.vertices.reserve(2 * cn);
        moon_mesh.indices.reserve(tris.len() * 3 + cn * 6);
        for &pt in &crescent {
            moon_mesh.vertices.push(Vertex {
                pos: pt,
                uv: WHITE_UV,
                color: icon_color,
            });
        }
        for i in 0..cn {
            let p_prev = crescent[(i + cn - 1) % cn];
            let p_curr = crescent[i];
            let p_next = crescent[(i + 1) % cn];
            let e0 = p_curr - p_prev;
            let e1 = p_next - p_curr;
            let n0 = vec2(e0.y, -e0.x).normalized();
            let n1 = vec2(e1.y, -e1.x).normalized();
            let out_n = (n0 + n1).normalized();
            moon_mesh.vertices.push(Vertex {
                pos: p_curr + out_n * 0.75,
                uv: WHITE_UV,
                color: Color32::TRANSPARENT,
            });
        }
        for &[a, b, c] in &tris {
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
        M3eShapeKind::Cookie4 => resample_uniform(&sample_polar(|phi| {
            0.86 + 0.12 * (4.0 * phi).cos() + 0.02 * (8.0 * phi).cos()
        })),
        M3eShapeKind::Cookie7 => resample_uniform(&sample_polar(|phi| {
            0.895 + 0.093 * (7.0 * phi).cos() + 0.012 * (14.0 * phi).cos()
        })),
        M3eShapeKind::Cookie9 => resample_uniform(&sample_polar(|phi| {
            0.905 + 0.085 * (9.0 * phi).cos() + 0.010 * (18.0 * phi).cos()
        })),
        M3eShapeKind::Cookie12 => resample_uniform(&sample_polar(|phi| {
            0.928 + 0.066 * (12.0 * phi).cos() + 0.006 * (24.0 * phi).cos()
        })),
        M3eShapeKind::Clover4 => resample_uniform(&sample_polar(|phi| {
            0.76 + 0.20 * (4.0 * phi).cos() + 0.04 * (8.0 * phi).cos()
        })),
        M3eShapeKind::Clover8 => resample_uniform(&sample_polar(|phi| {
            0.852 + 0.13 * (8.0 * phi).cos() + 0.018 * (16.0 * phi).cos()
        })),
        M3eShapeKind::SoftBurst => {
            resample_uniform(&sample_polar(|phi| 0.90 + 0.10 * (10.0 * phi).cos()))
        }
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
        M3eShapeKind::Flower => resample_uniform(&sample_polar(|phi| {
            0.815 + 0.155 * (6.0 * phi).cos() + 0.03 * (12.0 * phi).cos()
        })),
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
        M3eShapeKind::Puffy => resample_uniform(&sample_polar(|phi| {
            0.87 + 0.11 * (4.0 * phi).cos() + 0.02 * (8.0 * phi).cos()
        })),
        M3eShapeKind::VerySunny => resample_uniform(
            &RoundedPolygon::star(
                12,
                1.0,
                0.70,
                CornerRounding::new(0.10, 0.35),
                CornerRounding::new(0.09, 0.35),
            )
            .sample_dense(24),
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
        M3eShapeKind::Cookie6Sided => resample_uniform(&sample_polar(|phi| {
            0.885 + 0.10 * (6.0 * phi).cos() + 0.015 * (12.0 * phi).cos()
        })),
        M3eShapeKind::Ghostish => resample_uniform(&build_smooth_ghostish()),
        M3eShapeKind::Burst => resample_uniform(
            &RoundedPolygon::star(
                14,
                1.0,
                0.64,
                CornerRounding::new(0.08, 0.30),
                CornerRounding::new(0.08, 0.30),
            )
            .sample_dense(20),
        ),
        M3eShapeKind::Boom => resample_uniform(&build_irregular_boom(false)),
        M3eShapeKind::SoftBoom => resample_uniform(&build_irregular_boom(true)),
        M3eShapeKind::PuffyDiamond => {
            let raw = sample_polar(|phi| 0.86 + 0.14 * (4.0 * phi).cos());
            resample_uniform(&scale_xy(&raw, 0.88, 1.0))
        }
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
        M3eShapeKind::Heart => resample_uniform(&build_heart()),
    }
}

fn build_heart() -> Vec<[f32; 2]> {
    // The cleft and tip have horizontal tangents where the mirrored halves meet.
    // Collinear handles at the lobe and cheek joins keep the silhouette continuous.
    let right = [
        CubicBezier {
            p0: [0.0, -0.46],
            p1: [0.19, -0.46],
            p2: [0.19, -0.90],
            p3: [0.50, -0.90],
        },
        CubicBezier {
            p0: [0.50, -0.90],
            p1: [0.81, -0.90],
            p2: [1.02, -0.68],
            p3: [1.0, -0.36],
        },
        CubicBezier {
            p0: [1.0, -0.36],
            p1: [0.98, -0.04],
            p2: [0.78, 0.25],
            p3: [0.51, 0.51],
        },
        CubicBezier {
            p0: [0.51, 0.51],
            p1: [0.24, 0.77],
            p2: [0.12, 0.89],
            p3: [0.0, 0.89],
        },
    ];
    let half: Vec<_> = right
        .iter()
        .flat_map(|segment| (0..64).map(|i| segment.eval(i as f32 / 64.0)))
        .collect();
    half.iter()
        .copied()
        .chain([right[3].p3])
        .chain(half[1..].iter().rev().map(|&[x, y]| [-x, y]))
        .collect()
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
    RoundedPolygon::from_vertices(&vertices, &rounding).sample_dense(24)
}

fn build_smooth_ghostish() -> Vec<[f32; 2]> {
    let mut pts = Vec::with_capacity(1024);
    // Smooth elliptical top dome (theta: PI -> 0, clockwise over 12 o'clock).
    let dome_steps = 512usize;
    for i in 0..=dome_steps {
        let theta = PI * (1.0 - i as f32 / dome_steps as f32);
        pts.push([0.84 * theta.cos(), -0.06 - 0.94 * theta.sin()]);
    }
    // Right flank down to corner fillet start.
    let flank_steps = 64usize;
    for i in 1..=flank_steps {
        let u = i as f32 / flank_steps as f32;
        pts.push([0.84, -0.06 + 0.68 * u]);
    }
    // Bottom-right quarter-circle fillet (0 -> PI/2).
    let corner_steps = 48usize;
    for i in 1..=corner_steps {
        let a = FRAC_PI_2 * (i as f32 / corner_steps as f32);
        pts.push([0.68 + 0.16 * a.cos(), 0.62 + 0.16 * a.sin()]);
    }
    // Smooth 3-lobe scalloped bottom with zero slope at both ends for C^1 join.
    let wave_steps = 256usize;
    for i in 1..wave_steps {
        let u = i as f32 / wave_steps as f32;
        let x = 0.68 - 1.36 * u;
        let y = 0.78 - 0.11 * (1.0 - (4.0 * PI * u).cos());
        pts.push([x, y]);
    }
    // Bottom-left quarter-circle fillet (PI/2 -> PI).
    for i in 0..=corner_steps {
        let a = FRAC_PI_2 + FRAC_PI_2 * (i as f32 / corner_steps as f32);
        pts.push([-0.68 + 0.16 * a.cos(), 0.62 + 0.16 * a.sin()]);
    }
    // Left flank back up to top dome (-0.84, -0.06).
    for i in 1..flank_steps {
        let u = i as f32 / flank_steps as f32;
        pts.push([-0.84, 0.62 - 0.68 * u]);
    }
    pts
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
    RoundedPolygon::from_vertices(&pts, &[CornerRounding::new(0.10, 0.35); 20]).sample_dense(20)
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
    RoundedPolygon::from_vertices(&pts, &[CornerRounding::new(0.11, 0.35); 16]).sample_dense(20)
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
    fn all_shape_contours_bound_the_turn_per_resampled_vertex() {
        let mut tight_turns = Vec::new();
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
            if max_turn > 28.0 {
                tight_turns.push((kind, max_turn));
            }
        }
        assert!(
            tight_turns.is_empty(),
            "tight contour turns: {tight_turns:?}"
        );
    }

    #[test]
    fn all_37_shapes_have_192_finite_points_unit_radius_cw_winding_and_top_phase() {
        const { assert!(SHAPE_POINTS >= 192) };
        const { assert!(SHAPE_POINTS == 192) };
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
                    M3eBackdropDashMode::OuterHalo,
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
                    M3eBackdropDashMode::OuterHalo,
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
                    assert!(
                        !placed.is_empty(),
                        "Preset {preset:?} seed={seed} must emit shapes"
                    );
                    let expected_count = match preset {
                        M3eBackdropPreset::Editorial | M3eBackdropPreset::Tension => 4,
                        M3eBackdropPreset::Gallery => 5,
                        M3eBackdropPreset::Minimal => 2,
                        M3eBackdropPreset::Flow => 3,
                    };
                    assert_eq!(
                        placed.len(),
                        expected_count,
                        "preset {preset:?} must emit {expected_count} shapes"
                    );
                    let min_dim = vp.width().min(vp.height());
                    for i in 0..placed.len() {
                        assert!(
                            placed[i].radius >= min_dim * 0.15,
                            "Small decorative stamps must be excluded from backdrop ({preset:?}: r={})",
                            placed[i].radius
                        );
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
            .filter(|c| matches!(&c.shape, Shape::Mesh(m) if m.vertices.len() == 65 && m.indices.len() == 288))
            .count();
        assert_eq!(star_meshes, 2, "night sparkles must render as 2 65-vertex AA-feathered cubic Meshes");
        let has_concave_path_8 = out.shapes.iter().any(|c| match &c.shape {
            Shape::Path(p) => p.points.len() == 8 && p.fill != Color32::TRANSPARENT,
            _ => false,
        });
        assert!(!has_concave_path_8, "must never pass 8-vertex concave star to convex_polygon");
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
                            M3eBackdropDashMode::OuterHalo,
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

        // Verify both solid and feather vertices stay clipped on short/narrow/wide rounded tiles.
        for (tw, th, r) in [(84.0_f32, 30.0_f32, 18_u8), (96.0, 180.0, 22), (180.0, 96.0, 22), (260.0, 180.0, 32)] {
            let cr = CornerRadius::same(r);
            let size = vec2(tw, th);
            let rect = Rect::from_min_size(Pos2::ZERO, size);
            let base_subj = submerged_subject_rect(rect, false);
            let inset_subj = submerged_subject_rect(rect, true);
            assert!((base_subj.width() - base_subj.height()).abs() < 1e-3, "subject must lock 1:1 aspect ratio");
            assert!((inset_subj.width() - inset_subj.height()).abs() < 1e-3, "inset subject must lock 1:1 aspect ratio");
            assert!((base_subj.center() - inset_subj.center()).length() < 1e-3, "inset layer must stay concentric");
            assert!(base_subj.right() > rect.right() && base_subj.bottom() > rect.bottom(), "subject must bleed past bottom-right");
            for shape in [SubmergedShape::Today, SubmergedShape::Week, SubmergedShape::Streak, SubmergedShape::Tracks, SubmergedShape::Heatmap, SubmergedShape::Note] {
                for layer in 0..2u8 {
                    let (rel_pts, feather, center, tris) = build_submerged_mesh(size, cr, shape, layer);
                    assert!(!tris.is_empty());
                    for &[x, y] in rel_pts.iter().chain(&feather).chain(&center) {
                        let sdf = rounded_rect_sdf_per_corner(rect, cr, pos2(x + 0.5, y + 0.5));
                        assert!(sdf <= 0.01, "{shape:?} layer={layer} escaped clip by {sdf}");
                    }
                }
            }
        }
    }
}
