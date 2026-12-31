//! Material 3 Expressive (M3E) OKLCH color engine:
//! - Chroma-weighted 30-bin dominant hue seed extractor
//! - 9 Material 3 dynamic schemes × 3 contrast levels × Dark/Light tonal palette generator
//! - Deterministic WCAG 2.1 contrast enforcement & D3D11 UNORM-safe state-layer helpers

use std::collections::BTreeMap;

use egui::Color32;

pub use bong::config::{
    DEFAULT_M3E_SEED, M3eColorPreset, M3eColorScheme, M3eContrast, M3eSeedSource, parse_hex_rgb,
};

use crate::ui::artwork::{oklch_to_color, rgb_to_oklch};
use crate::ui::color::{relative_luminance, wcag_contrast};

const MAX_SAMPLES: f64 = 4096.0;
const KMEANS_MAX_CLUSTERS: usize = 16;
const KMEANS_MAX_ITERS: usize = 8;
const FALLBACK_HUE_DEG: f32 = 255.0;
const ERROR_HUE_DEG: f32 = 25.0;

/// Opaque Material 3 tonal palette roles for borderless, blur-free M3E surfaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct M3ePalette {
    // Surfaces (8 tonal elevation levels)
    pub surface_dim: Color32,
    pub surface: Color32,
    pub surface_container_lowest: Color32,
    pub surface_container_low: Color32,
    pub surface_container: Color32,
    pub surface_container_high: Color32,
    pub surface_container_highest: Color32,
    pub surface_bright: Color32,

    // Primary
    pub primary: Color32,
    pub on_primary: Color32,
    pub primary_container: Color32,
    pub on_primary_container: Color32,

    // Secondary
    pub secondary: Color32,
    pub on_secondary: Color32,
    pub secondary_container: Color32,
    pub on_secondary_container: Color32,

    // Tertiary
    pub tertiary: Color32,
    pub on_tertiary: Color32,
    pub tertiary_container: Color32,
    pub on_tertiary_container: Color32,

    // Error
    pub error: Color32,
    pub on_error: Color32,
    pub error_container: Color32,
    pub on_error_container: Color32,

    // Text, Outline & Inverse
    pub on_surface: Color32,
    pub on_surface_variant: Color32,
    pub outline: Color32,
    pub outline_variant: Color32,
    pub inverse_surface: Color32,
    pub inverse_on_surface: Color32,
    pub inverse_primary: Color32,
    pub scrim: Color32,

    // Static M3E Expressive Collage Backdrop tokens
    pub bg_base: Color32,
    pub bg_pastel: Color32,
    pub bg_lobe: Color32,
    pub bg_scallop: Color32,
    pub bg_dash: Color32,
    pub bg_doodle: Color32,
    pub bg_doodle_2: Color32,
}

/// Pure WCAG 2.1 contrast ratio (`1.0..=21.0`) between two opaque sRGB colors.
#[inline]
pub fn contrast_ratio(a: Color32, b: Color32) -> f32 {
    wcag_contrast(a, b)
}

/// Minimum WCAG contrast floor enforced for each M3E contrast level.
#[inline]
pub const fn contrast_floor(contrast: M3eContrast) -> f32 {
    match contrast {
        M3eContrast::Standard => 4.5,
        M3eContrast::Medium => 6.0,
        M3eContrast::High => 7.0,
    }
}

/// Material 3 Expressive 2025 color specification helpers.
pub struct ColorSpec2025;

/// Surface roles ordered in the M3E 2025 tonal elevation ladder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SurfaceRole2025 {
    BgBase,
    SurfaceDim,
    Surface,
    SurfaceContainerLowest,
    SurfaceContainerLow,
    SurfaceContainer,
    SurfaceContainerHigh,
    SurfaceContainerHighest,
    SurfaceBright,
}

/// Converts Material 3 HCT / CIE `L*` Tone (`0.0..=100.0`) to perceptual OKLCH `L` (`0.0..=1.0`).
#[inline]
pub fn tone_to_oklch_l(tone: f32) -> f32 {
    let t = tone.clamp(0.0, 100.0);
    let y = if t > 8.0 {
        ((t + 16.0) / 116.0).powi(3)
    } else {
        t / 903.3
    };
    y.cbrt()
}

impl ColorSpec2025 {
    /// Returns `(tone_0_to_100, chroma_multiplier)` for a surface role under `(is_dark, contrast)`.
    pub const fn surface_tone_and_chroma_mul(
        role: SurfaceRole2025,
        is_dark: bool,
        contrast: M3eContrast,
    ) -> (f32, f32) {
        if is_dark {
            let shift = match contrast {
                M3eContrast::Standard => 0.0_f32,
                M3eContrast::Medium => 1.0_f32,
                M3eContrast::High => 2.0_f32,
            };
            match role {
                SurfaceRole2025::SurfaceContainerLowest => (4.0 - shift * 0.5, 0.80),
                SurfaceRole2025::BgBase => (6.0 - shift * 0.5, 0.88),
                SurfaceRole2025::SurfaceDim => (8.0 - shift * 0.5, 0.92),
                SurfaceRole2025::Surface => (10.0 - shift * 0.5, 1.00),
                SurfaceRole2025::SurfaceContainerLow => (14.0 - shift * 0.75, 1.15),
                SurfaceRole2025::SurfaceContainer => (18.0 - shift * 1.0, 1.30),
                SurfaceRole2025::SurfaceContainerHigh => (23.0 - shift * 1.25, 1.48),
                SurfaceRole2025::SurfaceContainerHighest => (29.0 - shift * 1.5, 1.60),
                SurfaceRole2025::SurfaceBright => (34.0 - shift * 2.0, 1.65),
            }
        } else {
            let shift = match contrast {
                M3eContrast::Standard => 0.0_f32,
                M3eContrast::Medium => 0.8_f32,
                M3eContrast::High => 1.5_f32,
            };
            match role {
                SurfaceRole2025::SurfaceContainerLowest => (100.0, 0.0),
                SurfaceRole2025::SurfaceContainerLow => (97.0 + shift * 0.4, 0.55),
                SurfaceRole2025::Surface => (94.5 + shift * 0.4, 0.76),
                SurfaceRole2025::SurfaceContainer => (92.0 + shift * 0.4, 0.94),
                SurfaceRole2025::SurfaceContainerHigh => (90.0 + shift * 0.4, 1.10),
                SurfaceRole2025::SurfaceContainerHighest => (86.0 + shift * 0.4, 1.26),
                SurfaceRole2025::SurfaceDim => (83.0 + shift * 0.4, 1.32),
                SurfaceRole2025::BgBase => (93.0 + shift * 0.4, 1.10),
                SurfaceRole2025::SurfaceBright => (100.0, 0.0),
            }
        }
    }
}

/// Material 3 Color dislike correction in OKLCH: lifts dark muddy olive/yellow-green
/// (`h` in `85°..=118°`, `c >= 0.05`, `l <= 0.62`) to a pleasant lighter chartreuse/sage (`l = 0.68`).
#[inline]
pub fn fix_if_disliked_oklch(l: f32, c: f32, h: f32) -> (f32, f32, f32) {
    let h_norm = h.rem_euclid(360.0);
    if (85.0..=118.0).contains(&h_norm) && c >= 0.05 && l <= 0.62 {
        (0.68, c, h_norm)
    } else {
        (l, c, h_norm)
    }
}

/// Extracts a vivid, muddy-free dominant sRGB `[r, g, b]` seed from an RGBA8 pixel buffer
/// using `QuantizerCelebi`-style 5-5-5 RGB bucketing, deterministic weighted OKLab k-means
/// (`k <= 16`, up to 8 iterations over `<= 4096` stride samples), Material `Score`-style
/// hue-proportion + chroma ranking, and OKLCH dislike correction.
pub fn extract_dominant_seed(rgba: &[u8], width: u32, height: u32) -> [u8; 3] {
    if width == 0 || height == 0 {
        return DEFAULT_M3E_SEED;
    }
    let (w, h) = (width as usize, height as usize);
    let Some(expected_bytes) = w.checked_mul(h).and_then(|px| px.checked_mul(4)) else {
        return DEFAULT_M3E_SEED;
    };
    if rgba.len() < expected_bytes {
        return DEFAULT_M3E_SEED;
    }

    let total_pixels = (w * h) as f64;
    let (sx, sy) = if total_pixels <= MAX_SAMPLES {
        (w, h)
    } else {
        let scale = (total_pixels / MAX_SAMPLES).sqrt();
        let mut gx = (w as f64 / scale).floor().clamp(1.0, w as f64) as usize;
        let mut gy = (h as f64 / scale).floor().clamp(1.0, h as f64) as usize;
        if gx * gy > MAX_SAMPLES as usize {
            if gx >= gy {
                gx = (MAX_SAMPLES as usize / gy).max(1);
            } else {
                gy = (MAX_SAMPLES as usize / gx).max(1);
            }
        }
        (gx, gy)
    };

    // QuantizerCelebi phase 1: 5-5-5 RGB quantized OKLab buckets in deterministic key order.
    let mut buckets: BTreeMap<u16, (f32, f32, f32, f32)> = BTreeMap::new();
    for iy in 0..sy {
        let y = (iy * h) / sy;
        let row_offset = y * w;
        for ix in 0..sx {
            let x = (ix * w) / sx;
            let idx = (row_offset + x) * 4;
            if rgba[idx + 3] < 128 {
                continue;
            }
            let (r, g, b) = (rgba[idx], rgba[idx + 1], rgba[idx + 2]);
            let (l, c, hue) = rgb_to_oklch(r, g, b);
            if !l.is_finite() || !c.is_finite() || !hue.is_finite() {
                continue;
            }
            if !(0.12..=0.94).contains(&l) || c < 0.04 {
                continue;
            }
            let (sin_h, cos_h) = hue.to_radians().sin_cos();
            let key = (u16::from(r >> 3) << 10) | (u16::from(g >> 3) << 5) | u16::from(b >> 3);
            let entry = buckets.entry(key).or_insert((0.0, 0.0, 0.0, 0.0));
            entry.0 += 1.0;
            entry.1 += l;
            entry.2 += c * cos_h;
            entry.3 += c * sin_h;
        }
    }

    if buckets.is_empty() {
        return DEFAULT_M3E_SEED;
    }

    let pts: Vec<(f32, f32, f32, f32)> = buckets
        .into_values()
        .map(|(w_sum, sl, sa, sb)| (w_sum, sl / w_sum, sa / w_sum, sb / w_sum))
        .collect();

    // QuantizerCelebi phase 2: deterministic weighted OKLab k-means (k <= 16, up to 8 iters).
    let k = pts.len().min(KMEANS_MAX_CLUSTERS);
    let mut centroids: Vec<[f32; 3]> = Vec::with_capacity(k);
    if pts.len() <= KMEANS_MAX_CLUSTERS {
        for &(_, l, a, b) in &pts {
            centroids.push([l, a, b]);
        }
    } else {
        let first_idx = pts
            .iter()
            .enumerate()
            .max_by(|(ia, pa), (ib, pb)| pa.0.total_cmp(&pb.0).then_with(|| ib.cmp(ia)))
            .map(|(i, _)| i)
            .unwrap_or(0);
        centroids.push([pts[first_idx].1, pts[first_idx].2, pts[first_idx].3]);
        let mut chosen = vec![false; pts.len()];
        chosen[first_idx] = true;

        while centroids.len() < k {
            let mut best_i = None;
            let mut best_score = -1.0_f32;
            for (i, &(w_i, l, a, b)) in pts.iter().enumerate() {
                if chosen[i] {
                    continue;
                }
                let min_d2 = centroids
                    .iter()
                    .map(|c| (l - c[0]).powi(2) + (a - c[1]).powi(2) + (b - c[2]).powi(2))
                    .fold(f32::INFINITY, f32::min);
                let score = w_i * min_d2;
                if score > best_score {
                    best_score = score;
                    best_i = Some(i);
                }
            }
            let Some(next_idx) = best_i else {
                break;
            };
            chosen[next_idx] = true;
            centroids.push([pts[next_idx].1, pts[next_idx].2, pts[next_idx].3]);
        }
    }

    let mut cluster_weights = vec![0.0_f32; centroids.len()];
    for _ in 0..KMEANS_MAX_ITERS {
        let mut sums = vec![(0.0_f32, 0.0_f32, 0.0_f32, 0.0_f32); centroids.len()];
        for &(w_i, l, a, b) in &pts {
            let mut best_c = 0usize;
            let mut best_d2 = f32::INFINITY;
            for (ci, c) in centroids.iter().enumerate() {
                let d2 = (l - c[0]).powi(2) + (a - c[1]).powi(2) + (b - c[2]).powi(2);
                if d2 < best_d2 {
                    best_d2 = d2;
                    best_c = ci;
                }
            }
            sums[best_c].0 += w_i;
            sums[best_c].1 += w_i * l;
            sums[best_c].2 += w_i * a;
            sums[best_c].3 += w_i * b;
        }
        let mut max_shift_sq = 0.0_f32;
        for (ci, c) in centroids.iter_mut().enumerate() {
            let (sw, sl, sa, sb) = sums[ci];
            cluster_weights[ci] = sw;
            if sw > 1e-6 {
                let nl = sl / sw;
                let na = sa / sw;
                let nb = sb / sw;
                let shift_sq = (nl - c[0]).powi(2) + (na - c[1]).powi(2) + (nb - c[2]).powi(2);
                max_shift_sq = max_shift_sq.max(shift_sq);
                *c = [nl, na, nb];
            }
        }
        if max_shift_sq < 1e-6 {
            break;
        }
    }

    // Material Score-style hue-proportion + chroma ranking.
    let total_w: f32 = cluster_weights.iter().sum();
    if total_w <= 1e-6 || !total_w.is_finite() {
        return DEFAULT_M3E_SEED;
    }

    let mut hue_prop = [0.0_f32; 360];
    let mut candidates: Vec<(f32, f32, f32)> = Vec::with_capacity(centroids.len());
    for (ci, &[l, a, b]) in centroids.iter().enumerate() {
        let cw = cluster_weights[ci];
        if cw <= 1e-6 {
            continue;
        }
        let c = a.hypot(b);
        if c < 0.04 || !(0.12..=0.94).contains(&l) {
            continue;
        }
        let h = b.atan2(a).to_degrees().rem_euclid(360.0);
        let h_bin = (h.round() as usize) % 360;
        hue_prop[h_bin] += cw / total_w;
        candidates.push((l, c, h));
    }

    if candidates.is_empty() {
        return DEFAULT_M3E_SEED;
    }

    let mut best = None;
    let mut best_score = f32::NEG_INFINITY;
    for (l, c, h) in candidates {
        let center_bin = (h.round() as isize).rem_euclid(360);
        let mut excited = 0.0_f32;
        for d in -15..=15 {
            let idx = (center_bin + d).rem_euclid(360) as usize;
            excited += hue_prop[idx];
        }
        let mid_pref = (1.0 - (l - 0.58).abs() * 0.9).clamp(0.35, 1.0);
        let score = excited * 70.0 + (c - 0.04).max(0.0) * 180.0 * mid_pref;
        let wins = match best {
            None => true,
            Some((_, bc, _)) => score > best_score || ((score - best_score).abs() < 1e-6 && c > bc),
        };
        if wins {
            best_score = score;
            best = Some((l, c, h));
        }
    }

    let Some((best_l, best_c, best_h)) = best else {
        return DEFAULT_M3E_SEED;
    };
    let (fixed_l, fixed_c, fixed_h) = fix_if_disliked_oklch(
        best_l.clamp(0.22, 0.84),
        best_c.clamp(0.04, 0.30),
        best_h,
    );
    let out = oklch_to_color(fixed_l, fixed_c, fixed_h);
    [out.r(), out.g(), out.b()]
}

#[derive(Clone, Copy)]
struct SchemeSpec {
    primary_h: f32,
    primary_c: f32,
    secondary_h: f32,
    secondary_c: f32,
    tertiary_h: f32,
    tertiary_c: f32,
    neutral_h: f32,
    neutral_c: f32,
    neutral_var_c: f32,
    error_c: f32,
}

fn scheme_spec(seed: [u8; 3], scheme: M3eColorScheme) -> SchemeSpec {
    let (_seed_l, raw_c, raw_h) = rgb_to_oklch(seed[0], seed[1], seed[2]);
    let seed_c = if raw_c.is_finite() { raw_c } else { 0.0 };
    let seed_h = if raw_h.is_finite() && seed_c >= 0.02 {
        raw_h.rem_euclid(360.0)
    } else {
        FALLBACK_HUE_DEG
    };
    let rot = |deg: f32| (seed_h + deg).rem_euclid(360.0);

    match scheme {
        M3eColorScheme::Expressive => SchemeSpec {
            primary_h: rot(6.0),
            primary_c: 0.138,
            secondary_h: rot(24.0),
            secondary_c: 0.098,
            tertiary_h: rot(338.0),
            tertiary_c: 0.124,
            neutral_h: rot(4.0),
            neutral_c: 0.014,
            neutral_var_c: 0.022,
            error_c: 0.165,
        },
        M3eColorScheme::Vibrant => SchemeSpec {
            primary_h: seed_h,
            primary_c: 0.205,
            secondary_h: rot(32.0),
            secondary_c: 0.145,
            tertiary_h: rot(68.0),
            tertiary_c: 0.165,
            neutral_h: rot(8.0),
            neutral_c: 0.018,
            neutral_var_c: 0.030,
            error_c: 0.185,
        },
        M3eColorScheme::TonalSpot => SchemeSpec {
            primary_h: seed_h,
            primary_c: 0.115,
            secondary_h: seed_h,
            secondary_c: 0.048,
            tertiary_h: rot(60.0),
            tertiary_c: 0.072,
            neutral_h: seed_h,
            neutral_c: 0.010,
            neutral_var_c: 0.018,
            error_c: 0.165,
        },
        M3eColorScheme::Fidelity => SchemeSpec {
            primary_h: seed_h,
            primary_c: seed_c.clamp(0.040, 0.22),
            secondary_h: rot(10.0),
            secondary_c: (seed_c * 0.55).clamp(0.025, 0.12),
            tertiary_h: rot(180.0),
            tertiary_c: (seed_c * 0.85).clamp(0.040, 0.17),
            neutral_h: seed_h,
            neutral_c: (seed_c * 0.10).clamp(0.008, 0.018),
            neutral_var_c: (seed_c * 0.18).clamp(0.012, 0.030),
            error_c: 0.165,
        },
        M3eColorScheme::Content => SchemeSpec {
            primary_h: seed_h,
            primary_c: (seed_c * 1.05).clamp(0.040, 0.20),
            secondary_h: rot(325.0),
            secondary_c: (seed_c * 0.75).clamp(0.035, 0.14),
            tertiary_h: rot(35.0),
            tertiary_c: (seed_c * 0.85).clamp(0.040, 0.16),
            neutral_h: seed_h,
            neutral_c: (seed_c * 0.14).clamp(0.010, 0.022),
            neutral_var_c: (seed_c * 0.22).clamp(0.015, 0.032),
            error_c: 0.165,
        },
        M3eColorScheme::Rainbow => {
            // Rotate the Gundam triadic armor anchors around seed_h (Indigo/Blue -> Cobalt/Red/Amber).
            let chroma_shift = (seed_c - 0.14).clamp(-0.14, 0.14) * 0.16;
            SchemeSpec {
                primary_h: seed_h,
                primary_c: 0.180 + chroma_shift,
                secondary_h: rot(127.0),
                secondary_c: 0.175 + chroma_shift,
                tertiary_h: rot(187.0),
                tertiary_c: 0.145 + chroma_shift,
                neutral_h: seed_h,
                neutral_c: 0.040,
                neutral_var_c: 0.032,
                error_c: 0.165,
            }
        }
        M3eColorScheme::FruitSalad => SchemeSpec {
            primary_h: rot(310.0),
            primary_c: 0.170,
            secondary_h: rot(35.0),
            secondary_c: 0.130,
            tertiary_h: rot(130.0),
            tertiary_c: 0.150,
            neutral_h: rot(340.0),
            neutral_c: 0.015,
            neutral_var_c: 0.024,
            error_c: 0.175,
        },
        M3eColorScheme::Neutral => SchemeSpec {
            primary_h: seed_h,
            primary_c: 0.034,
            secondary_h: rot(20.0),
            secondary_c: 0.022,
            tertiary_h: rot(65.0),
            tertiary_c: 0.044,
            neutral_h: seed_h,
            neutral_c: 0.006,
            neutral_var_c: 0.010,
            error_c: 0.145,
        },
        M3eColorScheme::Monochrome => SchemeSpec {
            primary_h: 0.0,
            primary_c: 0.0,
            secondary_h: 0.0,
            secondary_c: 0.0,
            tertiary_h: 0.0,
            tertiary_c: 0.0,
            neutral_h: 0.0,
            neutral_c: 0.0,
            neutral_var_c: 0.0,
            error_c: 0.0,
        },
    }
}

/// Ensures a background role has enough luminance headroom against its intended pole
/// (`Color32::WHITE` when `fg_is_light`, `Color32::BLACK` otherwise) so foreground text
/// can always satisfy `min_ratio` without inverting polarity.
fn make_bg_with_headroom(
    base_l: f32,
    base_c: f32,
    h: f32,
    fg_is_light: bool,
    min_ratio: f32,
) -> Color32 {
    let pole = if fg_is_light { Color32::WHITE } else { Color32::BLACK };
    let target = min_ratio + 0.15;
    let mut l = base_l.clamp(0.0, 1.0);
    let mut c = base_c.max(0.0);
    let mut col = oklch_to_color(l, c, h);
    let step = if fg_is_light { -0.015 } else { 0.015 };

    for _ in 0..80 {
        if contrast_ratio(pole, col) >= target {
            return col;
        }
        l = (l + step).clamp(0.0, 1.0);
        // Taper chroma gently only when very close to black/white poles.
        let pole_dist = l.min(1.0 - l);
        if pole_dist < 0.12 {
            c *= 0.90;
        }
        col = oklch_to_color(l, c, h);
        if (fg_is_light && l <= 0.001) || (!fg_is_light && l >= 0.999) {
            break;
        }
    }
    col
}

/// Steps foreground OKLCH lightness deterministically until it reaches `min_ratio` against all `bgs`.
fn ensure_contrast_against(
    base_l: f32,
    base_c: f32,
    h: f32,
    bgs: &[Color32],
    min_ratio: f32,
    prefer_lighter: bool,
) -> Color32 {
    let passes = |fg: Color32| bgs.iter().all(|&bg| contrast_ratio(fg, bg) >= min_ratio);

    let mut l = base_l.clamp(0.0, 1.0);
    let mut c = base_c.max(0.0);
    let mut col = oklch_to_color(l, c, h);
    if passes(col) {
        return col;
    }

    let step = if prefer_lighter { 0.015 } else { -0.015 };
    for _ in 0..80 {
        l = (l + step).clamp(0.0, 1.0);
        let pole_dist = l.min(1.0 - l);
        if pole_dist < 0.14 {
            c *= 0.85;
        }
        col = oklch_to_color(l, c, h);
        if passes(col) {
            return col;
        }
        if (prefer_lighter && l >= 0.999) || (!prefer_lighter && l <= 0.001) {
            break;
        }
    }

    // Fallback to highest-contrast achromatic pole if preferred sweep hit the boundary.
    let white_min = bgs
        .iter()
        .map(|&bg| contrast_ratio(Color32::WHITE, bg))
        .fold(f32::INFINITY, f32::min);
    let black_min = bgs
        .iter()
        .map(|&bg| contrast_ratio(Color32::BLACK, bg))
        .fold(f32::INFINITY, f32::min);
    if white_min >= black_min {
        Color32::WHITE
    } else {
        Color32::BLACK
    }
}

/// Generates a full, WCAG-verified Material 3 Expressive tonal palette for any seed,
/// scheme, contrast level, and Dark/Light mode.
pub fn generate_palette(
    seed: [u8; 3],
    scheme: M3eColorScheme,
    contrast: M3eContrast,
    is_dark: bool,
) -> M3ePalette {
    let spec = scheme_spec(seed, scheme);
    let min_ratio = contrast_floor(contrast);
    let (surf_shift, accent_shift, container_shift) = match contrast {
        M3eContrast::Standard => (0.0_f32, 0.0_f32, 0.0_f32),
        M3eContrast::Medium => (0.015, 0.055, 0.055),
        M3eContrast::High => (0.030, 0.105, 0.105),
    };

    let (base_surf_c, surf_h) = match scheme {
        M3eColorScheme::Monochrome => (0.0_f32, 0.0_f32),
        M3eColorScheme::Rainbow if !is_dark => (0.042, 85.0),
        M3eColorScheme::Neutral => (
            if is_dark {
                spec.neutral_c.max(0.014)
            } else {
                spec.neutral_c.max(0.032)
            },
            spec.neutral_h,
        ),
        _ => {
            // Attenuate muddy yellow-olive hues in dark mode while keeping scheme-specific surface temperatures distinct.
            let is_olive = is_dark && (58.0..=118.0).contains(&spec.neutral_h);
            let h = if is_olive {
                (spec.neutral_h - 18.0).rem_euclid(360.0)
            } else {
                spec.neutral_h
            };
            let raw_c: f32 = match scheme {
                M3eColorScheme::Vibrant => {
                    if is_dark { 0.095 } else { 0.052 }
                }
                M3eColorScheme::Content => {
                    if is_dark { 0.082 } else { 0.044 }
                }
                M3eColorScheme::FruitSalad => {
                    if is_dark { 0.062 } else { 0.034 }
                }
                M3eColorScheme::Expressive => {
                    if is_dark { 0.058 } else { 0.045 }
                }
                M3eColorScheme::Fidelity => {
                    if is_dark { 0.048 } else { 0.040 }
                }
                M3eColorScheme::Rainbow => spec.neutral_c,
                M3eColorScheme::TonalSpot => {
                    if is_dark { 0.040 } else { 0.039 }
                }
                M3eColorScheme::Neutral | M3eColorScheme::Monochrome => 0.0,
            };
            let c = if is_olive {
                (raw_c * 0.78).max(0.036)
            } else {
                raw_c
            };
            (c, h)
        }
    };

    let tone_surf = |role: SurfaceRole2025| {
        let (tone, c_mul) = ColorSpec2025::surface_tone_and_chroma_mul(role, is_dark, contrast);
        oklch_to_color(tone_to_oklch_l(tone), (base_surf_c * c_mul).max(0.0), surf_h)
    };
    let dark_surf_headroom = |role: SurfaceRole2025| {
        let (tone, c_mul) = ColorSpec2025::surface_tone_and_chroma_mul(role, is_dark, contrast);
        make_bg_with_headroom(
            tone_to_oklch_l(tone),
            (base_surf_c * c_mul).max(0.0),
            surf_h,
            true,
            min_ratio,
        )
    };

    let (
        bg_base,
        surface_dim,
        surface,
        surface_container_lowest,
        surface_container_low,
        surface_container,
        surface_container_high,
        surface_container_highest,
        surface_bright,
    ) = if is_dark {
        (
            tone_surf(SurfaceRole2025::BgBase),
            tone_surf(SurfaceRole2025::SurfaceDim),
            tone_surf(SurfaceRole2025::Surface),
            tone_surf(SurfaceRole2025::SurfaceContainerLowest),
            tone_surf(SurfaceRole2025::SurfaceContainerLow),
            tone_surf(SurfaceRole2025::SurfaceContainer),
            dark_surf_headroom(SurfaceRole2025::SurfaceContainerHigh),
            dark_surf_headroom(SurfaceRole2025::SurfaceContainerHighest),
            dark_surf_headroom(SurfaceRole2025::SurfaceBright),
        )
    } else {
        (
            tone_surf(SurfaceRole2025::BgBase),
            tone_surf(SurfaceRole2025::SurfaceDim),
            tone_surf(SurfaceRole2025::Surface),
            tone_surf(SurfaceRole2025::SurfaceContainerLowest),
            tone_surf(SurfaceRole2025::SurfaceContainerLow),
            tone_surf(SurfaceRole2025::SurfaceContainer),
            tone_surf(SurfaceRole2025::SurfaceContainerHigh),
            tone_surf(SurfaceRole2025::SurfaceContainerHighest),
            tone_surf(SurfaceRole2025::SurfaceBright),
        )
    };

    let all_surfaces = [
        surface_dim,
        surface,
        surface_container_lowest,
        surface_container_low,
        surface_container,
        surface_container_high,
        surface_container_highest,
        surface_bright,
    ];

    let on_surface_base_l = if is_dark {
        0.96 + surf_shift * 0.8
    } else {
        0.19 - surf_shift * 2.5
    };
    let on_surface = ensure_contrast_against(
        on_surface_base_l,
        (base_surf_c * 0.35).min(0.03),
        surf_h,
        &all_surfaces,
        min_ratio,
        is_dark,
    );

    let on_surface_var_base_l = if is_dark {
        0.83 + surf_shift * 2.8
    } else {
        0.35 - surf_shift * 4.5
    };
    let on_surface_variant = ensure_contrast_against(
        on_surface_var_base_l,
        spec.neutral_var_c.max(base_surf_c * 0.55),
        surf_h,
        &all_surfaces,
        min_ratio,
        is_dark,
    );

    let build_accent_group =
        |h: f32, c: f32, dark_cont_tone: f32, dark_cont_c_mul: f32, armor: bool| -> (Color32, Color32, Color32, Color32) {
            let c = c.max(0.0);
            if is_dark {
                let role_l = (0.80 + accent_shift).min(0.93);
                let role = make_bg_with_headroom(role_l, c, h, false, min_ratio);
                let on_role = ensure_contrast_against(
                    (0.24 - accent_shift).max(0.06),
                    c * 0.55,
                    h,
                    &[role],
                    min_ratio,
                    false,
                );

                let cont_l = tone_to_oklch_l(dark_cont_tone);
                let container = make_bg_with_headroom(cont_l, c * dark_cont_c_mul, h, true, min_ratio);
                let on_container = ensure_contrast_against(
                    (0.92 + container_shift * 0.6).min(0.98),
                    c * 0.35,
                    h,
                    &[container],
                    min_ratio,
                    true,
                );
                (role, on_role, container, on_container)
            } else {
                let role_l = (0.48 - accent_shift).max(0.28);
                let role = make_bg_with_headroom(role_l, c, h, true, min_ratio);
                let on_role = ensure_contrast_against(
                    0.98,
                    c * 0.15,
                    h,
                    &[role],
                    min_ratio,
                    true,
                );

                let cont_l = if armor {
                    // Keep high-contrast tints far enough from white to retain their hue and chroma.
                    0.86 + container_shift * 0.32
                } else {
                    (0.89 + container_shift * 0.55).min(0.96)
                };
                let cont_c = c * if armor { 0.65 } else { 0.50 };
                let container = make_bg_with_headroom(cont_l, cont_c, h, false, min_ratio);
                let on_container = ensure_contrast_against(
                    (0.22 - container_shift).max(0.06),
                    c * 0.65,
                    h,
                    &[container],
                    min_ratio,
                    false,
                );
                (role, on_role, container, on_container)
            }
        };

    let cont_tone_shift = match contrast {
        M3eContrast::Standard => 0.0_f32,
        M3eContrast::Medium => 2.0_f32,
        M3eContrast::High => 4.0_f32,
    };
    let armor = scheme == M3eColorScheme::Rainbow;
    let armor_tone_lift = if armor { 6.0 } else { 0.0 };
    let (primary, on_primary, primary_container, on_primary_container) = build_accent_group(
        spec.primary_h,
        spec.primary_c,
        (32.0 - cont_tone_shift).max(28.0) + armor_tone_lift,
        0.92,
        armor,
    );
    let (secondary, on_secondary, secondary_container, on_secondary_container) = build_accent_group(
        spec.secondary_h,
        spec.secondary_c,
        (27.0 - cont_tone_shift * 0.75).max(24.0) + armor_tone_lift,
        0.88,
        armor,
    );
    let (tertiary, on_tertiary, tertiary_container, on_tertiary_container) = build_accent_group(
        spec.tertiary_h,
        spec.tertiary_c,
        (28.0 - cont_tone_shift).max(24.0) + armor_tone_lift,
        0.85,
        armor,
    );
    let (error, on_error, error_container, on_error_container) = build_accent_group(
        ERROR_HUE_DEG,
        spec.error_c,
        (28.0 - cont_tone_shift).max(24.0),
        0.85,
        false,
    );

    let outline = oklch_to_color(
        if is_dark {
            (0.64 + accent_shift * 1.4).min(0.86)
        } else {
            (0.50 - accent_shift * 1.6).max(0.24)
        },
        spec.neutral_var_c.max(base_surf_c * 0.5),
        surf_h,
    );
    let outline_variant = oklch_to_color(
        if is_dark {
            (0.38 + accent_shift * 1.2).min(0.60)
        } else {
            (0.78 - accent_shift * 1.8).max(0.48)
        },
        spec.neutral_var_c.max(base_surf_c * 0.5),
        surf_h,
    );

    let inverse_surface = if is_dark {
        oklch_to_color(0.92 + surf_shift, base_surf_c * 0.3, surf_h)
    } else {
        oklch_to_color(0.24 - surf_shift, base_surf_c * 0.5, surf_h)
    };
    let inverse_on_surface = ensure_contrast_against(
        if is_dark { 0.20 } else { 0.94 },
        base_surf_c * 0.25,
        surf_h,
        &[inverse_surface],
        min_ratio,
        !is_dark,
    );
    let inverse_primary = ensure_contrast_against(
        if is_dark { 0.48 } else { 0.80 },
        spec.primary_c.max(0.0),
        spec.primary_h,
        &[inverse_surface],
        min_ratio,
        !is_dark,
    );

    let (bg_pastel, bg_lobe, bg_scallop, bg_dash, bg_doodle, bg_doodle_2) =
        build_collage_tokens(&spec, surf_h, is_dark);

    let mut palette = M3ePalette {
        surface_dim,
        surface,
        surface_container_lowest,
        surface_container_low,
        surface_container,
        surface_container_high,
        surface_container_highest,
        surface_bright,
        primary,
        on_primary,
        primary_container,
        on_primary_container,
        secondary,
        on_secondary,
        secondary_container,
        on_secondary_container,
        tertiary,
        on_tertiary,
        tertiary_container,
        on_tertiary_container,
        error,
        on_error,
        error_container,
        on_error_container,
        on_surface,
        on_surface_variant,
        outline,
        outline_variant,
        inverse_surface,
        inverse_on_surface,
        inverse_primary,
        scrim: Color32::BLACK,
        bg_base,
        bg_pastel,
        bg_lobe,
        bg_scallop,
        bg_dash,
        bg_doodle,
        bg_doodle_2,
    };
    enforce_palette_contrast(is_dark, min_ratio, &mut palette);
    palette
}

fn build_collage_tokens(
    spec: &SchemeSpec,
    surf_h: f32,
    is_dark: bool,
) -> (Color32, Color32, Color32, Color32, Color32, Color32) {
    if spec.primary_c <= 0.001 {
        return if is_dark {
            (
                oklch_to_color(0.28, 0.0, 0.0),
                oklch_to_color(0.24, 0.0, 0.0),
                oklch_to_color(0.22, 0.0, 0.0),
                oklch_to_color(0.45, 0.0, 0.0),
                oklch_to_color(0.32, 0.0, 0.0),
                oklch_to_color(0.40, 0.0, 0.0),
            )
        } else {
            (
                oklch_to_color(0.86, 0.0, 0.0),
                oklch_to_color(0.82, 0.0, 0.0),
                oklch_to_color(0.88, 0.0, 0.0),
                oklch_to_color(0.66, 0.0, 0.0),
                oklch_to_color(0.84, 0.0, 0.0),
                oklch_to_color(0.76, 0.0, 0.0),
            )
        };
    }

    if is_dark {
        (
            oklch_to_color(0.30, 0.082, (spec.primary_h + 18.0).rem_euclid(360.0)),
            oklch_to_color(0.25, 0.105, spec.secondary_h),
            oklch_to_color(0.22, 0.088, surf_h),
            oklch_to_color(0.60, 0.115, spec.primary_h),
            oklch_to_color(0.34, 0.092, spec.tertiary_h),
            oklch_to_color(0.46, 0.108, spec.tertiary_h),
        )
    } else {
        (
            oklch_to_color(0.86, 0.068, (spec.primary_h + 14.0).rem_euclid(360.0)),
            oklch_to_color(0.82, 0.082, spec.secondary_h),
            oklch_to_color(0.88, 0.056, surf_h),
            oklch_to_color(0.58, 0.118, spec.primary_h),
            oklch_to_color(0.87, 0.082, spec.tertiary_h),
            oklch_to_color(0.80, 0.115, spec.tertiary_h),
        )
    }
}

/// Generates a tonal palette for a curated `M3eColorPreset` swatch.
/// `M3eColorPreset::Monochrome` maps to `M3eColorScheme::Monochrome` for a true zero-chroma neutral palette.
pub fn palette_for_preset(
    preset: M3eColorPreset,
    scheme: M3eColorScheme,
    contrast: M3eContrast,
    is_dark: bool,
) -> M3ePalette {
    let effective_scheme = match preset {
        M3eColorPreset::Monochrome => M3eColorScheme::Monochrome,
        _ => scheme,
    };
    let mut p = generate_palette(preset.seed_rgb(), effective_scheme, contrast, is_dark);

    if effective_scheme == M3eColorScheme::Expressive && contrast == M3eContrast::Standard {
        apply_curated_preset_anchors(preset, is_dark, &mut p);
    }
    enforce_palette_contrast(is_dark, contrast_floor(contrast), &mut p);
    p
}

fn apply_curated_preset_anchors(preset: M3eColorPreset, is_dark: bool, p: &mut M3ePalette) {
    match (preset, is_dark) {
        (M3eColorPreset::Indigo, true) => {
            p.bg_base = Color32::from_rgb(0x11, 0x0E, 0x24);
            p.surface_dim = Color32::from_rgb(0x0E, 0x0B, 0x1E);
            p.surface_container_lowest = Color32::from_rgb(0x0D, 0x0A, 0x1C);
            p.surface_container_low = Color32::from_rgb(0x18, 0x13, 0x36);
            p.surface = Color32::from_rgb(0x26, 0x1E, 0x54);
            p.surface_container = Color32::from_rgb(0x26, 0x1E, 0x54);
            p.surface_container_high = Color32::from_rgb(0x42, 0x36, 0x8E);
            p.surface_container_highest = Color32::from_rgb(0x56, 0x47, 0xB0);
            p.surface_bright = Color32::from_rgb(0x5E, 0x4E, 0xBC);
            p.primary = Color32::from_rgb(0xC8, 0xB8, 0xFF);
            p.on_primary = Color32::from_rgb(0x1E, 0x10, 0x4D);
            p.primary_container = Color32::from_rgb(0x58, 0x43, 0xBE);
            p.on_primary_container = Color32::from_rgb(0xF4, 0xF0, 0xFF);
            p.secondary_container = Color32::from_rgb(0x3D, 0x33, 0x7A);
            p.on_secondary_container = Color32::from_rgb(0xE6, 0xDF, 0xFF);
            p.tertiary = Color32::from_rgb(0xFF, 0xD8, 0x59);
            p.on_tertiary = Color32::from_rgb(0x2C, 0x20, 0x00);
            p.on_surface = Color32::from_rgb(0xF8, 0xF5, 0xFF);
            p.on_surface_variant = Color32::from_rgb(0xC5, 0xBB, 0xE8);
            p.bg_pastel = Color32::from_rgb(0x36, 0x29, 0x74);
            p.bg_lobe = Color32::from_rgb(0x2B, 0x20, 0x62);
            p.bg_scallop = Color32::from_rgb(0x20, 0x18, 0x4A);
            p.bg_dash = Color32::from_rgb(0x7B, 0x67, 0xE8);
            p.bg_doodle = Color32::from_rgb(0x4E, 0x3E, 0x9C);
            p.bg_doodle_2 = Color32::from_rgb(0x88, 0x74, 0x32);
        }
        (M3eColorPreset::Indigo, false) => {
            p.bg_base = Color32::from_rgb(0xEC, 0xE6, 0xFF);
            p.surface_dim = Color32::from_rgb(0xDF, 0xD5, 0xFF);
            p.surface_container_lowest = Color32::WHITE;
            p.surface_container_low = Color32::from_rgb(0xFC, 0xFA, 0xFF);
            p.surface = Color32::from_rgb(0xF9, 0xF7, 0xFF);
            p.surface_container = Color32::from_rgb(0xF6, 0xF3, 0xFF);
            p.surface_container_high = Color32::from_rgb(0xF4, 0xF0, 0xFF);
            p.surface_container_highest = Color32::from_rgb(0xE3, 0xD9, 0xFF);
            p.surface_bright = Color32::WHITE;
            p.primary = Color32::from_rgb(0x57, 0x3C, 0xC4);
            p.on_primary = Color32::WHITE;
            p.primary_container = Color32::from_rgb(0xDF, 0xD5, 0xFF);
            p.on_primary_container = Color32::from_rgb(0x1A, 0x14, 0x33);
            p.secondary_container = Color32::from_rgb(0xEB, 0xE4, 0xFF);
            p.on_secondary_container = Color32::from_rgb(0x24, 0x19, 0x4D);
            p.tertiary = Color32::from_rgb(0xFF, 0xB7, 0x03);
            p.on_tertiary = Color32::from_rgb(0x2C, 0x1D, 0x00);
            p.on_surface = Color32::from_rgb(0x1A, 0x14, 0x33);
            p.on_surface_variant = Color32::from_rgb(0x4E, 0x43, 0x7A);
            p.bg_pastel = Color32::from_rgb(0xDF, 0xD4, 0xFF);
            p.bg_lobe = Color32::from_rgb(0xCF, 0xBF, 0xFF);
            p.bg_scallop = Color32::from_rgb(0xE4, 0xDB, 0xFF);
            p.bg_dash = Color32::from_rgb(0x7B, 0x61, 0xE8);
            p.bg_doodle = Color32::from_rgb(0xFF, 0xE2, 0x99);
            p.bg_doodle_2 = Color32::from_rgb(0xFF, 0xC9, 0x4D);
        }
        (M3eColorPreset::OceanBlue, false) => {
            p.bg_base = Color32::from_rgb(0xDC, 0xEE, 0xFF);
            p.surface_dim = Color32::from_rgb(0xC2, 0xDC, 0xFB);
            p.surface_container_low = Color32::from_rgb(0xF3, 0xF9, 0xFF);
            p.surface = Color32::from_rgb(0xEC, 0xF6, 0xFF);
            p.surface_container = Color32::from_rgb(0xE4, 0xF2, 0xFF);
            p.surface_container_high = Color32::from_rgb(0xD3, 0xE9, 0xFF);
            p.surface_container_highest = Color32::from_rgb(0xC7, 0xE1, 0xFC);
            p.primary_container = Color32::from_rgb(0xBD, 0xDD, 0xFF);
            p.secondary_container = Color32::from_rgb(0xD5, 0xE8, 0xFF);
        }
        (M3eColorPreset::Emerald, false) => {
            p.bg_base = Color32::from_rgb(0xDA, 0xF3, 0xE8);
            p.surface_dim = Color32::from_rgb(0xB8, 0xE4, 0xD2);
            p.surface_container_low = Color32::from_rgb(0xF0, 0xFB, 0xF6);
            p.surface = Color32::from_rgb(0xEB, 0xF8, 0xF1);
            p.surface_container = Color32::from_rgb(0xE2, 0xF6, 0xEC);
            p.surface_container_high = Color32::from_rgb(0xCE, 0xEF, 0xDF);
            p.surface_container_highest = Color32::from_rgb(0xBF, 0xE8, 0xD7);
            p.primary_container = Color32::from_rgb(0xB8, 0xEC, 0xD6);
            p.secondary_container = Color32::from_rgb(0xD0, 0xF0, 0xE9);
        }
        (M3eColorPreset::Coral, false) => {
            p.bg_base = Color32::from_rgb(0xFF, 0xE6, 0xE1);
            p.surface_dim = Color32::from_rgb(0xF8, 0xCB, 0xC1);
            p.surface_container_low = Color32::from_rgb(0xFF, 0xF6, 0xF3);
            p.surface = Color32::from_rgb(0xFF, 0xF1, 0xED);
            p.surface_container = Color32::from_rgb(0xFF, 0xEB, 0xE6);
            p.surface_container_high = Color32::from_rgb(0xFF, 0xDE, 0xD6);
            p.surface_container_highest = Color32::from_rgb(0xFF, 0xD2, 0xC7);
            p.primary_container = Color32::from_rgb(0xFF, 0xC9, 0xBD);
            p.secondary_container = Color32::from_rgb(0xFF, 0xDF, 0xDB);
        }
        (M3eColorPreset::OceanBlue, true) => {
            p.bg_base = Color32::from_rgb(0x08, 0x13, 0x26);
            p.surface_dim = Color32::from_rgb(0x06, 0x0F, 0x1F);
            p.surface_container_lowest = Color32::from_rgb(0x06, 0x0E, 0x1C);
            p.surface_container_low = Color32::from_rgb(0x0F, 0x20, 0x3B);
            p.surface = Color32::from_rgb(0x16, 0x2D, 0x4F);
            p.surface_container = Color32::from_rgb(0x16, 0x2D, 0x4F);
            p.surface_container_high = Color32::from_rgb(0x20, 0x41, 0x6F);
            p.surface_container_highest = Color32::from_rgb(0x2B, 0x52, 0x8A);
            p.surface_bright = Color32::from_rgb(0x32, 0x5C, 0x99);
            p.primary = Color32::from_rgb(0x99, 0xD0, 0xFF);
            p.on_primary = Color32::from_rgb(0x06, 0x21, 0x3D);
            p.primary_container = Color32::from_rgb(0x1F, 0x5E, 0xB0);
            p.on_primary_container = Color32::from_rgb(0xEC, 0xF5, 0xFF);
            p.tertiary = Color32::from_rgb(0x7A, 0xF2, 0xC8);
            p.on_tertiary = Color32::from_rgb(0x03, 0x2B, 0x1E);
            p.bg_pastel = Color32::from_rgb(0x17, 0x34, 0x5C);
            p.bg_lobe = Color32::from_rgb(0x13, 0x2B, 0x4D);
            p.bg_scallop = Color32::from_rgb(0x0E, 0x20, 0x3B);
            p.bg_dash = Color32::from_rgb(0x46, 0x92, 0xEC);
            p.bg_doodle = Color32::from_rgb(0x1D, 0x49, 0x61);
            p.bg_doodle_2 = Color32::from_rgb(0x36, 0x7A, 0x6A);
        }
        (M3eColorPreset::Emerald, true) => {
            p.bg_base = Color32::from_rgb(0x07, 0x19, 0x14);
            p.surface_dim = Color32::from_rgb(0x05, 0x14, 0x10);
            p.surface_container_lowest = Color32::from_rgb(0x05, 0x12, 0x0E);
            p.surface_container_low = Color32::from_rgb(0x0C, 0x26, 0x1F);
            p.surface = Color32::from_rgb(0x12, 0x33, 0x2A);
            p.surface_container = Color32::from_rgb(0x12, 0x33, 0x2A);
            p.surface_container_high = Color32::from_rgb(0x1A, 0x47, 0x3B);
            p.surface_container_highest = Color32::from_rgb(0x23, 0x5C, 0x4D);
            p.surface_bright = Color32::from_rgb(0x2A, 0x68, 0x57);
            p.primary = Color32::from_rgb(0x86, 0xF0, 0xC5);
            p.on_primary = Color32::from_rgb(0x03, 0x2B, 0x1C);
            p.primary_container = Color32::from_rgb(0x1C, 0x6E, 0x54);
            p.on_primary_container = Color32::from_rgb(0xEA, 0xFF, 0xF5);
            p.tertiary = Color32::from_rgb(0xFF, 0xD8, 0x70);
            p.on_tertiary = Color32::from_rgb(0x2C, 0x20, 0x00);
            p.bg_pastel = Color32::from_rgb(0x14, 0x3D, 0x31);
            p.bg_lobe = Color32::from_rgb(0x0F, 0x31, 0x27);
            p.bg_scallop = Color32::from_rgb(0x0B, 0x24, 0x1D);
            p.bg_dash = Color32::from_rgb(0x3B, 0xB8, 0x8A);
            p.bg_doodle = Color32::from_rgb(0x2D, 0x4B, 0x30);
            p.bg_doodle_2 = Color32::from_rgb(0x78, 0x6A, 0x2E);
        }
        (M3eColorPreset::Coral, true) => {
            p.bg_base = Color32::from_rgb(0x19, 0x09, 0x10);
            p.surface_dim = Color32::from_rgb(0x14, 0x07, 0x0D);
            p.surface_container_lowest = Color32::from_rgb(0x12, 0x06, 0x0B);
            p.surface_container_low = Color32::from_rgb(0x29, 0x10, 0x1B);
            p.surface = Color32::from_rgb(0x3B, 0x17, 0x27);
            p.surface_container = Color32::from_rgb(0x3B, 0x17, 0x27);
            p.surface_container_high = Color32::from_rgb(0x52, 0x21, 0x36);
            p.surface_container_highest = Color32::from_rgb(0x69, 0x2B, 0x46);
            p.surface_bright = Color32::from_rgb(0x75, 0x32, 0x4F);
            p.primary = Color32::from_rgb(0xFF, 0xAB, 0xC0);
            p.on_primary = Color32::from_rgb(0x3D, 0x08, 0x1B);
            p.primary_container = Color32::from_rgb(0x94, 0x2F, 0x52);
            p.on_primary_container = Color32::from_rgb(0xFF, 0xF0, 0xF4);
            p.tertiary = Color32::from_rgb(0xFF, 0xCE, 0x78);
            p.on_tertiary = Color32::from_rgb(0x2C, 0x1D, 0x00);
            p.bg_pastel = Color32::from_rgb(0x4D, 0x1E, 0x32);
            p.bg_lobe = Color32::from_rgb(0x3F, 0x17, 0x28);
            p.bg_scallop = Color32::from_rgb(0x2B, 0x10, 0x1C);
            p.bg_dash = Color32::from_rgb(0xD8, 0x58, 0x82);
            p.bg_doodle = Color32::from_rgb(0x57, 0x31, 0x26);
            p.bg_doodle_2 = Color32::from_rgb(0x88, 0x6B, 0x34);
        }
        _ => {}
    }
}

fn enforce_palette_contrast(is_dark: bool, min_ratio: f32, p: &mut M3ePalette) {
    let all_surfaces = [
        p.surface_dim,
        p.surface,
        p.surface_container_lowest,
        p.surface_container_low,
        p.surface_container,
        p.surface_container_high,
        p.surface_container_highest,
        p.surface_bright,
    ];
    let ensure_pair = |fg: &mut Color32, bgs: &[Color32], prefer_lighter: bool, force_dark_ink: bool| {
        let contrast_ok = bgs.iter().all(|&bg| contrast_ratio(*fg, bg) >= min_ratio);
        let polarity_ok = !force_dark_ink
            || bgs
                .iter()
                .all(|&bg| relative_luminance(*fg) < relative_luminance(bg));
        if contrast_ok && polarity_ok {
            return;
        }
        let (l, c, h) = rgb_to_oklch(fg.r(), fg.g(), fg.b());
        *fg = ensure_contrast_against(l, c, h, bgs, min_ratio, prefer_lighter);
    };
    ensure_pair(&mut p.on_surface, &all_surfaces, is_dark, false);
    ensure_pair(&mut p.on_surface_variant, &all_surfaces, is_dark, false);
    ensure_pair(&mut p.on_primary, &[p.primary], !is_dark, is_dark);
    ensure_pair(&mut p.on_primary_container, &[p.primary_container], is_dark, false);
    ensure_pair(&mut p.on_secondary, &[p.secondary], !is_dark, is_dark);
    ensure_pair(&mut p.on_secondary_container, &[p.secondary_container], is_dark, false);
    ensure_pair(&mut p.on_tertiary, &[p.tertiary], !is_dark, is_dark);
    ensure_pair(&mut p.on_tertiary_container, &[p.tertiary_container], is_dark, false);
    ensure_pair(&mut p.on_error, &[p.error], !is_dark, is_dark);
    ensure_pair(&mut p.on_error_container, &[p.error_container], is_dark, false);
    ensure_pair(&mut p.inverse_on_surface, &[p.inverse_surface], !is_dark, false);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn make_solid_rgba(w: u32, h: u32, px: [u8; 4]) -> Vec<u8> {
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for _ in 0..(w * h) {
            out.extend_from_slice(&px);
        }
        out
    }

    #[test]
    fn extract_dominant_seed_prefers_vivid_accent_over_large_gray_background() {
        let (w, h) = (100u32, 100u32);
        let mut rgba = make_solid_rgba(w, h, [120, 122, 124, 255]);
        // Paint a 16x100 vivid emerald-teal band (16% of pixels) over 84% neutral gray.
        for y in 0..h {
            for x in 0..16 {
                let idx = ((y * w + x) * 4) as usize;
                rgba[idx] = 20;
                rgba[idx + 1] = 205;
                rgba[idx + 2] = 135;
                rgba[idx + 3] = 255;
            }
        }
        let seed = extract_dominant_seed(&rgba, w, h);
        let (_l, c, hue) = rgb_to_oklch(seed[0], seed[1], seed[2]);
        let (_tl, _tc, target_hue) = rgb_to_oklch(20, 205, 135);
        let hue_diff = ((hue - target_hue + 540.0) % 360.0 - 180.0).abs();
        assert!(c >= 0.10, "expected vivid extracted seed, got C={c:.3} ({seed:?})");
        assert!(
            hue_diff < 15.0,
            "expected hue near {target_hue:.1}, got {hue:.1} (diff {hue_diff:.1})"
        );
    }

    #[test]
    fn extract_dominant_seed_skips_extreme_muddy_and_handles_empty_or_grayscale() {
        assert_eq!(extract_dominant_seed(&[], 0, 0), DEFAULT_M3E_SEED);
        assert_eq!(extract_dominant_seed(&[0; 12], 10, 10), DEFAULT_M3E_SEED);

        // Pure grayscale / near-black / near-white / transparent must cleanly return fallback.
        let gray = make_solid_rgba(64, 64, [130, 130, 130, 255]);
        assert_eq!(extract_dominant_seed(&gray, 64, 64), DEFAULT_M3E_SEED);

        let dark = make_solid_rgba(32, 32, [6, 4, 8, 255]);
        assert_eq!(extract_dominant_seed(&dark, 32, 32), DEFAULT_M3E_SEED);

        let white = make_solid_rgba(32, 32, [252, 251, 250, 255]);
        assert_eq!(extract_dominant_seed(&white, 32, 32), DEFAULT_M3E_SEED);

        let transparent = make_solid_rgba(32, 32, [255, 0, 128, 64]);
        assert_eq!(extract_dominant_seed(&transparent, 32, 32), DEFAULT_M3E_SEED);

        // Large image (1024x1024) must stride-sample deterministically and fast.
        let mut large = make_solid_rgba(1024, 1024, [15, 15, 15, 255]);
        for y in 256..768 {
            for x in 256..768 {
                let idx = ((y * 1024 + x) * 4) as usize;
                large[idx] = 235;
                large[idx + 1] = 80;
                large[idx + 2] = 45;
                large[idx + 3] = 255;
            }
        }
        let seed_a = extract_dominant_seed(&large, 1024, 1024);
        let seed_b = extract_dominant_seed(&large, 1024, 1024);
        assert_eq!(seed_a, seed_b);
        assert!(seed_a[0] > 170 && seed_a[0] > seed_a[2] + 80);

        // Extreme aspect-ratio image (10000x1) must still stay bounded and extract accurately.
        let skinny = make_solid_rgba(10_000, 1, [40, 140, 235, 255]);
        let skinny_seed = extract_dominant_seed(&skinny, 10_000, 1);
        assert!(skinny_seed[2] > skinny_seed[0] + 100);
    }

    #[test]
    fn generate_palette_passes_wcag_contrast_across_all_54_combinations() {
        let seeds = [
            DEFAULT_M3E_SEED,
            [0xE5, 0x39, 0x35], // red
            [0xFB, 0xC0, 0x2D], // yellow
            [0x1E, 0x88, 0xE5], // blue
            [0x8E, 0x24, 0xAA], // purple
            [0x80, 0x80, 0x80], // achromatic gray
        ];

        for seed in seeds {
            for scheme in M3eColorScheme::ALL {
                for contrast in M3eContrast::ALL {
                    let floor = contrast_floor(contrast);
                    for is_dark in [true, false] {
                        let p = generate_palette(seed, scheme, contrast, is_dark);

                        // All surface tokens must remain fully opaque.
                        let surfaces = [
                            p.surface_dim,
                            p.surface,
                            p.surface_container_lowest,
                            p.surface_container_low,
                            p.surface_container,
                            p.surface_container_high,
                            p.surface_container_highest,
                            p.surface_bright,
                        ];
                        for s in surfaces {
                            assert_eq!(s.a(), 255, "surface must be opaque");
                        }

                        // Primary text on every surface / container level must pass WCAG floor.
                        for s in &surfaces {
                            let r_main = contrast_ratio(p.on_surface, *s);
                            assert!(
                                r_main >= floor,
                                "on_surface contrast {r_main:.2} < {floor} for seed={seed:?} scheme={scheme:?} contrast={contrast:?} dark={is_dark}"
                            );
                            let r_var = contrast_ratio(p.on_surface_variant, *s);
                            assert!(
                                r_var >= floor,
                                "on_surface_variant contrast {r_var:.2} < {floor} for seed={seed:?} scheme={scheme:?} contrast={contrast:?} dark={is_dark}"
                            );
                        }

                        // All accent/container/error/inverse foreground pairs must pass WCAG floor.
                        let pairs = [
                            ("on_primary/primary", p.on_primary, p.primary),
                            (
                                "on_primary_container/primary_container",
                                p.on_primary_container,
                                p.primary_container,
                            ),
                            ("on_secondary/secondary", p.on_secondary, p.secondary),
                            (
                                "on_secondary_container/secondary_container",
                                p.on_secondary_container,
                                p.secondary_container,
                            ),
                            ("on_tertiary/tertiary", p.on_tertiary, p.tertiary),
                            (
                                "on_tertiary_container/tertiary_container",
                                p.on_tertiary_container,
                                p.tertiary_container,
                            ),
                            ("on_error/error", p.on_error, p.error),
                            (
                                "on_error_container/error_container",
                                p.on_error_container,
                                p.error_container,
                            ),
                            (
                                "inverse_on_surface/inverse_surface",
                                p.inverse_on_surface,
                                p.inverse_surface,
                            ),
                        ];
                        for (name, fg, bg) in pairs {
                            let ratio = contrast_ratio(fg, bg);
                            assert!(
                                ratio >= floor,
                                "{name} contrast {ratio:.2} < {floor} for seed={seed:?} scheme={scheme:?} contrast={contrast:?} dark={is_dark}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn monochrome_is_near_zero_chroma_and_all_9_schemes_are_distinct() {
        let seed = [0x38, 0x98, 0xEC];
        for is_dark in [true, false] {
            let mono = generate_palette(seed, M3eColorScheme::Monochrome, M3eContrast::Standard, is_dark);
            for col in [
                mono.surface,
                mono.surface_container,
                mono.surface_container_high,
                mono.primary,
                mono.primary_container,
                mono.secondary,
                mono.tertiary,
                mono.error,
                mono.on_surface,
            ] {
                let (_l, c, _h) = rgb_to_oklch(col.r(), col.g(), col.b());
                assert!(
                    c < 0.01,
                    "Monochrome role {col:?} should have near-zero chroma, got C={c:.4}"
                );
            }

            // All 9 schemes must produce 9 distinct palette signatures.
            let mut signatures = HashSet::new();
            for scheme in M3eColorScheme::ALL {
                let p = generate_palette(seed, scheme, M3eContrast::Standard, is_dark);
                let sig = (
                    p.surface_container.to_array(),
                    p.primary.to_array(),
                    p.secondary.to_array(),
                    p.tertiary.to_array(),
                );
                assert!(
                    signatures.insert(sig),
                    "scheme {scheme:?} (dark={is_dark}) collided with another scheme"
                );
            }
            assert_eq!(signatures.len(), 9);
        }
    }

    #[test]
    fn presets_produce_11_distinct_palettes_with_chromatic_surfaces_and_collage_tokens() {
        for scheme in M3eColorScheme::ALL {
            if scheme == M3eColorScheme::Monochrome {
                continue;
            }
            for contrast in M3eContrast::ALL {
                let floor = contrast_floor(contrast);
                for is_dark in [true, false] {
                    let mut signatures = HashSet::new();
                    for preset in M3eColorPreset::ALL {
                        let p = palette_for_preset(preset, scheme, contrast, is_dark);
                        let surfaces = [
                            p.surface_dim,
                            p.surface,
                            p.surface_container_lowest,
                            p.surface_container_low,
                            p.surface_container,
                            p.surface_container_high,
                            p.surface_container_highest,
                            p.surface_bright,
                        ];
                        for s in surfaces {
                            assert_eq!(s.a(), 255);
                            assert!(contrast_ratio(p.on_surface, s) >= floor);
                            assert!(contrast_ratio(p.on_surface_variant, s) >= floor);
                        }
                        for c in [
                            p.bg_base,
                            p.bg_pastel,
                            p.bg_lobe,
                            p.bg_scallop,
                            p.bg_dash,
                            p.bg_doodle,
                            p.bg_doodle_2,
                        ] {
                            assert_eq!(c.a(), 255, "collage token must be opaque");
                        }
                        let (_l, sc, _h) = rgb_to_oklch(p.surface.r(), p.surface.g(), p.surface.b());
                        if preset == M3eColorPreset::Monochrome {
                            let (_l, pc, _h) = rgb_to_oklch(p.primary.r(), p.primary.g(), p.primary.b());
                            assert!(pc < 0.01, "Monochrome preset primary should be zero chroma, got {pc:.4}");
                            assert!(sc < 0.01, "Monochrome preset surface should be zero chroma, got {sc:.4}");
                        } else if scheme == M3eColorScheme::Rainbow {
                            assert!(
                                sc > 0.015,
                                "Rainbow preset surface must retain genuine hue tint (> 0.015), got {sc:.4} for preset={preset:?} dark={is_dark}"
                            );
                        } else if is_dark && scheme != M3eColorScheme::Neutral {
                            assert!(
                                sc >= 0.030,
                                "dark chromatic surface chroma {sc:.4} < 0.030 for preset={preset:?} scheme={scheme:?} contrast={contrast:?}"
                            );
                        }
                        let sig = (
                            p.primary.to_array(),
                            p.secondary.to_array(),
                            p.tertiary.to_array(),
                        );
                        assert!(
                            signatures.insert(sig),
                            "preset {preset:?} collided under scheme={scheme:?} contrast={contrast:?} dark={is_dark}"
                        );
                    }
                    assert_eq!(signatures.len(), M3eColorPreset::ALL.len());
                }
            }
        }
    }

    #[test]
    fn curated_expressive_presets_match_rich_dark_and_light_collage_anchors() {
        let indigo_dark = palette_for_preset(
            M3eColorPreset::Indigo,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        assert_eq!(indigo_dark.bg_base, Color32::from_rgb(0x11, 0x0E, 0x24));
        assert_eq!(indigo_dark.surface, Color32::from_rgb(0x26, 0x1E, 0x54));
        assert_eq!(indigo_dark.primary, Color32::from_rgb(0xC8, 0xB8, 0xFF));
        assert_eq!(indigo_dark.tertiary, Color32::from_rgb(0xFF, 0xD8, 0x59));

        let indigo_light = palette_for_preset(
            M3eColorPreset::Indigo,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            false,
        );
        assert_eq!(indigo_light.bg_base, Color32::from_rgb(0xEC, 0xE6, 0xFF));
        assert_eq!(indigo_light.surface, Color32::from_rgb(0xF9, 0xF7, 0xFF));
        assert_eq!(indigo_light.primary, Color32::from_rgb(0x57, 0x3C, 0xC4));

        // Verify distinct monotonic tonal surface steps for Light Indigo (R7.4).
        let tiers = [
            indigo_light.surface_container_lowest,
            indigo_light.surface_container_low,
            indigo_light.surface,
            indigo_light.surface_container,
            indigo_light.surface_container_high,
            indigo_light.surface_container_highest,
        ];
        for pair in tiers.windows(2) {
            assert_ne!(
                pair[0], pair[1],
                "Light Indigo surface tiers must be distinct: {tiers:?}"
            );
            assert!(
                relative_luminance(pair[0]) > relative_luminance(pair[1]),
                "Light Indigo surface tiers must decrease monotonically in luminance: {tiers:?}"
            );
        }

        for (preset, expected_bg, expected_surface) in [
            (
                M3eColorPreset::OceanBlue,
                Color32::from_rgb(0x08, 0x13, 0x26),
                Color32::from_rgb(0x16, 0x2D, 0x4F),
            ),
            (
                M3eColorPreset::Emerald,
                Color32::from_rgb(0x07, 0x19, 0x14),
                Color32::from_rgb(0x12, 0x33, 0x2A),
            ),
            (
                M3eColorPreset::Coral,
                Color32::from_rgb(0x19, 0x09, 0x10),
                Color32::from_rgb(0x3B, 0x17, 0x27),
            ),
        ] {
            let pal = palette_for_preset(
                preset,
                M3eColorScheme::Expressive,
                M3eContrast::Standard,
                true,
            );
            assert_eq!(pal.bg_base, expected_bg);
            assert_eq!(pal.surface, expected_surface);
        }
    }

    #[test]
    fn expressive_keeps_primary_within_30_deg_of_seed_hue() {
        let seeds = [
            [0x4A, 0x8C, 0xFF],
            [0x6F, 0xA3, 0x6B],
            [0xE0, 0x6C, 0x88],
            [0xDF, 0xA6, 0x3B],
            [0x9E, 0x82, 0xE8],
        ];
        for seed in seeds {
            let (_sl, _sc, seed_h) = rgb_to_oklch(seed[0], seed[1], seed[2]);
            for is_dark in [true, false] {
                let p = generate_palette(seed, M3eColorScheme::Expressive, M3eContrast::Standard, is_dark);
                let (_pl, pc, ph) = rgb_to_oklch(p.primary.r(), p.primary.g(), p.primary.b());
                let hue_diff = ((ph - seed_h + 540.0) % 360.0 - 180.0).abs();
                assert!(
                    hue_diff <= 30.0,
                    "Expressive primary hue drifted {hue_diff:.1} deg (>30) for seed={seed:?} dark={is_dark} (seed_h={seed_h:.1}, primary_h={ph:.1})"
                );
                let cap = if is_dark { 0.145 } else { 0.165 };
                assert!(
                    pc <= cap,
                    "Expressive primary chroma {pc:.4} exceeded {cap} for seed={seed:?} dark={is_dark}"
                );

                // Analogous tonal harmony: secondary & tertiary stay close to seed hue (zero triadic clash).
                let (_sl2, _sc2, sh) = rgb_to_oklch(p.secondary.r(), p.secondary.g(), p.secondary.b());
                let (_tl, _tc, th) = rgb_to_oklch(p.tertiary.r(), p.tertiary.g(), p.tertiary.b());
                let sec_signed = (sh - seed_h + 540.0).rem_euclid(360.0) - 180.0;
                let tert_signed = (th - seed_h + 540.0).rem_euclid(360.0) - 180.0;
                assert!(
                    (12.0..=38.0).contains(&sec_signed),
                    "Expressive secondary hue offset {sec_signed:.1} deg out of analogous band for seed={seed:?} dark={is_dark}"
                );
                assert!(
                    (-34.0..=-10.0).contains(&tert_signed),
                    "Expressive tertiary hue offset {tert_signed:.1} deg out of analogous band for seed={seed:?} dark={is_dark}"
                );
            }
        }
    }

    #[test]
    fn all_presets_produce_distinct_backdrop_tokens_from_bg_base() {
        for preset in M3eColorPreset::ALL {
            for is_dark in [true, false] {
                let p = palette_for_preset(
                    preset,
                    M3eColorScheme::Expressive,
                    M3eContrast::Standard,
                    is_dark,
                );
                for tok in [
                    p.bg_pastel,
                    p.bg_lobe,
                    p.bg_scallop,
                    p.bg_dash,
                    p.bg_doodle,
                    p.bg_doodle_2,
                ] {
                    assert_eq!(tok.a(), 255);
                    assert_ne!(
                        tok, p.bg_base,
                        "backdrop token must separate cleanly from bg_base for {preset:?} dark={is_dark}"
                    );
                }
            }
        }
    }

    #[test]
    fn color_spec_2025_presets_pass_contrast_and_dark_ink_on_dark_primaries() {
        for preset in M3eColorPreset::ALL {
            for is_dark in [true, false] {
                let p = palette_for_preset(
                    preset,
                    M3eColorScheme::Expressive,
                    M3eContrast::Standard,
                    is_dark,
                );
                for (name, fg, bg) in [
                    ("on_primary/primary", p.on_primary, p.primary),
                    ("on_secondary/secondary", p.on_secondary, p.secondary),
                    ("on_tertiary/tertiary", p.on_tertiary, p.tertiary),
                    ("on_surface/surface", p.on_surface, p.surface),
                    ("on_surface_variant/surface", p.on_surface_variant, p.surface),
                ] {
                    let ratio = contrast_ratio(fg, bg);
                    assert!(
                        ratio >= 4.5,
                        "{preset:?} dark={is_dark} {name} contrast {ratio:.2} < 4.5"
                    );
                }
                if is_dark {
                    assert!(
                        relative_luminance(p.on_primary) < relative_luminance(p.primary),
                        "{preset:?} dark mode on_primary must be darker ink than primary"
                    );
                }
            }
        }
    }

    #[test]
    fn dark_surfaces_follow_2025_monotonic_lightness_progression() {
        assert_eq!(tone_to_oklch_l(0.0), 0.0);
        assert!((tone_to_oklch_l(100.0) - 1.0).abs() < 1e-4);

        for scheme in M3eColorScheme::ALL {
            for contrast in M3eContrast::ALL {
                let p = generate_palette(DEFAULT_M3E_SEED, scheme, contrast, true);
                let l_lowest = relative_luminance(p.surface_container_lowest);
                let l_low = relative_luminance(p.surface_container_low);
                let l_mid = relative_luminance(p.surface_container);
                let l_high = relative_luminance(p.surface_container_high);
                let l_highest = relative_luminance(p.surface_container_highest);
                assert!(
                    l_lowest < l_low && l_low < l_mid && l_mid < l_high && l_high < l_highest,
                    "dark surfaces not strictly monotonic for {scheme:?} {contrast:?}: {l_lowest:.5} < {l_low:.5} < {l_mid:.5} < {l_high:.5} < {l_highest:.5}"
                );
            }
        }
    }

    #[test]
    fn dislike_correction_lifts_muddy_dark_olive_seeds() {
        let (fl, fc, fh) = fix_if_disliked_oklch(0.41, 0.08, 108.0);
        assert!((fl - 0.68).abs() < 1e-5);
        assert!((fc - 0.08).abs() < 1e-5);
        assert!((fh - 108.0).abs() < 1e-5);

        // Muddy dark olive solid image must be lifted out of the disliked lightness band.
        let olive = make_solid_rgba(48, 48, [75, 78, 22, 255]);
        let seed = extract_dominant_seed(&olive, 48, 48);
        let (l, c, h) = rgb_to_oklch(seed[0], seed[1], seed[2]);
        assert!(
            l > 0.62,
            "expected dislike correction to lift olive seed lightness > 0.62, got L={l:.3}, C={c:.3}, H={h:.1}"
        );
    }

    #[test]
    fn color_spec_2025_dark_surface_ladder_spans_at_least_18_tones_with_wcag_aa() {
        let (t_lowest, cm_lowest) = ColorSpec2025::surface_tone_and_chroma_mul(
            SurfaceRole2025::SurfaceContainerLowest,
            true,
            M3eContrast::Standard,
        );
        let (t_bg, cm_bg) = ColorSpec2025::surface_tone_and_chroma_mul(
            SurfaceRole2025::BgBase,
            true,
            M3eContrast::Standard,
        );
        let (t_dim, cm_dim) = ColorSpec2025::surface_tone_and_chroma_mul(
            SurfaceRole2025::SurfaceDim,
            true,
            M3eContrast::Standard,
        );
        let (t_surf, cm_surf) = ColorSpec2025::surface_tone_and_chroma_mul(
            SurfaceRole2025::Surface,
            true,
            M3eContrast::Standard,
        );
        let (t_low, cm_low) = ColorSpec2025::surface_tone_and_chroma_mul(
            SurfaceRole2025::SurfaceContainerLow,
            true,
            M3eContrast::Standard,
        );
        let (t_mid, cm_mid) = ColorSpec2025::surface_tone_and_chroma_mul(
            SurfaceRole2025::SurfaceContainer,
            true,
            M3eContrast::Standard,
        );
        let (t_high, cm_high) = ColorSpec2025::surface_tone_and_chroma_mul(
            SurfaceRole2025::SurfaceContainerHigh,
            true,
            M3eContrast::Standard,
        );
        let (t_highest, cm_highest) = ColorSpec2025::surface_tone_and_chroma_mul(
            SurfaceRole2025::SurfaceContainerHighest,
            true,
            M3eContrast::Standard,
        );
        let (t_bright, cm_bright) = ColorSpec2025::surface_tone_and_chroma_mul(
            SurfaceRole2025::SurfaceBright,
            true,
            M3eContrast::Standard,
        );

        assert_eq!(
            [t_lowest, t_bg, t_dim, t_surf, t_low, t_mid, t_high, t_highest, t_bright],
            [4.0, 6.0, 8.0, 10.0, 14.0, 18.0, 23.0, 29.0, 34.0]
        );
        assert!(t_highest - t_lowest >= 18.0);
        assert!(
            cm_lowest >= 0.80
                && cm_lowest < cm_bg
                && cm_bg < cm_dim
                && cm_dim < cm_surf
                && cm_surf < cm_low
                && cm_low < cm_mid
                && cm_mid < cm_high
                && cm_high < cm_highest
                && cm_highest < cm_bright
                && (cm_bright - 1.65).abs() < 1e-4
        );

        for scheme in M3eColorScheme::ALL {
            let p = generate_palette(DEFAULT_M3E_SEED, scheme, M3eContrast::Standard, true);
            for s in [
                p.surface_container_lowest,
                p.surface_dim,
                p.surface,
                p.surface_container_low,
                p.surface_container,
                p.surface_container_high,
                p.surface_container_highest,
                p.surface_bright,
            ] {
                assert!(contrast_ratio(p.on_surface, s) >= 4.5);
                assert!(contrast_ratio(p.on_surface_variant, s) >= 4.5);
            }
            assert!(contrast_ratio(p.on_primary, p.primary) >= 4.5);
            assert!(contrast_ratio(p.on_primary_container, p.primary_container) >= 4.5);
            assert!(contrast_ratio(p.on_secondary_container, p.secondary_container) >= 4.5);
            assert!(contrast_ratio(p.on_tertiary_container, p.tertiary_container) >= 4.5);
        }
    }

    #[test]
    fn all_nine_color_schemes_produce_distinct_hues_chromas_and_surfaces() {
        let seeds = [[0x7B, 0x68, 0xEE], [0xE8, 0x6A, 0x2C], [0x26, 0xB8, 0x8A]];
        for seed in seeds {
            for is_dark in [true, false] {
                let mut seen = HashSet::new();
                for scheme in M3eColorScheme::ALL {
                    let p = generate_palette(seed, scheme, M3eContrast::Standard, is_dark);
                    let sig = (
                        p.surface_container.to_array(),
                        p.primary.to_array(),
                        p.secondary.to_array(),
                        p.tertiary.to_array(),
                    );
                    assert!(
                        seen.insert(sig),
                        "scheme {scheme:?} collided for seed={seed:?} dark={is_dark}"
                    );
                }
                assert_eq!(seen.len(), M3eColorScheme::ALL.len());

                let rainbow =
                    generate_palette(seed, M3eColorScheme::Rainbow, M3eContrast::Standard, is_dark);
                let (_sl, r_sc, _sh) = rgb_to_oklch(
                    rainbow.surface.r(),
                    rainbow.surface.g(),
                    rainbow.surface.b(),
                );
                let (_pl, r_pc, _ph) = rgb_to_oklch(
                    rainbow.primary.r(),
                    rainbow.primary.g(),
                    rainbow.primary.b(),
                );
                assert!(r_sc > 0.015, "Rainbow surface must retain its armor tint, got {r_sc:.4}");
                assert!(r_pc >= 0.08, "Rainbow primary must stay vivid, got {r_pc:.4}");

                let mono = generate_palette(
                    seed,
                    M3eColorScheme::Monochrome,
                    M3eContrast::Standard,
                    is_dark,
                );
                let (_ml, m_pc, _mh) =
                    rgb_to_oklch(mono.primary.r(), mono.primary.g(), mono.primary.b());
                assert!(m_pc < 0.01, "Monochrome primary must be zero chroma, got {m_pc:.4}");

                let vibrant =
                    generate_palette(seed, M3eColorScheme::Vibrant, M3eContrast::Standard, is_dark);
                let tonal = generate_palette(
                    seed,
                    M3eColorScheme::TonalSpot,
                    M3eContrast::Standard,
                    is_dark,
                );
                let neutral =
                    generate_palette(seed, M3eColorScheme::Neutral, M3eContrast::Standard, is_dark);
                let (_vl, v_sc, _vh) = rgb_to_oklch(
                    vibrant.surface_container.r(),
                    vibrant.surface_container.g(),
                    vibrant.surface_container.b(),
                );
                let (_tl, t_sc, _th) = rgb_to_oklch(
                    tonal.surface_container.r(),
                    tonal.surface_container.g(),
                    tonal.surface_container.b(),
                );
                let (_nl, n_sc, _nh) = rgb_to_oklch(
                    neutral.surface_container.r(),
                    neutral.surface_container.g(),
                    neutral.surface_container.b(),
                );
                assert!(
                    v_sc > t_sc && t_sc > n_sc,
                    "expected Vibrant ({v_sc:.4}) > TonalSpot ({t_sc:.4}) > Neutral ({n_sc:.4}) surface chroma for seed={seed:?} dark={is_dark}"
                );
            }
        }
    }

    #[test]
    fn rainbow_uses_cobalt_red_and_amber_with_contrasting_armor_surfaces() {
        let cobalt_seed = M3eColorPreset::OceanBlue.seed_rgb();
        let (_, _, seed_h) = rgb_to_oklch(cobalt_seed[0], cobalt_seed[1], cobalt_seed[2]);
        let hue_dist = |a: f32, b: f32| {
            let d = (a - b).abs().rem_euclid(360.0);
            d.min(360.0 - d)
        };
        for is_dark in [true, false] {
            for contrast in M3eContrast::ALL {
                let p = generate_palette(cobalt_seed, M3eColorScheme::Rainbow, contrast, is_dark);
                let (lightness, _, hue) = rgb_to_oklch(p.surface.r(), p.surface.g(), p.surface.b());
                if is_dark {
                    assert!((240.0..=275.0).contains(&hue) && lightness < 0.30);
                } else {
                    assert!((65.0..=105.0).contains(&hue) && lightness > 0.90);
                }
                for (accent, ink, container, container_ink, target) in [
                    (p.primary, p.on_primary, p.primary_container, p.on_primary_container, seed_h),
                    (p.secondary, p.on_secondary, p.secondary_container, p.on_secondary_container, (seed_h + 127.0).rem_euclid(360.0)),
                    (p.tertiary, p.on_tertiary, p.tertiary_container, p.on_tertiary_container, (seed_h + 187.0).rem_euclid(360.0)),
                ] {
                    let (_, chroma, hue) = rgb_to_oklch(container.r(), container.g(), container.b());
                    assert!(
                        hue_dist(hue, target) < 14.0 && chroma > 0.045,
                        "Rainbow {contrast:?}, dark={is_dark}: expected hue near {target:.1}, got {hue:.1} at chroma {chroma:.3}"
                    );
                    assert!(contrast_ratio(ink, accent) >= contrast_floor(contrast));
                    assert!(contrast_ratio(container_ink, container) >= contrast_floor(contrast));
                }
            }
        }
    }

    #[test]
    fn rainbow_produces_distinct_primary_hues_across_presets() {
        let hue_dist = |a: f32, b: f32| {
            let d = (a - b).abs().rem_euclid(360.0);
            d.min(360.0 - d)
        };
        for is_dark in [true, false] {
            let indigo = palette_for_preset(
                M3eColorPreset::Indigo,
                M3eColorScheme::Rainbow,
                M3eContrast::Standard,
                is_dark,
            );
            let emerald = palette_for_preset(
                M3eColorPreset::Emerald,
                M3eColorScheme::Rainbow,
                M3eContrast::Standard,
                is_dark,
            );
            let coral = palette_for_preset(
                M3eColorPreset::Coral,
                M3eColorScheme::Rainbow,
                M3eContrast::Standard,
                is_dark,
            );
            let (_, _, h_indigo) = rgb_to_oklch(indigo.primary.r(), indigo.primary.g(), indigo.primary.b());
            let (_, _, h_emerald) = rgb_to_oklch(emerald.primary.r(), emerald.primary.g(), emerald.primary.b());
            let (_, _, h_coral) = rgb_to_oklch(coral.primary.r(), coral.primary.g(), coral.primary.b());
            assert!(
                hue_dist(h_indigo, h_emerald) > 50.0,
                "Rainbow Indigo ({h_indigo:.1}) and Emerald ({h_emerald:.1}) must have distinct primary hues"
            );
            assert!(
                hue_dist(h_indigo, h_coral) > 50.0,
                "Rainbow Indigo ({h_indigo:.1}) and Coral ({h_coral:.1}) must have distinct primary hues"
            );
        }
    }
}
