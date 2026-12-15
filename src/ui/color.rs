use egui::Color32;

/// Premultiplied white alpha for `DXGI_FORMAT_R8G8B8A8_UNORM` (`SrcBlend=ONE, DestBlend=INV_SRC_ALPHA`).
/// Avoids `egui::Color32::from_white_alpha` gamma-lifting (`0.06 -> 0.27`).
#[inline]
pub fn unorm_white(alpha: f32) -> Color32 {
    let v = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color32::from_rgba_premultiplied(v, v, v, v)
}

/// Premultiplied black alpha for `DXGI_FORMAT_R8G8B8A8_UNORM`.
#[inline]
pub fn unorm_black(alpha: f32) -> Color32 {
    let a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color32::from_rgba_premultiplied(0, 0, 0, a)
}

/// Premultiplied tinted color for `DXGI_FORMAT_R8G8B8A8_UNORM`.
#[inline]
pub fn unorm_tint(rgb: Color32, alpha: f32) -> Color32 {
    let a = alpha.clamp(0.0, 1.0);
    Color32::from_rgba_premultiplied(
        (f32::from(rgb.r()) * a).round() as u8,
        (f32::from(rgb.g()) * a).round() as u8,
        (f32::from(rgb.b()) * a).round() as u8,
        (a * 255.0).round() as u8,
    )
}

/// Theme-aware neutral ink (`unorm_black` on Light, `unorm_white` on Dark).
#[inline]
pub fn unorm_ink(is_light: bool, alpha: f32) -> Color32 {
    if is_light {
        unorm_black(alpha)
    } else {
        unorm_white(alpha)
    }
}

/// Composites a UNORM-premultiplied `fg` over opaque `bg` (`out = fg + bg * (1 - fg_a)`).
#[cfg_attr(not(test), allow(dead_code))]
#[inline]
pub fn blend_over(fg: Color32, bg: Color32) -> Color32 {
    let inv_a = 1.0 - (f32::from(fg.a()) / 255.0);
    Color32::from_rgb(
        (f32::from(fg.r()) + f32::from(bg.r()) * inv_a)
            .round()
            .clamp(0.0, 255.0) as u8,
        (f32::from(fg.g()) + f32::from(bg.g()) * inv_a)
            .round()
            .clamp(0.0, 255.0) as u8,
        (f32::from(fg.b()) + f32::from(bg.b()) * inv_a)
            .round()
            .clamp(0.0, 255.0) as u8,
    )
}

pub fn mix_rgb(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let inv = 1.0 - t;
    Color32::from_rgb(
        (f32::from(a.r()) * inv + f32::from(b.r()) * t).round() as u8,
        (f32::from(a.g()) * inv + f32::from(b.g()) * t).round() as u8,
        (f32::from(a.b()) * inv + f32::from(b.b()) * t).round() as u8,
    )
}

pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let inv = 1.0 - t;
    // Inputs are already UNORM-premultiplied `Color32`s; interpolate directly in premultiplied
    // space without calling `from_rgba_unmultiplied` (which would double-premultiply and gamma-lift).
    Color32::from_rgba_premultiplied(
        (f32::from(a.r()) * inv + f32::from(b.r()) * t).round() as u8,
        (f32::from(a.g()) * inv + f32::from(b.g()) * t).round() as u8,
        (f32::from(a.b()) * inv + f32::from(b.b()) * t).round() as u8,
        (f32::from(a.a()) * inv + f32::from(b.a()) * t).round() as u8,
    )
}

fn srgb_channel_lum(c: u8) -> f32 {
    let v = f32::from(c) / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

pub fn relative_luminance(color: Color32) -> f32 {
    0.2126 * srgb_channel_lum(color.r())
        + 0.7152 * srgb_channel_lum(color.g())
        + 0.0722 * srgb_channel_lum(color.b())
}

pub fn wcag_contrast(fg: Color32, bg: Color32) -> f32 {
    let l1 = relative_luminance(fg);
    let l2 = relative_luminance(bg);
    (l1.max(l2) + 0.05) / (l1.min(l2) + 0.05)
}

/// Attenuates overly bright cover wash colors (when `dim_bright` is active) and scales by `bg_brightness`.
pub fn attenuate_wash_color(
    color: Color32,
    dim_bright: bool,
    brightness: f32,
    is_light: bool,
) -> Color32 {
    let lum = relative_luminance(color);
    let dim_factor = if !is_light && dim_bright && lum > 0.36 {
        (0.36 / lum).clamp(0.42, 1.0)
    } else {
        1.0
    };
    let scale = (dim_factor * brightness).clamp(0.15, 1.5);
    Color32::from_rgb(
        (f32::from(color.r()) * scale).round().clamp(0.0, 255.0) as u8,
        (f32::from(color.g()) * scale).round().clamp(0.0, 255.0) as u8,
        (f32::from(color.b()) * scale).round().clamp(0.0, 255.0) as u8,
    )
}

pub fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

pub fn ease_in_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    }
}

/// `ytm-rs` `anim_bool_timed` parity: egui's linear bool animation remapped through cubic ease-out.
pub fn anim_bool_timed(ctx: &egui::Context, id: egui::Id, value: bool, secs: f32) -> f32 {
    ease_out_cubic(ctx.animate_bool_with_time(id, value, secs))
}

/// Converts an RGB color into perceptual `(hue_deg, chroma_0_100, tone_0_100)` for Matugen HCT.
pub fn rgb_to_hct(r: u8, g: u8, b: u8) -> (f32, f32, f32) {
    let rf = f32::from(r) / 255.0;
    let gf = f32::from(g) / 255.0;
    let bf = f32::from(b) / 255.0;

    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let delta = max - min;

    let hue = if delta <= 1e-5 {
        210.0
    } else if (max - rf).abs() <= 1e-5 {
        60.0 * (((gf - bf) / delta).rem_euclid(6.0))
    } else if (max - gf).abs() <= 1e-5 {
        60.0 * (((bf - rf) / delta) + 2.0)
    } else {
        60.0 * (((rf - gf) / delta) + 4.0)
    };

    let luma = 0.2126 * rf + 0.7152 * gf + 0.0722 * bf;
    let tone = (luma * 100.0).clamp(0.0, 100.0);
    let chroma = (delta * 100.0).clamp(0.0, 100.0);
    (hue, chroma, tone)
}

/// Synthesizes an sRGB `Color32` from Matugen-style `(hue_deg, chroma, tone)` coordinates.
pub fn hct_tone_color(hue_deg: f32, chroma: f32, tone: f32) -> Color32 {
    let t = (tone / 100.0).clamp(0.0, 1.0);
    let c = (chroma / 100.0).clamp(0.0, 1.0);
    let sat = (c * (1.0 - (2.0 * t - 1.0).abs() * 0.45)).clamp(0.0, 0.92);
    let h = hue_deg.rem_euclid(360.0) / 60.0;
    let x = 1.0 - ((h % 2.0) - 1.0).abs();

    let (r1, g1, b1) = match h as u32 {
        0 => (1.0, x, 0.0),
        1 => (x, 1.0, 0.0),
        2 => (0.0, 1.0, x),
        3 => (0.0, x, 1.0),
        4 => (x, 0.0, 1.0),
        _ => (1.0, 0.0, x),
    };

    let pure_luma = 0.2126 * r1 + 0.7152 * g1 + 0.0722 * b1;
    let r_mixed = t + (r1 - pure_luma) * sat * 0.72;
    let g_mixed = t + (g1 - pure_luma) * sat * 0.72;
    let b_mixed = t + (b1 - pure_luma) * sat * 0.72;

    Color32::from_rgb(
        (r_mixed.clamp(0.0, 1.0) * 255.0).round() as u8,
        (g_mixed.clamp(0.0, 1.0) * 255.0).round() as u8,
        (b_mixed.clamp(0.0, 1.0) * 255.0).round() as u8,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unorm_premultiplied_alpha_avoids_gamma_lift() {
        // 0.06 * 255 = 15.3 -> 15; `Color32::from_white_alpha(15)` gamma-lifts RGB to [68, 68, 68, 15].
        assert_eq!(unorm_white(0.06).to_array(), [15, 15, 15, 15]);
        assert_eq!(unorm_black(0.06).to_array(), [0, 0, 0, 15]);
        assert_eq!(
            unorm_tint(Color32::from_rgb(200, 100, 50), 0.5).to_array(),
            [100, 50, 25, 128]
        );
        assert_eq!(unorm_ink(false, 0.06), unorm_white(0.06));
        assert_eq!(unorm_ink(true, 0.06), unorm_black(0.06));
    }

    #[test]
    fn lerp_color_preserves_unorm_premultiplied_translucent_endpoints() {
        let a = unorm_white(0.5);
        assert_eq!(lerp_color(a, Color32::WHITE, 0.0), a);
        assert_eq!(lerp_color(a, Color32::WHITE, 1.0), Color32::WHITE);
        let mid = lerp_color(unorm_white(0.0), Color32::WHITE, 0.1);
        assert_eq!(mid.to_array(), [26, 26, 26, 26]);
    }

    #[test]
    fn ease_out_cubic_is_monotonic_and_clamped() {
        assert!((ease_out_cubic(0.0) - 0.0).abs() < 1e-6);
        assert!((ease_out_cubic(0.5) - 0.875).abs() < 1e-6);
        assert!((ease_out_cubic(1.0) - 1.0).abs() < 1e-6);
        assert!((ease_out_cubic(-0.5) - 0.0).abs() < 1e-6);
        assert!((ease_out_cubic(1.5) - 1.0).abs() < 1e-6);
    }
}
