//! Pure `egui::Painter` visual renderers for all 5 living cloud mascot forms,
//! expressions, and the shatter-swap transition.
//!
//! Strictly UNORM-safe (zero `from_white_alpha` / `from_rgba_unmultiplied`), zero
//! blur shaders, and star-shaped triangle-fan triangulation so concave scalloped
//! cloud valleys render cleanly at every DPI and size.

use std::f32::consts::TAU;

use egui::epaint::Mesh;
use egui::{Align2, Color32, CornerRadius, FontId, Painter, Pos2, Rect, Shape, Stroke, Vec2, pos2, vec2};

use crate::ui::color::{mix_rgb, unorm_tint, unorm_white};
use crate::ui::m3e::motion::eval_cubic_bezier;

use super::sdf;
use super::state::{EyeExpression, MascotForm};

/// Time-of-day palette regime for the `Basic` cloud form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeOfDay {
    Morning,
    Noon,
    Night,
}

/// Maps local hour (`0..=23`) to the `Basic` form's sky mood.
#[inline]
pub const fn resolve_time_of_day(hour: u8) -> TimeOfDay {
    match hour {
        5..11 => TimeOfDay::Morning,
        11..18 => TimeOfDay::Noon,
        _ => TimeOfDay::Night,
    }
}

/// Per-frame visual parameters passed into [`paint_mascot_form`] and [`paint_shatter_swap`].
#[derive(Debug, Clone, Copy)]
pub struct MascotPaintParams {
    pub squash_x: f32,
    pub squash_y: f32,
    pub phase: f32,
    pub eye_expression: EyeExpression,
    pub blink_openness: f32,
    pub gaze: Vec2,
    pub dizzy_angle: f32,
    pub decay_progress: f32,
    pub hour: u8,
    pub accent: Color32,
    pub is_light: bool,
    pub ppp: f32,
}

impl Default for MascotPaintParams {
    fn default() -> Self {
        Self {
            squash_x: 1.0,
            squash_y: 1.0,
            phase: 0.0,
            eye_expression: EyeExpression::Normal,
            blink_openness: 1.0,
            gaze: Vec2::ZERO,
            dizzy_angle: 0.0,
            decay_progress: 0.35,
            hour: 12,
            accent: Color32::from_rgb(122, 168, 255),
            is_light: false,
            ppp: 1.0,
        }
    }
}

/// Renders one cloud mascot form centered at `center` with logical half-width `radius`.
pub fn paint_mascot_form(
    painter: &Painter,
    center: Pos2,
    radius: f32,
    form: MascotForm,
    params: &MascotPaintParams,
) {
    if !radius.is_finite() || radius <= 1.0 {
        return;
    }
    let sx = params.squash_x.clamp(0.55, 1.55);
    let sy = params.squash_y.clamp(0.55, 1.55);

    match form {
        MascotForm::Basic => paint_basic(painter, center, radius, sx, sy, params),
        MascotForm::SpiritCore => paint_spirit_core(painter, center, radius, sx, sy, params),
        MascotForm::Fluffy => paint_fluffy(painter, center, radius, sx, sy, params),
        MascotForm::PartialDecay => paint_partial_decay(painter, center, radius, sx, sy, params),
        MascotForm::FullMatrix => paint_full_matrix(painter, center, radius, sx, sy, params),
    }
}

/// Renders a directional shatter transition from `outgoing` into `incoming`.
#[allow(clippy::too_many_arguments)]
pub fn paint_shatter_swap(
    painter: &Painter,
    center: Pos2,
    radius: f32,
    outgoing: MascotForm,
    incoming: MascotForm,
    progress: f32,
    dir: f32,
    params: &MascotPaintParams,
) {
    if !radius.is_finite() || radius <= 1.0 {
        return;
    }
    let t = if progress.is_finite() {
        progress.clamp(0.0, 1.0)
    } else {
        1.0
    };
    let sign = if dir.is_finite() && dir < 0.0 { -1.0 } else { 1.0 };

    // Outgoing core ghost vanishes quickly before the shards disperse across the gap.
    if t < 0.34 {
        let ghost_t = t / 0.34;
        let out_shift = vec2(sign * radius * 0.42 * ghost_t, -radius * 0.06 * ghost_t);
        let mut out_params = *params;
        out_params.squash_x = params.squash_x * (1.0 + 0.14 * ghost_t);
        out_params.squash_y = params.squash_y * (1.0 - 0.18 * ghost_t);
        paint_mascot_form(
            painter,
            center + out_shift,
            radius * (1.0 - 0.16 * ghost_t),
            outgoing,
            &out_params,
        );
    }

    // Incoming form eases in along `-dir` and settles onto `center`.
    let eased_in = eval_cubic_bezier(0.22, 1.0, 0.36, 1.0, t);
    let in_scale = 0.58 + 0.42 * eased_in;
    let in_shift = vec2(-sign * radius * 1.15 * (1.0 - eased_in), (1.0 - eased_in) * -radius * 0.12);
    let mut in_params = *params;
    in_params.squash_x = params.squash_x * (0.9 + 0.1 * eased_in);
    in_params.squash_y = params.squash_y * (1.1 - 0.1 * eased_in);
    paint_mascot_form(
        painter,
        center + in_shift,
        radius * in_scale,
        incoming,
        &in_params,
    );

    // 20 deterministic RGB / accent / surface shard blocks blasting outward along `+dir`.
    let shard_fade = (1.0 - t).clamp(0.0, 1.0).powf(1.15);
    if shard_fade > 0.02 {
        let cyan = Color32::from_rgb(76, 224, 255);
        let magenta = Color32::from_rgb(255, 92, 186);
        let base_surface = if params.is_light {
            Color32::from_rgb(232, 238, 248)
        } else {
            Color32::from_rgb(214, 220, 242)
        };
        let palette = [params.accent, cyan, magenta, base_surface];

        for i in 0..20usize {
            let fi = i as f32;
            let h1 = hash01(i as u32 * 37 + 11);
            let h2 = hash01(i as u32 * 73 + 29);
            let h3 = hash01(i as u32 * 109 + 53);

            let origin = center + vec2((h1 - 0.5) * radius * 1.25, (h2 - 0.5) * radius * 0.88);
            let speed = 0.55 + h3 * 1.35;
            let travel = t * radius * 1.65 * speed;
            let vel_y = (h2 - 0.5) * 0.9 - 0.25 + 0.55 * t;
            let pos = origin + vec2(sign * travel, vel_y * radius * t * 1.2);
            let sz = (radius * (0.09 + 0.12 * h1) * (1.0 - 0.45 * t)).max(1.8);
            let col = unorm_tint(palette[i % palette.len()], shard_fade * (0.65 + 0.35 * h3));
            let rect = Rect::from_center_size(pos, vec2(sz, sz * (0.75 + 0.45 * (fi * 0.7).sin().abs())));
            painter.rect_filled(rect, CornerRadius::same(1), col);
        }
    }
}

fn paint_basic(
    painter: &Painter,
    center: Pos2,
    radius: f32,
    sx: f32,
    sy: f32,
    params: &MascotPaintParams,
) {
    let mood = resolve_time_of_day(params.hour);
    let contour = sdf::sample_cloud_contour(center, radius, sx, sy, params.phase);
    let rim_w = (radius * 0.055).clamp(1.0, 2.4);

    match mood {
        TimeOfDay::Morning => {
            // Golden sun peeking behind the upper-left cloud shoulder.
            let sun_c = center + vec2(-radius * 0.52 * sx, -radius * 0.48 * sy);
            let sun_r = radius * 0.33;
            let sun_halo = unorm_tint(Color32::from_rgb(255, 198, 92), 0.28);
            painter.circle_filled(sun_c, sun_r * 1.32, sun_halo);
            let ray_col = Color32::from_rgb(255, 196, 84);
            let ray_stroke = Stroke::new((radius * 0.045).clamp(1.0, 2.2), ray_col);
            for k in 0..8 {
                let a = (k as f32) * (TAU / 8.0) + params.phase * 0.18;
                let dir = vec2(a.cos(), a.sin());
                painter.line_segment(
                    [sun_c + dir * (sun_r * 1.18), sun_c + dir * (sun_r * 1.56)],
                    ray_stroke,
                );
            }
            painter.circle_filled(sun_c, sun_r, Color32::from_rgb(255, 206, 98));
            painter.circle_filled(
                sun_c + vec2(-sun_r * 0.2, -sun_r * 0.2),
                sun_r * 0.48,
                Color32::from_rgb(255, 232, 162),
            );

            let fill = Color32::from_rgb(255, 244, 214);
            let rim = Color32::from_rgb(186, 134, 72);
            let eye = Color32::from_rgb(56, 38, 24);
            fill_star_polygon(painter, center, &contour, fill);
            paint_crown_sheen(painter, center, radius, sx, sy, unorm_white(0.45));
            painter.add(Shape::closed_line(contour, Stroke::new(rim_w, rim)));
            paint_eyes(painter, center, radius, sx, sy, params, (eye, unorm_white(0.85)));
        }
        TimeOfDay::Noon => {
            let fill = Color32::from_rgb(218, 240, 255);
            let rim = if params.is_light {
                Color32::from_rgb(76, 132, 188)
            } else {
                Color32::from_rgb(138, 198, 246)
            };
            let eye = Color32::from_rgb(24, 52, 92);
            fill_star_polygon(painter, center, &contour, fill);
            paint_crown_sheen(painter, center, radius, sx, sy, unorm_white(0.55));
            painter.add(Shape::closed_line(contour, Stroke::new(rim_w, rim)));
            paint_eyes(painter, center, radius, sx, sy, params, (eye, unorm_white(0.92)));
        }
        TimeOfDay::Night => {
            // Crisp polygon crescent moon behind the upper-left lobe (no background-matching hack).
            let moon_c = center + vec2(-radius * 0.56 * sx, -radius * 0.50 * sy);
            let moon_r = radius * 0.30;
            paint_crescent_moon(painter, moon_c, moon_r, Color32::from_rgb(255, 238, 182));

            let star_col = Color32::from_rgb(255, 244, 198);
            paint_four_point_star(
                painter,
                center + vec2(radius * 0.68 * sx, -radius * 0.56 * sy),
                radius * 0.12,
                star_col,
            );
            paint_four_point_star(
                painter,
                center + vec2(-radius * 0.84 * sx, -radius * 0.18 * sy),
                radius * 0.085,
                unorm_tint(Color32::from_rgb(214, 224, 255), 0.92),
            );

            let fill = Color32::from_rgb(48, 52, 96);
            let rim = Color32::from_rgb(164, 182, 246);
            let eye = Color32::from_rgb(255, 232, 168);
            fill_star_polygon(painter, center, &contour, fill);
            paint_crown_sheen(
                painter,
                center,
                radius,
                sx,
                sy,
                unorm_tint(Color32::from_rgb(176, 194, 255), 0.24),
            );
            painter.add(Shape::closed_line(contour, Stroke::new(rim_w, rim)));
            paint_eyes(painter, center, radius, sx, sy, params, (eye, unorm_white(0.75)));
        }
    }
}

fn paint_spirit_core(
    painter: &Painter,
    center: Pos2,
    radius: f32,
    sx: f32,
    sy: f32,
    params: &MascotPaintParams,
) {
    let contour = sdf::sample_cloud_contour(center, radius, sx, sy, params.phase);
    let shell = Color32::from_rgb(38, 30, 74);
    fill_star_polygon(painter, center, &contour, shell);

    // Drifting multi-tone inner nebula layers kept strictly inside the cloud silhouette.
    let p = params.phase;
    let neb_a = center + vec2((p * 0.8).sin() * radius * 0.22 * sx, (p * 0.6).cos() * radius * 0.10 * sy);
    let neb_b = center + vec2((p * 0.7 + 2.1).cos() * radius * 0.24 * sx, (p * 0.9 + 1.0).sin() * radius * 0.11 * sy);
    let neb_c = center + vec2((p * 0.6 + 4.2).sin() * radius * 0.15 * sx, -radius * 0.14 * sy);

    painter.circle_filled(
        neb_a,
        radius * 0.44,
        unorm_tint(Color32::from_rgb(174, 86, 255), 0.34),
    );
    painter.circle_filled(
        neb_b,
        radius * 0.39,
        unorm_tint(Color32::from_rgb(66, 206, 255), 0.30),
    );
    painter.circle_filled(
        neb_c,
        radius * 0.29,
        unorm_tint(mix_rgb(params.accent, Color32::from_rgb(120, 112, 255), 0.45), 0.28),
    );

    // Crisp 4-point star sparkles inside the silhouette.
    let stars = [
        (vec2(-0.46, -0.14), 0.085, Color32::from_rgb(232, 246, 255)),
        (vec2(0.06, -0.34), 0.105, Color32::from_rgb(255, 224, 255)),
        (vec2(0.49, -0.10), 0.075, Color32::from_rgb(164, 240, 255)),
        (vec2(-0.08, 0.42), 0.065, Color32::from_rgb(212, 228, 255)),
    ];
    for (i, (off, sr, col)) in stars.into_iter().enumerate() {
        let twinkle = 0.78 + 0.22 * (p * 2.4 + i as f32 * 1.7).sin();
        paint_four_point_star(
            painter,
            center + vec2(off.x * radius * sx, off.y * radius * sy),
            radius * sr * twinkle,
            col,
        );
    }

    let rim = mix_rgb(Color32::from_rgb(174, 208, 255), params.accent, 0.35);
    painter.add(Shape::closed_line(
        contour,
        Stroke::new((radius * 0.062).clamp(1.2, 2.5), rim),
    ));

    let eye = Color32::from_rgb(246, 248, 255);
    paint_eyes(painter, center, radius, sx, sy, params, (eye, unorm_tint(Color32::from_rgb(164, 236, 255), 0.9)));
}

fn paint_fluffy(
    painter: &Painter,
    center: Pos2,
    radius: f32,
    sx: f32,
    sy: f32,
    params: &MascotPaintParams,
) {
    let (body_fill, under_tint, rim_col, eye_col, catch_col) = if params.is_light {
        (
            Color32::from_rgb(252, 249, 244),
            mix_rgb(Color32::from_rgb(212, 204, 198), params.accent, 0.16),
            Color32::from_rgb(144, 134, 128),
            Color32::from_rgb(48, 40, 38),
            unorm_white(0.88),
        )
    } else {
        (
            Color32::from_rgb(244, 241, 238),
            mix_rgb(Color32::from_rgb(176, 174, 196), params.accent, 0.22),
            Color32::from_rgb(198, 194, 210),
            Color32::from_rgb(44, 38, 52),
            unorm_white(0.9),
        )
    };

    sdf::with_cached_fluffy_puffs(|puffs| {
        // Shaded lower rim puffs for plush cotton volume.
        for (i, &(anchor, rel_r)) in puffs.iter().enumerate() {
            let pulse = 1.0 + 0.045 * (params.phase * 1.4 + i as f32 * 0.9).sin();
            let pos = center + vec2(anchor.x * radius * sx, anchor.y * radius * sy + radius * 0.055 * sy);
            let r = radius * rel_r * pulse * (0.5 * (sx + sy));
            painter.circle_filled(pos, r + (radius * 0.025).clamp(0.6, 1.4), under_tint);
        }

        // Core cotton body + crisp bright puffs.
        let contour = sdf::sample_cloud_contour(center, radius * 0.95, sx, sy, params.phase);
        fill_star_polygon(painter, center, &contour, body_fill);

        for (i, &(anchor, rel_r)) in puffs.iter().enumerate() {
            let pulse = 1.0 + 0.05 * (params.phase * 1.4 + i as f32 * 0.9).sin();
            let pos = center + vec2(anchor.x * radius * sx, anchor.y * radius * sy);
            let r = radius * rel_r * pulse * (0.5 * (sx + sy));
            let puff_col = if anchor.y < 0.05 {
                Color32::from_rgb(255, 254, 252)
            } else {
                mix_rgb(body_fill, under_tint, 0.14)
            };
            painter.circle_filled(pos, r, puff_col);
            if anchor.y < -0.15 {
                painter.circle_stroke(
                    pos,
                    r,
                    Stroke::new((radius * 0.025).clamp(0.5, 1.1), unorm_tint(rim_col, 0.42)),
                );
            }
        }
    });

    // Soft top highlight puffs.
    painter.circle_filled(
        center + vec2(-radius * 0.16 * sx, -radius * 0.24 * sy),
        radius * 0.22,
        unorm_white(0.45),
    );
    paint_eyes(painter, center, radius, sx, sy, params, (eye_col, catch_col));
}

fn paint_partial_decay(
    painter: &Painter,
    center: Pos2,
    radius: f32,
    sx: f32,
    sy: f32,
    params: &MascotPaintParams,
) {
    let decay = params.decay_progress.clamp(0.0, 1.0);
    let mut contour = sdf::sample_cloud_contour(center, radius, sx, sy, params.phase);

    // Erode the upper-right contour edge directly into stepped voxel notches scaled by `decay`.
    let erode_strength = 0.08 + 0.56 * decay;
    for (i, pt) in contour.iter_mut().enumerate() {
        let nx = (pt.x - center.x) / (radius * sx).max(1e-4);
        let ny = (pt.y - center.y) / (radius * sy).max(1e-4);
        if nx > 0.04 && ny < 0.24 {
            let weight = ((nx - 0.04) / 0.96).clamp(0.0, 1.0) * ((0.24 - ny) / 0.96).clamp(0.0, 1.0);
            let bucket = (i / 3) as u32;
            let bit = hash01(bucket * 41 + 7);
            if bit < 0.35 + decay * 0.55 {
                let bite = (0.14 + 0.86 * hash01(bucket * 97 + 19)) * erode_strength * weight;
                let factor = (1.0 - bite).clamp(0.42, 1.0);
                pt.x = center.x + (pt.x - center.x) * factor;
                pt.y = center.y + (pt.y - center.y) * factor;
            }
        }
    }

    let base_fill = if params.is_light {
        mix_rgb(Color32::from_rgb(188, 194, 218), params.accent, 0.20)
    } else {
        mix_rgb(Color32::from_rgb(78, 74, 114), params.accent, 0.26)
    };
    let cyan = Color32::from_rgb(64, 226, 255);
    let magenta = Color32::from_rgb(255, 86, 178);

    // Subtle horizontal chromatic slice offset bands behind the cloud.
    let slice_jitter = (params.phase * 7.0).sin();
    let slice_specs = [
        (-0.34, 0.10, -0.14, 0.90, cyan, 0.42),
        (-0.08, 0.08, 0.18, 0.86, magenta, 0.38),
        (0.18, 0.07, -0.10, 0.72, params.accent, 0.32),
    ];
    for (idx, (ny, nh, nx_shift, nw, col, alpha)) in slice_specs.into_iter().enumerate() {
        let j = if idx == 1 { -slice_jitter } else { slice_jitter };
        let rect = Rect::from_center_size(
            center + vec2((nx_shift + 0.05 * j) * radius * sx * (0.4 + decay), ny * radius * sy),
            vec2(radius * nw * (0.9 + 0.2 * decay) * sx, (radius * nh * sy).max(1.4)),
        );
        painter.rect_filled(rect, CornerRadius::ZERO, unorm_tint(col, alpha * (0.55 + 0.45 * decay)));
    }

    // Eroded cloud body + crisp glowing glitch rim.
    fill_star_polygon(painter, center, &contour, base_fill);
    let rim_col = mix_rgb(Color32::from_rgb(168, 186, 232), params.accent, 0.35);
    painter.add(Shape::closed_line(
        contour,
        Stroke::new((radius * 0.055).clamp(1.0, 2.2), rim_col),
    ));

    // Crisp rectangular edge erosion accent voxels tucked along the upper-right bite seam.
    let edge_voxels = 4 + (decay * 5.0).round() as usize;
    let voxel_sz = (radius * (0.11 + 0.04 * decay)).max(2.0);
    for k in 0..edge_voxels {
        let h1 = hash01(k as u32 * 53 + 3);
        let h2 = hash01(k as u32 * 89 + 17);
        let px = center.x + (0.20 + h1 * 0.56) * radius * sx;
        let py = center.y + (-0.54 + h2 * 0.62) * radius * sy;
        let vcol = match k % 3 {
            0 => cyan,
            1 => magenta,
            _ => params.accent,
        };
        let rect = Rect::from_center_size(pos2(px, py), vec2(voxel_sz, voxel_sz));
        painter.rect_filled(
            rect,
            CornerRadius::ZERO,
            unorm_tint(vcol, if k % 2 == 0 { 0.85 } else { 0.55 }),
        );
    }

    // 8–12 detached RGB / accent pixel blocks drifting outward from the upper-right body.
    let block_count = 8 + (decay * 4.0).round() as usize;
    for i in 0..block_count {
        let h1 = hash01(i as u32 * 67 + 23);
        let h2 = hash01(i as u32 * 113 + 41);
        let drift = (0.18 + decay * 0.72) * (0.65 + 0.55 * h1);
        let jit_x = (params.phase * 4.5 + i as f32 * 1.9).sin() * radius * 0.05 * (0.4 + decay);
        let jit_y = (params.phase * 3.8 + i as f32 * 2.7).cos() * radius * 0.04 * (0.4 + decay);
        let px = center.x + (0.48 + h1 * 0.34 + drift * 0.62) * radius * sx + jit_x;
        let py = center.y + (-0.42 + h2 * 0.58 - drift * 0.38) * radius * sy + jit_y;
        let bsz = (radius * (0.075 + 0.075 * h2)).max(1.8);
        let col = match i % 3 {
            0 => cyan,
            1 => magenta,
            _ => params.accent,
        };
        let alpha = (0.45 + 0.50 * (1.0 - h1 * 0.5)).clamp(0.0, 1.0);
        painter.rect_filled(
            Rect::from_center_size(pos2(px, py), vec2(bsz, bsz)),
            CornerRadius::ZERO,
            unorm_tint(col, alpha),
        );
    }

    let eye_col = if params.is_light {
        Color32::from_rgb(28, 26, 48)
    } else {
        Color32::from_rgb(244, 248, 255)
    };
    paint_eyes(painter, center, radius, sx, sy, params, (eye_col, unorm_tint(cyan, 0.85)));
}

fn paint_full_matrix(
    painter: &Painter,
    center: Pos2,
    radius: f32,
    sx: f32,
    sy: f32,
    params: &MascotPaintParams,
) {
    let diameter = radius * 2.0;
    let ppp = params.ppp.max(1.0);
    let snap = |v: f32| (v * ppp).round() / ppp;

    let (bmin, bmax) = sdf::cloud_bounds_normalized();
    let (left_eye, right_eye) = sdf::cloud_eye_anchors();
    let gaze_off = vec2(params.gaze.x.clamp(-1.0, 1.0) * 0.07, params.gaze.y.clamp(-1.0, 1.0) * 0.05);
    let eye_l = left_eye + gaze_off;
    let eye_r = right_eye + gaze_off;

    let eye_open = params.blink_openness.clamp(0.12, 1.0);
    let eye_half_w = 0.095;
    let eye_half_h = 0.21 * eye_open;

    let in_eye_zone = |p: Vec2| -> bool {
        let dl = ((p.x - eye_l.x).abs() <= eye_half_w * 1.45)
            && ((p.y - eye_l.y).abs() <= eye_half_h * 1.25);
        let dr = ((p.x - eye_r.x).abs() <= eye_half_w * 1.45)
            && ((p.y - eye_r.y).abs() <= eye_half_h * 1.25);
        dl || dr
    };

    let (tile_base, glyph_hi, eye_col) = if params.is_light {
        (
            mix_rgb(Color32::from_rgb(28, 62, 118), params.accent, 0.35),
            mix_rgb(Color32::from_rgb(16, 42, 88), params.accent, 0.25),
            Color32::from_rgb(10, 22, 46),
        )
    } else {
        (
            mix_rgb(Color32::from_rgb(86, 214, 255), params.accent, 0.38),
            mix_rgb(Color32::from_rgb(212, 246, 255), params.accent, 0.20),
            Color32::from_rgb(248, 252, 255),
        )
    };

    if diameter >= 80.0 {
        // Large Preview: 20x15 SDF-sampled ASCII/matrix grid with depth-shaded glyphs.
        let (cols, rows) = (20usize, 15usize);
        let cell_w = ((bmax.x - bmin.x) * radius * sx) / (cols as f32);
        let cell_h = ((bmax.y - bmin.y) * radius * sy) / (rows as f32);
        let font_sz = (cell_h * 0.96).max(6.0);
        let font = FontId::monospace(font_sz);

        sdf::with_cached_matrix_grid(cols, rows, |cells| {
            for cell in cells {
                if in_eye_zone(cell.norm_pos) {
                    continue;
                }
                let pos = center + vec2(cell.norm_pos.x * radius * sx, cell.norm_pos.y * radius * sy);
                let flicker = if cell.sdf_depth < 0.25 {
                    0.85 + 0.15 * (params.phase * 3.1 + (cell.col * 7 + cell.row * 13) as f32).sin()
                } else {
                    1.0
                };
                let tile_rect = Rect::from_center_size(pos, vec2((cell_w - 1.0).max(1.0), (cell_h - 1.0).max(1.0)));
                let tile_alpha = (0.12 + 0.34 * cell.sdf_depth) * flicker;
                painter.rect_filled(tile_rect, CornerRadius::same(1), unorm_tint(tile_base, tile_alpha));

                let ch = if cell.sdf_depth >= 0.80 {
                    "@"
                } else if cell.sdf_depth >= 0.62 {
                    "#"
                } else if cell.sdf_depth >= 0.44 {
                    "%"
                } else if cell.sdf_depth >= 0.28 {
                    "+"
                } else if cell.sdf_depth >= 0.14 {
                    ":"
                } else {
                    "."
                };
                let txt_col = if params.is_light {
                    unorm_tint(glyph_hi, (0.58 + 0.42 * cell.sdf_depth) * flicker)
                } else {
                    unorm_tint(
                        mix_rgb(tile_base, glyph_hi, cell.sdf_depth),
                        (0.55 + 0.45 * cell.sdf_depth) * flicker,
                    )
                };
                painter.text(pos, Align2::CENTER_CENTER, ch, font.clone(), txt_col);
            }
        });
    } else {
        // Compact Dock (32–44px): 14x10 physical-pixel-snapped grid with 1px physical gutters.
        let (cols, rows) = (14usize, 10usize);
        let cell_w = ((bmax.x - bmin.x) * radius * sx) / (cols as f32);
        let cell_h = ((bmax.y - bmin.y) * radius * sy) / (rows as f32);
        let gutter = 1.0 / ppp;

        sdf::with_cached_matrix_grid(cols, rows, |cells| {
            for cell in cells {
                if in_eye_zone(cell.norm_pos) {
                    continue;
                }
                let cx = center.x + cell.norm_pos.x * radius * sx;
                let cy = center.y + cell.norm_pos.y * radius * sy;
                let x0 = snap(cx - cell_w * 0.5);
                let y0 = snap(cy - cell_h * 0.5);
                let x1 = snap(cx + cell_w * 0.5) - gutter;
                let y1 = snap(cy + cell_h * 0.5) - gutter;
                let rect = Rect::from_min_max(pos2(x0, y0), pos2(x1.max(x0 + gutter), y1.max(y0 + gutter)));
                let tone = if params.is_light {
                    mix_rgb(tile_base, glyph_hi, cell.sdf_depth * 0.65)
                } else {
                    mix_rgb(tile_base, glyph_hi, cell.sdf_depth * 0.85)
                };
                let alpha = 0.42 + 0.58 * cell.sdf_depth;
                painter.rect_filled(rect, CornerRadius::ZERO, unorm_tint(tone, alpha));
            }
        });
    }

    // Crisp glowing pixel eyes (always unmistakably legible even at 32px).
    let mut eye_params = *params;
    eye_params.ppp = ppp;
    paint_eyes(painter, center, radius, sx, sy, &eye_params, (eye_col, unorm_tint(tile_base, 0.9)));
}

fn paint_eyes(
    painter: &Painter,
    center: Pos2,
    radius: f32,
    sx: f32,
    sy: f32,
    params: &MascotPaintParams,
    (eye_col, catch_col): (Color32, Color32),
) {
    let (left_n, right_n) = sdf::cloud_eye_anchors();
    let gaze = vec2(
        params.gaze.x.clamp(-1.0, 1.0) * radius * 0.085,
        params.gaze.y.clamp(-1.0, 1.0) * radius * 0.065,
    );
    let left_pos = center + vec2(left_n.x * radius * sx, left_n.y * radius * sy) + gaze;
    let right_pos = center + vec2(right_n.x * radius * sx, right_n.y * radius * sy) + gaze;

    let open = params.blink_openness.clamp(0.08, 1.0);
    let pill_w = (radius * 0.14).clamp(1.9, 12.0);
    let pill_h = (radius * 0.31 * open).clamp(1.6, 26.0);
    let line_w = (radius * 0.075).clamp(1.3, 5.2);

    let draw_pill = |pos: Pos2| {
        let rect = Rect::from_center_size(pos, vec2(pill_w, pill_h));
        let r = (pill_w * 0.5).round().clamp(1.0, 255.0) as u8;
        painter.rect_filled(rect, CornerRadius::same(r), eye_col);
        if radius >= 18.0 && open > 0.55 {
            painter.circle_filled(
                pos + vec2(-pill_w * 0.18, -pill_h * 0.24),
                (pill_w * 0.24).clamp(0.9, 2.8),
                catch_col,
            );
        }
    };

    match params.eye_expression {
        EyeExpression::Normal => {
            draw_pill(left_pos);
            draw_pill(right_pos);
        }
        EyeExpression::Wink { .. } => {
            draw_pill(left_pos);
            let hw = (radius * 0.11).clamp(2.2, 10.0);
            let hh = (radius * 0.095).clamp(2.0, 8.5);
            let pts = vec![
                right_pos + vec2(hw, -hh),
                right_pos + vec2(-hw * 0.7, 0.0),
                right_pos + vec2(hw, hh),
            ];
            painter.add(Shape::line(pts, Stroke::new(line_w, eye_col)));
        }
        EyeExpression::Happy { .. } => {
            let hw = (radius * 0.12).clamp(2.4, 11.0);
            let hh = (radius * 0.095).clamp(2.0, 8.5);
            for pos in [left_pos, right_pos] {
                let pts = vec![
                    pos + vec2(-hw, hh * 0.55),
                    pos + vec2(0.0, -hh * 0.75),
                    pos + vec2(hw, hh * 0.55),
                ];
                painter.add(Shape::line(pts, Stroke::new(line_w, eye_col)));
            }
        }
        EyeExpression::Dizzy { .. } => {
            let max_r = (radius * 0.14).clamp(3.0, 12.0);
            let stroke = Stroke::new((line_w * 0.72).max(1.0), eye_col);
            for (idx, pos) in [left_pos, right_pos].into_iter().enumerate() {
                let spin = if idx == 0 {
                    params.dizzy_angle
                } else {
                    -params.dizzy_angle
                };
                let steps = 18usize;
                let mut pts = Vec::with_capacity(steps);
                for k in 0..steps {
                    let frac = k as f32 / (steps - 1) as f32;
                    let theta = spin + frac * TAU * 1.85;
                    let rr = max_r * (0.12 + 0.88 * frac);
                    pts.push(pos + vec2(theta.cos() * rr, theta.sin() * rr));
                }
                painter.add(Shape::line(pts, stroke));
            }
        }
        EyeExpression::Sleepy => {
            let bw = (radius * 0.22).clamp(3.6, 16.0);
            let bh = (radius * 0.068).clamp(1.6, 4.6);
            let r = (bh * 0.5).round().clamp(1.0, 255.0) as u8;
            for pos in [left_pos, right_pos] {
                painter.rect_filled(
                    Rect::from_center_size(pos + vec2(0.0, radius * 0.03), vec2(bw, bh)),
                    CornerRadius::same(r),
                    eye_col,
                );
            }
        }
    }
}

/// Star-shaped triangle-fan fill so concave scalloped cloud valleys triangulate accurately.
fn fill_star_polygon(painter: &Painter, center: Pos2, contour: &[Pos2], fill: Color32) {
    if contour.len() < 3 {
        return;
    }
    let mut mesh = Mesh::default();
    mesh.colored_vertex(center, fill);
    for &p in contour {
        mesh.colored_vertex(p, fill);
    }
    let n = contour.len() as u32;
    for i in 0..n {
        let a = 1 + i;
        let b = 1 + ((i + 1) % n);
        mesh.add_triangle(0, a, b);
    }
    painter.add(Shape::mesh(mesh));
}

fn paint_crown_sheen(painter: &Painter, center: Pos2, radius: f32, sx: f32, sy: f32, color: Color32) {
    let p0 = center + vec2(-radius * 0.28 * sx, -radius * 0.44 * sy);
    let p1 = center + vec2(-radius * 0.04 * sx, -radius * 0.54 * sy);
    let p2 = center + vec2(radius * 0.22 * sx, -radius * 0.48 * sy);
    painter.add(Shape::line(
        vec![p0, p1, p2],
        Stroke::new((radius * 0.06).clamp(1.2, 3.0), color),
    ));
}

/// Crisp tilted crescent moon built as a triangle strip so it composites cleanly on any backdrop.
fn paint_crescent_moon(painter: &Painter, center: Pos2, r: f32, fill: Color32) {
    let segs = 16usize;
    let tilt = -0.58_f32;
    let (st, ct) = tilt.sin_cos();
    let rot = |v: Vec2| pos2(center.x + v.x * ct - v.y * st, center.y + v.x * st + v.y * ct);

    let mut mesh = Mesh::default();
    for i in 0..=segs {
        let s = (i as f32 / segs as f32) * 2.0 - 1.0;
        let arc = (1.0 - s * s).max(0.0).sqrt();
        let wrap = s * s * r * 0.24;
        let y = s * r;
        let outer = vec2(arc * r - wrap, y);
        let inner = vec2(arc * r * 0.30 - wrap, y);
        mesh.colored_vertex(rot(outer), fill);
        mesh.colored_vertex(rot(inner), fill);
    }
    for i in 0..segs as u32 {
        let base = i * 2;
        mesh.add_triangle(base, base + 1, base + 2);
        mesh.add_triangle(base + 1, base + 3, base + 2);
    }
    painter.add(Shape::mesh(mesh));
}

fn paint_four_point_star(painter: &Painter, center: Pos2, r: f32, fill: Color32) {
    if r <= 0.5 {
        return;
    }
    let inner = r * 0.28;
    let pts = [
        center + vec2(0.0, -r),
        center + vec2(inner, -inner),
        center + vec2(r, 0.0),
        center + vec2(inner, inner),
        center + vec2(0.0, r),
        center + vec2(-inner, inner),
        center + vec2(-r, 0.0),
        center + vec2(-inner, -inner),
    ];
    fill_star_polygon(painter, center, &pts, fill);
}

#[inline]
fn hash01(n: u32) -> f32 {
    let mut x = n.wrapping_mul(0x9E37_79B9);
    x ^= x >> 16;
    x = x.wrapping_mul(0x7FEB_352D);
    x ^= x >> 15;
    (x & 0xFFFF) as f32 / 65535.0
}
