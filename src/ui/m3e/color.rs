//! Material 3 Expressive (M3E) OKLCH color engine:
//! - Chroma-weighted 30-bin dominant hue seed extractor
//! - 9 Material 3 dynamic schemes × 3 contrast levels × Dark/Light tonal palette generator
//! - Deterministic WCAG 2.1 contrast enforcement & D3D11 UNORM-safe state-layer helpers

use egui::Color32;

pub use bong::config::{
    DEFAULT_M3E_SEED, DEFAULT_M3E_SEED_HEX, M3eColorPreset, M3eColorScheme, M3eContrast,
    M3eSeedSource, format_hex_rgb, parse_hex_rgb,
};

use crate::ui::artwork::{oklch_to_color, rgb_to_oklch};
use crate::ui::color::{unorm_ink, unorm_tint, wcag_contrast};

const HUE_BINS: usize = 30;
const BIN_WIDTH_DEG: f32 = 360.0 / HUE_BINS as f32;
const MAX_SAMPLES: f64 = 4096.0;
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

impl M3ePalette {
    /// Returns a UNORM-safe premultiplied scrim tint for wallpaper dimming or modals.
    #[inline]
    pub fn scrim_tint(&self, alpha: f32) -> Color32 {
        unorm_tint(self.scrim, alpha)
    }

    /// Returns a UNORM-safe premultiplied state layer (hover/press/focus overlay) for `color`.
    #[inline]
    pub fn state_layer(color: Color32, alpha: f32) -> Color32 {
        unorm_tint(color, alpha)
    }

    /// Returns a UNORM-safe premultiplied neutral ink overlay (`unorm_black` on Light, `unorm_white` on Dark).
    #[inline]
    pub fn neutral_state_layer(is_dark: bool, alpha: f32) -> Color32 {
        unorm_ink(!is_dark, alpha)
    }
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

/// Extracts a vivid, muddy-free dominant sRGB `[r, g, b]` seed from an RGBA8 pixel buffer
/// using deterministic stride sampling (`<= ~4096` samples) and 30 chroma-weighted OKLCH hue bins.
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

    let mut bin_weight = [0.0_f32; HUE_BINS];
    let mut bin_l = [0.0_f32; HUE_BINS];
    let mut bin_a = [0.0_f32; HUE_BINS];
    let mut bin_b = [0.0_f32; HUE_BINS];

    for iy in 0..sy {
        let y = (iy * h) / sy;
        let row_offset = y * w;
        for ix in 0..sx {
            let x = (ix * w) / sx;
            let idx = (row_offset + x) * 4;
            let a = rgba[idx + 3];
            if a < 128 {
                continue;
            }
            let (l, c, hue) = rgb_to_oklch(rgba[idx], rgba[idx + 1], rgba[idx + 2]);
            if !l.is_finite() || !c.is_finite() || !hue.is_finite() {
                continue;
            }
            if !(0.12..=0.94).contains(&l) || c < 0.04 {
                continue;
            }
            let bin = ((hue / BIN_WIDTH_DEG).floor() as usize).min(HUE_BINS - 1);
            let mid_pref = (1.0 - (l - 0.58).abs() * 1.1).clamp(0.25, 1.0);
            let weight = c.powf(1.5) * mid_pref;
            let (sin_h, cos_h) = hue.to_radians().sin_cos();

            bin_weight[bin] += weight;
            bin_l[bin] += l * weight;
            bin_a[bin] += c * cos_h * weight;
            bin_b[bin] += c * sin_h * weight;
        }
    }

    let mut peak = 0usize;
    let mut peak_w = 0.0_f32;
    for (i, &w_i) in bin_weight.iter().enumerate() {
        if w_i > peak_w {
            peak_w = w_i;
            peak = i;
        }
    }

    if peak_w <= 1e-6 {
        return DEFAULT_M3E_SEED;
    }

    // Smooth 3-bin circular neighborhood around the dominant hue peak.
    let neighbors = [(peak + HUE_BINS - 1) % HUE_BINS, peak, (peak + 1) % HUE_BINS];
    let (mut tot_w, mut tot_l, mut tot_a, mut tot_b) = (0.0_f32, 0.0_f32, 0.0_f32, 0.0_f32);
    for idx in neighbors {
        tot_w += bin_weight[idx];
        tot_l += bin_l[idx];
        tot_a += bin_a[idx];
        tot_b += bin_b[idx];
    }

    if tot_w <= 1e-6 || !tot_w.is_finite() {
        return DEFAULT_M3E_SEED;
    }

    let avg_l = (tot_l / tot_w).clamp(0.22, 0.84);
    let avg_a = tot_a / tot_w;
    let avg_b = tot_b / tot_w;
    let avg_c = avg_a.hypot(avg_b).clamp(0.04, 0.30);
    let avg_h = avg_b.atan2(avg_a).to_degrees().rem_euclid(360.0);

    let out = oklch_to_color(avg_l, avg_c, avg_h);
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
            primary_h: seed_h,
            primary_c: 0.135,
            secondary_h: rot(28.0),
            secondary_c: 0.088,
            tertiary_h: rot(315.0),
            tertiary_c: 0.118,
            neutral_h: rot(8.0),
            neutral_c: 0.011,
            neutral_var_c: 0.018,
            error_c: 0.165,
        },
        M3eColorScheme::Vibrant => SchemeSpec {
            primary_h: seed_h,
            primary_c: 0.185,
            secondary_h: rot(16.0),
            secondary_c: 0.095,
            tertiary_h: rot(42.0),
            tertiary_c: 0.130,
            neutral_h: seed_h,
            neutral_c: 0.014,
            neutral_var_c: 0.024,
            error_c: 0.185,
        },
        M3eColorScheme::TonalSpot => SchemeSpec {
            primary_h: seed_h,
            primary_c: 0.125,
            secondary_h: seed_h,
            secondary_c: 0.055,
            tertiary_h: rot(60.0),
            tertiary_c: 0.085,
            neutral_h: seed_h,
            neutral_c: 0.012,
            neutral_var_c: 0.020,
            error_c: 0.165,
        },
        M3eColorScheme::Fidelity => SchemeSpec {
            primary_h: seed_h,
            primary_c: seed_c.clamp(0.025, 0.22),
            secondary_h: seed_h,
            secondary_c: (seed_c * 0.45).clamp(0.015, 0.10),
            tertiary_h: rot(180.0),
            tertiary_c: (seed_c * 0.65).clamp(0.02, 0.14),
            neutral_h: seed_h,
            neutral_c: (seed_c * 0.10).clamp(0.008, 0.018),
            neutral_var_c: (seed_c * 0.18).clamp(0.012, 0.030),
            error_c: 0.165,
        },
        M3eColorScheme::Content => SchemeSpec {
            primary_h: seed_h,
            primary_c: seed_c.clamp(0.025, 0.20),
            secondary_h: rot(25.0),
            secondary_c: (seed_c * 0.50).clamp(0.018, 0.11),
            tertiary_h: rot(330.0),
            tertiary_c: (seed_c * 0.72).clamp(0.02, 0.15),
            neutral_h: seed_h,
            neutral_c: (seed_c * 0.09).clamp(0.006, 0.016),
            neutral_var_c: (seed_c * 0.16).clamp(0.010, 0.026),
            error_c: 0.165,
        },
        M3eColorScheme::Rainbow => SchemeSpec {
            primary_h: seed_h,
            primary_c: 0.150,
            secondary_h: rot(90.0),
            secondary_c: 0.095,
            tertiary_h: rot(180.0),
            tertiary_c: 0.120,
            neutral_h: seed_h,
            neutral_c: 0.0,
            neutral_var_c: 0.0,
            error_c: 0.165,
        },
        M3eColorScheme::FruitSalad => SchemeSpec {
            primary_h: rot(325.0),
            primary_c: 0.150,
            secondary_h: rot(35.0),
            secondary_c: 0.105,
            tertiary_h: seed_h,
            tertiary_c: 0.125,
            neutral_h: rot(10.0),
            neutral_c: 0.014,
            neutral_var_c: 0.024,
            error_c: 0.175,
        },
        M3eColorScheme::Neutral => SchemeSpec {
            primary_h: seed_h,
            primary_c: 0.038,
            secondary_h: seed_h,
            secondary_c: 0.026,
            tertiary_h: rot(45.0),
            tertiary_c: 0.048,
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
        M3eColorScheme::Neutral => (spec.neutral_c.max(0.018), spec.neutral_h),
        _ => {
            // Attenuate muddy yellow-olive hues in dark mode while keeping surfaces richly chromatic.
            let is_olive = is_dark && (58.0..=118.0).contains(&spec.neutral_h);
            let h = if is_olive {
                (spec.neutral_h - 18.0).rem_euclid(360.0)
            } else {
                spec.neutral_h
            };
            let c = if is_dark {
                if is_olive { 0.048 } else { 0.088 }
            } else {
                0.030
            };
            (c, h)
        }
    };

    let tone_surf = |l: f32, c_mul: f32| {
        oklch_to_color(l.clamp(0.0, 1.0), (base_surf_c * c_mul).clamp(0.0, 0.16), surf_h)
    };
    let dark_surf_headroom = |l: f32, c_mul: f32| {
        make_bg_with_headroom(
            l,
            (base_surf_c * c_mul).clamp(0.0, 0.16),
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
            tone_surf(0.175 - surf_shift * 0.6, 0.72),
            tone_surf(0.155 - surf_shift * 0.6, 0.68),
            tone_surf(0.258 - surf_shift * 0.4, 1.05),
            tone_surf(0.145 - surf_shift * 0.6, 0.65),
            tone_surf(0.205 - surf_shift * 0.45, 0.85),
            tone_surf(0.258 - surf_shift * 0.4, 1.05),
            dark_surf_headroom((0.365 - surf_shift * 0.8).max(0.22), 1.38),
            dark_surf_headroom((0.435 - surf_shift * 1.1).max(0.25), 1.55),
            dark_surf_headroom((0.470 - surf_shift * 1.2).max(0.27), 1.58),
        )
    } else {
        (
            tone_surf(0.935, 1.25),
            tone_surf(0.895, 1.10),
            tone_surf((0.992 + surf_shift * 0.15).min(1.0), 0.12),
            Color32::WHITE,
            tone_surf((0.992 + surf_shift * 0.15).min(1.0), 0.15),
            tone_surf((0.985 + surf_shift * 0.2).min(1.0), 0.25),
            tone_surf(0.948 + surf_shift * 0.25, 0.70),
            tone_surf(0.918 + surf_shift * 0.30, 0.92),
            Color32::WHITE,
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

    let build_accent_group = |h: f32, c: f32| -> (Color32, Color32, Color32, Color32) {
        let c = c.min(if is_dark { 0.14 } else { 0.16 });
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

            let cont_l = (0.34 - container_shift).max(0.18);
            let container = make_bg_with_headroom(cont_l, c * 0.82, h, true, min_ratio);
            let on_container = ensure_contrast_against(
                (0.91 + container_shift * 0.7).min(0.98),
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

            let cont_l = (0.89 + container_shift * 0.55).min(0.96);
            let container = make_bg_with_headroom(cont_l, c * 0.50, h, false, min_ratio);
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

    let (primary, on_primary, primary_container, on_primary_container) =
        build_accent_group(spec.primary_h, spec.primary_c);
    let (secondary, on_secondary, secondary_container, on_secondary_container) =
        build_accent_group(spec.secondary_h, spec.secondary_c);
    let (tertiary, on_tertiary, tertiary_container, on_tertiary_container) =
        build_accent_group(spec.tertiary_h, spec.tertiary_c);
    let (error, on_error, error_container, on_error_container) =
        build_accent_group(ERROR_HUE_DEG, spec.error_c);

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
        spec.primary_c.min(if is_dark { 0.16 } else { 0.14 }),
        spec.primary_h,
        &[inverse_surface],
        min_ratio,
        !is_dark,
    );

    let (bg_pastel, bg_lobe, bg_scallop, bg_dash, bg_doodle, bg_doodle_2) =
        build_collage_tokens(&spec, surf_h, is_dark);

    M3ePalette {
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
    }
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
        enforce_palette_contrast(is_dark, contrast_floor(contrast), &mut p);
    }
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
            p.surface_container_low = Color32::WHITE;
            p.surface = Color32::WHITE;
            p.surface_container = Color32::WHITE;
            p.surface_container_high = Color32::from_rgb(0xF4, 0xF0, 0xFF);
            p.surface_container_highest = Color32::from_rgb(0xE8, 0xE0, 0xFF);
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
    let ensure_pair = |fg: &mut Color32, bgs: &[Color32], prefer_lighter: bool| {
        if bgs.iter().all(|&bg| contrast_ratio(*fg, bg) >= min_ratio) {
            return;
        }
        let (l, c, h) = rgb_to_oklch(fg.r(), fg.g(), fg.b());
        *fg = ensure_contrast_against(l, c, h, bgs, min_ratio, prefer_lighter);
    };
    ensure_pair(&mut p.on_surface, &all_surfaces, is_dark);
    ensure_pair(&mut p.on_surface_variant, &all_surfaces, is_dark);
    ensure_pair(&mut p.on_primary, &[p.primary], !is_dark);
    ensure_pair(&mut p.on_primary_container, &[p.primary_container], is_dark);
    ensure_pair(&mut p.on_secondary_container, &[p.secondary_container], is_dark);
    ensure_pair(&mut p.on_tertiary, &[p.tertiary], !is_dark);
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
    fn unorm_overlay_helpers_produce_linear_premultiplied_alpha() {
        let p = generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        assert_eq!(p.scrim_tint(0.55).to_array(), [0, 0, 0, 140]);
        assert_eq!(
            M3ePalette::state_layer(Color32::from_rgb(200, 100, 50), 0.5).to_array(),
            [100, 50, 25, 128]
        );
        assert_eq!(M3ePalette::neutral_state_layer(true, 0.06).to_array(), [15, 15, 15, 15]);
        assert_eq!(M3ePalette::neutral_state_layer(false, 0.06).to_array(), [0, 0, 0, 15]);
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
        assert_eq!(indigo_light.surface, Color32::WHITE);
        assert_eq!(indigo_light.primary, Color32::from_rgb(0x57, 0x3C, 0xC4));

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
}
