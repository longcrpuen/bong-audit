//! Pure-Rust signed distance field (SDF) geometry for Bông's living cloud mascot.
//!
//! Coordinate convention matches egui screen space: `+x` right, `+y` down, `-y` up.
//! The normalized zero-isosurface is centered at `(0, 0)` with half-width `1.0`
//! (`x` in `[-1.0, 1.0]`, `y` in `[-0.718, 0.718]`, width/height ratio ≈ `1.39 : 1`)
//! and a softly flattened bottom edge so the mascot perches cleanly on the Playbar.

use std::cell::RefCell;
use std::f32::consts::TAU;

use egui::{Pos2, Vec2, pos2, vec2};

/// Raw cloud lobes `(center_x, center_y, radius)` before centering/normalization.
const RAW_LOBES: [(f32, f32, f32); 6] = [
    (-0.02, -0.26, 0.43), // upper-center main crown
    (-0.50, -0.06, 0.34), // upper-left shoulder
    (0.48, -0.02, 0.32),  // upper-right shoulder
    (-0.56, 0.35, 0.33),  // lower-left base
    (0.56, 0.35, 0.33),   // lower-right base
    (0.00, 0.28, 0.47),   // lower-center belly
];

const K_LOBE: f32 = 0.04;
const RAW_BOTTOM_Y: f32 = 0.59;
const K_BOTTOM: f32 = 0.05;

// Normalization transform mapping the raw zero-isosurface to center (0, 0) and half-width 1.0.
// Derived numerically from raw bounds x=[-0.890, 0.890], y=[-0.690, 0.588] (ratio ≈ 1.393).
const RAW_CENTER_X: f32 = 0.0;
const RAW_CENTER_Y: f32 = -0.051;
const NORM_SCALE: f32 = 1.0 / 0.890;

const CONTOUR_SAMPLES: usize = 144;
const PUFF_COUNT: usize = 16;

const MATRIX_PRESET_A: (usize, usize) = (14, 10);
const MATRIX_PRESET_B: (usize, usize) = (20, 15);

/// Active cell sampled from the normalized cloud SDF for matrix/LED rendering modes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MatrixCell {
    pub col: usize,
    pub row: usize,
    pub norm_pos: Vec2,
    pub sdf_depth: f32,
}

#[derive(Clone, Copy)]
struct CloudMetrics {
    min: Vec2,
    max: Vec2,
    max_depth: f32,
}

struct MatrixCache {
    small: Option<Vec<MatrixCell>>,
    large: Option<Vec<MatrixCell>>,
}

thread_local! {
    static CLOUD_METRICS: RefCell<Option<CloudMetrics>> = const { RefCell::new(None) };
    static CONTOUR_CACHE: RefCell<Option<Vec<(Vec2, f32)>>> = const { RefCell::new(None) };
    static PUFF_CACHE: RefCell<Option<Vec<(Vec2, f32)>>> = const { RefCell::new(None) };
    static MATRIX_CACHE: RefCell<MatrixCache> = const {
        RefCell::new(MatrixCache {
            small: None,
            large: None,
        })
    };
}

/// Polynomial smooth minimum (`k > 0` blends smoothly; `k <= 0` falls back to hard min).
#[inline]
pub fn smin(a: f32, b: f32, k: f32) -> f32 {
    if k <= 0.0 {
        return a.min(b);
    }
    let h = (k - (a - b).abs()).max(0.0) / k;
    a.min(b) - h * h * k * 0.25
}

/// Polynomial smooth maximum, dual of [`smin`].
#[inline]
pub fn smax(a: f32, b: f32, k: f32) -> f32 {
    -smin(-a, -b, k)
}

#[inline]
fn raw_cloud_sdf(x: f32, y: f32) -> f32 {
    let mut d = f32::INFINITY;
    for &(cx, cy, r) in &RAW_LOBES {
        let di = (x - cx).hypot(y - cy) - r;
        d = smin(d, di, K_LOBE);
    }
    smax(d, y - RAW_BOTTOM_Y, K_BOTTOM)
}

/// Signed distance to the normalized flat-bottom cloud silhouette.
///
/// Negative values are inside the cloud, `0.0` lies on the contour, and positive values are outside.
#[inline]
pub fn cloud_sdf(p: Vec2) -> f32 {
    let rx = RAW_CENTER_X + p.x / NORM_SCALE;
    let ry = RAW_CENTER_Y + p.y / NORM_SCALE;
    raw_cloud_sdf(rx, ry) * NORM_SCALE
}

fn compute_cloud_metrics() -> CloudMetrics {
    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    let mut min_d = f32::INFINITY;

    let nx = 240usize;
    let ny = 200usize;
    for iy in 0..=ny {
        let y = -1.0 + (iy as f32 / ny as f32) * 2.0;
        for ix in 0..=nx {
            let x = -1.15 + (ix as f32 / nx as f32) * 2.30;
            let d = cloud_sdf(vec2(x, y));
            if d <= 0.0 {
                min_x = min_x.min(x);
                max_x = max_x.max(x);
                min_y = min_y.min(y);
                max_y = max_y.max(y);
                min_d = min_d.min(d);
            }
        }
    }

    let refine = |mut lo: Vec2, mut hi: Vec2| -> Vec2 {
        for _ in 0..16 {
            let mid = (lo + hi) * 0.5;
            if cloud_sdf(mid) <= 0.0 {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        lo
    };

    // Refine the four cardinal extrema so bounds match the zero-isosurface tightly.
    let step = 0.02;
    let top_y = refine(vec2(0.0, min_y), vec2(0.0, min_y - step)).y;
    let bot_y = refine(vec2(0.0, max_y), vec2(0.0, max_y + step)).y;
    let mut refined_min_x = min_x;
    let mut refined_max_x = max_x;
    for i in 0..=64 {
        let y = min_y + (i as f32 / 64.0) * (max_y - min_y);
        if cloud_sdf(vec2(min_x, y)) <= 0.0 {
            refined_min_x = refined_min_x.min(refine(vec2(min_x, y), vec2(min_x - step, y)).x);
        }
        if cloud_sdf(vec2(max_x, y)) <= 0.0 {
            refined_max_x = refined_max_x.max(refine(vec2(max_x, y), vec2(max_x + step, y)).x);
        }
    }

    CloudMetrics {
        min: vec2(refined_min_x, top_y),
        max: vec2(refined_max_x, bot_y),
        max_depth: (-min_d).max(1e-4),
    }
}

fn cloud_metrics() -> CloudMetrics {
    CLOUD_METRICS.with(|slot| {
        let mut borrow = slot.borrow_mut();
        *borrow.get_or_insert_with(compute_cloud_metrics)
    })
}

/// Cached `(min, max)` bounding box of the normalized cloud zero-isosurface.
pub fn cloud_bounds_normalized() -> (Vec2, Vec2) {
    let m = cloud_metrics();
    (m.min, m.max)
}

fn ray_hit_boundary(angle: f32) -> Vec2 {
    let dir = vec2(angle.cos(), angle.sin());
    let mut lo = 0.0_f32;
    let mut hi = 1.35_f32;
    // Ensure `hi` is strictly outside the cloud before bisecting.
    while cloud_sdf(dir * hi) <= 0.0 && hi < 2.5 {
        hi += 0.25;
    }
    for _ in 0..18 {
        let mid = 0.5 * (lo + hi);
        if cloud_sdf(dir * mid) <= 0.0 {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    dir * (0.5 * (lo + hi))
}

fn with_cached_contour<R>(f: impl FnOnce(&[(Vec2, f32)]) -> R) -> R {
    CONTOUR_CACHE.with(|slot| {
        let mut borrow = slot.borrow_mut();
        let pts = borrow.get_or_insert_with(|| {
            (0..CONTOUR_SAMPLES)
                .map(|i| {
                    let angle = TAU * (i as f32) / (CONTOUR_SAMPLES as f32);
                    (ray_hit_boundary(angle), angle)
                })
                .collect()
        });
        f(pts)
    })
}

/// Samples the 144-point ray-bisected cloud contour transformed to screen space.
///
/// `radius` scales the normalized half-width (`1.0`). When `phase != 0.0`, a gentle
/// harmonic breathing wobble is applied while keeping the flat bottom grounded.
pub fn sample_cloud_contour(
    center: Pos2,
    radius: f32,
    squash_x: f32,
    squash_y: f32,
    phase: f32,
) -> Vec<Pos2> {
    let sx = radius * squash_x;
    let sy = radius * squash_y;
    let apply_wobble = phase != 0.0;

    with_cached_contour(|pts| {
        pts.iter()
            .map(|&(p, angle)| {
                let wobble = if apply_wobble {
                    // Attenuate wobble near the flat base so the perch stays steady.
                    let base_damp = (1.0 - ((p.y - 0.45) / 0.30).clamp(0.0, 1.0)).max(0.15);
                    let wave = 0.014 * (angle * 3.0 + phase).sin()
                        + 0.006 * (angle * 5.0 - phase * 1.3).cos();
                    1.0 + wave * base_damp
                } else {
                    1.0
                };
                pos2(center.x + p.x * wobble * sx, center.y + p.y * wobble * sy)
            })
            .collect()
    })
}

fn compute_fluffy_puffs() -> Vec<(Vec2, f32)> {
    with_cached_contour(|contour| {
        let n = contour.len();
        let mut arc = Vec::with_capacity(n + 1);
        arc.push(0.0_f32);
        let mut total = 0.0_f32;
        for i in 0..n {
            let a = contour[i].0;
            let b = contour[(i + 1) % n].0;
            total += (b - a).length();
            arc.push(total);
        }

        let mut puffs = Vec::with_capacity(PUFF_COUNT);
        let mut seg = 0usize;
        for k in 0..PUFF_COUNT {
            let target = total * (k as f32) / (PUFF_COUNT as f32);
            while seg + 1 < n && arc[seg + 1] < target {
                seg += 1;
            }
            let seg_len = (arc[seg + 1] - arc[seg]).max(1e-6);
            let t = ((target - arc[seg]) / seg_len).clamp(0.0, 1.0);
            let a = contour[seg].0;
            let b = contour[(seg + 1) % n].0;
            let pt = a + (b - a) * t;

            // Keep upper crown/shoulder puffs plump and taper slightly along the flat base.
            let is_bottom = ((pt.y - 0.42) / 0.30).clamp(0.0, 1.0);
            let rel_r = 0.19 - 0.07 * is_bottom + 0.02 * ((k as f32 * 1.7).sin());
            let len = pt.length().max(1e-4);
            let inset = 0.06 + 0.05 * is_bottom;
            let anchor = pt - (pt / len) * inset;
            puffs.push((anchor, rel_r));
        }
        puffs
    })
}

/// Borrows the 16 cached perimeter cotton-puff anchors without cloning.
pub fn with_cached_fluffy_puffs<R>(f: impl FnOnce(&[(Vec2, f32)]) -> R) -> R {
    PUFF_CACHE.with(|slot| {
        let mut borrow = slot.borrow_mut();
        let puffs = borrow.get_or_insert_with(compute_fluffy_puffs);
        f(puffs)
    })
}

/// Returns 16 cached perimeter cotton-puff anchors `(normalized_pos, relative_radius)`
/// distributed evenly by arc length along the cloud contour.
#[cfg(test)]
pub fn sample_fluffy_puffs() -> Vec<(Vec2, f32)> {
    with_cached_fluffy_puffs(|puffs| puffs.to_vec())
}

fn compute_matrix_grid(cols: usize, rows: usize) -> Vec<MatrixCell> {
    if cols == 0 || rows == 0 {
        return Vec::new();
    }
    let m = cloud_metrics();
    let pad_x = (m.max.x - m.min.x) * 0.01;
    let pad_y = (m.max.y - m.min.y) * 0.01;
    let x0 = m.min.x - pad_x;
    let x1 = m.max.x + pad_x;
    let y0 = m.min.y - pad_y;
    let y1 = m.max.y + pad_y;

    let mut cells = Vec::new();
    for row in 0..rows {
        let py = y0 + ((row as f32) + 0.5) / (rows as f32) * (y1 - y0);
        for col in 0..cols {
            let px = x0 + ((col as f32) + 0.5) / (cols as f32) * (x1 - x0);
            let norm_pos = vec2(px, py);
            let d = cloud_sdf(norm_pos);
            if d <= 0.0 {
                let sdf_depth = (-d / m.max_depth).clamp(0.0, 1.0);
                cells.push(MatrixCell {
                    col,
                    row,
                    norm_pos,
                    sdf_depth,
                });
            }
        }
    }
    cells
}

/// Borrows active grid cells strictly inside the cloud (`cloud_sdf(p) <= 0.0`), avoiding
/// per-frame `Vec` cloning for the cached `(14, 10)` and `(20, 15)` resolutions.
pub fn with_cached_matrix_grid<R>(
    cols: usize,
    rows: usize,
    f: impl FnOnce(&[MatrixCell]) -> R,
) -> R {
    if (cols, rows) == MATRIX_PRESET_A {
        return MATRIX_CACHE.with(|cache| {
            let mut c = cache.borrow_mut();
            let cells = c.small.get_or_insert_with(|| compute_matrix_grid(cols, rows));
            f(cells)
        });
    }
    if (cols, rows) == MATRIX_PRESET_B {
        return MATRIX_CACHE.with(|cache| {
            let mut c = cache.borrow_mut();
            let cells = c.large.get_or_insert_with(|| compute_matrix_grid(cols, rows));
            f(cells)
        });
    }
    let cells = compute_matrix_grid(cols, rows);
    f(&cells)
}

/// Samples active grid cells strictly inside the cloud (`cloud_sdf(p) <= 0.0`).
///
/// The canonical `(14, 10)` and `(20, 15)` resolutions are memoized in a bounded
/// 2-slot thread-local cache.
#[cfg(test)]
pub fn sample_matrix_grid(cols: usize, rows: usize) -> Vec<MatrixCell> {
    with_cached_matrix_grid(cols, rows, |cells| cells.to_vec())
}

/// Canonical normalized `(left_eye, right_eye)` anchors centered in the cloud face region.
#[inline]
pub fn cloud_eye_anchors() -> (Vec2, Vec2) {
    (vec2(-0.27, 0.14), vec2(0.27, 0.14))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cloud_bounds_have_flat_bottom_cloud_proportions() {
        let (min, max) = cloud_bounds_normalized();
        let w = max.x - min.x;
        let h = max.y - min.y;
        let ratio = w / h;
        assert!(
            (1.36..=1.41).contains(&ratio),
            "expected cloud width/height ratio near 1.39, got {ratio:.4} (bounds {min:?}..{max:?})"
        );
        // Bottom should stay wide and flat right above max.y.
        assert!(cloud_sdf(vec2(-0.85, max.y - 0.04)) <= 0.0);
        assert!(cloud_sdf(vec2(0.85, max.y - 0.04)) <= 0.0);
        // Upper corners must be clearly outside so the top reads as scalloped puffs, not a box.
        assert!(cloud_sdf(vec2(-0.85, min.y + 0.08)) > 0.0);
        assert!(cloud_sdf(vec2(0.85, min.y + 0.08)) > 0.0);
    }

    #[test]
    fn contour_puffs_and_matrix_grids_are_well_formed() {
        let contour = sample_cloud_contour(Pos2::ZERO, 40.0, 1.0, 1.0, 0.0);
        assert_eq!(contour.len(), CONTOUR_SAMPLES);
        assert!(contour.iter().all(|p| p.x.is_finite() && p.y.is_finite()));

        let puffs = sample_fluffy_puffs();
        assert_eq!(puffs.len(), PUFF_COUNT);
        assert!(puffs.iter().all(|&(p, r)| cloud_sdf(p) <= 0.0 && r > 0.0));

        let small = sample_matrix_grid(14, 10);
        let large = sample_matrix_grid(20, 15);
        assert!(!small.is_empty() && small.len() < 140);
        assert!(!large.is_empty() && large.len() < 300);
        assert!(small.iter().all(|c| cloud_sdf(c.norm_pos) <= 0.0));
        assert!(large.iter().all(|c| cloud_sdf(c.norm_pos) <= 0.0));

        let (left, right) = cloud_eye_anchors();
        assert!(cloud_sdf(left) < 0.0);
        assert!(cloud_sdf(right) < 0.0);
    }
}
