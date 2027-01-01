//! 3-Layer Sprite Renderer for Bông Pet:
//! - Layer 0: Separated floating celestial orb behind Basic forms (isolated from all code effects).
//! - Layer 1: Eyeless 128x128 3D cloud body texture via `egui::Shape::Mesh` (supports `Melt`,
//!   `PartialDecay` / `ShatterSwap`, and `FullMatrix` across all 9 base forms).
//! - Layer 2: Direct curved vector eyes painted onto the cloud face with ZERO dark visor box.

use std::f32::consts::TAU;

use egui::{Color32, Context, Painter, Pos2, Rect, Shape, Stroke, Vec2, pos2, vec2};

use crate::ui::color::unorm_tint;

use super::effects::{
    build_melt_mesh, melt_eye_droop_px, paint_full_matrix_sprite, paint_partial_decay_sprite,
    paint_shatter_swap_sprites, paint_sprite_quad,
};
use super::sprites::sprite_texture_id;
use super::state::{EyeExpression, MascotBaseForm};

/// Visible cloud bottom coordinate inside the `128x128` RGBA sprite (`y ≈ 106/128`).
pub const SPRITE_CLOUD_BOTTOM_V: f32 = 0.83;
/// Visual face vertical center inside the `128x128` RGBA sprite (`y ≈ 75/128`).
const SPRITE_FACE_CENTER_V: f32 = 0.585;
/// Horizontal half-spacing between left and right eyes as a fraction of sprite width.
const SPRITE_EYE_HALF_SPAN_U: f32 = 0.125;

/// Per-frame parameters passed into [`paint_mascot_3layer`] and [`paint_shatter_swap_3layer`].
#[derive(Debug, Clone, Copy)]
pub struct MascotPaintParams {
    pub squash_x: f32,
    pub squash_y: f32,
    pub celestial_offset: Vec2,
    pub eye_expression: EyeExpression,
    pub gaze: Vec2,
    pub dizzy_angle: f32,
    pub partial_decay_active: bool,
    pub decay_progress: f32,
    pub full_matrix_active: bool,
    pub melt_t: f32,
    pub glitch_phase: f32,
    pub accent: Color32,
    pub is_light: bool,
    pub ppp: f32,
}

impl Default for MascotPaintParams {
    fn default() -> Self {
        Self {
            squash_x: 1.0,
            squash_y: 1.0,
            celestial_offset: vec2(-0.27, -0.20),
            eye_expression: EyeExpression::Normal,
            gaze: Vec2::ZERO,
            dizzy_angle: 0.0,
            partial_decay_active: false,
            decay_progress: 0.35,
            full_matrix_active: false,
            melt_t: 0.0,
            glitch_phase: 0.0,
            accent: Color32::from_rgb(122, 168, 255),
            is_light: false,
            ppp: 1.0,
        }
    }
}

/// Auto-selects high-contrast direct vector eye ink for each of the 9 base cloud forms.
#[inline]
pub const fn eye_ink_for_form(form: MascotBaseForm) -> Color32 {
    match form {
        // Light cloud bodies -> deep high-contrast charcoal / navy / espresso ink
        MascotBaseForm::BasicMorning => Color32::from_rgb(48, 30, 18),
        MascotBaseForm::BasicNoon => Color32::from_rgb(18, 42, 82),
        MascotBaseForm::BasicEvening => Color32::from_rgb(52, 26, 44),
        MascotBaseForm::Fluffy => Color32::from_rgb(36, 30, 34),
        MascotBaseForm::QuicksandGlow => Color32::from_rgb(54, 34, 16),
        MascotBaseForm::Frosted => Color32::from_rgb(20, 44, 72),
        // Dark cloud bodies -> luminous pale cream / cyan / ice-white ink
        MascotBaseForm::BasicNight => Color32::from_rgb(255, 240, 196),
        MascotBaseForm::SpiritCore => Color32::from_rgb(218, 248, 255),
        MascotBaseForm::Titanium => Color32::from_rgb(242, 248, 255),
    }
}

/// Renders one mascot form using the 3-Layer Sprite Renderer at `center` with logical `size` (width/height).
pub fn paint_mascot_3layer(
    ctx: &Context,
    painter: &Painter,
    center: Pos2,
    size: f32,
    form: MascotBaseForm,
    params: &MascotPaintParams,
    tint_alpha: f32,
) {
    if !size.is_finite() || size <= 2.0 {
        return;
    }
    let sx = params.squash_x.clamp(0.55, 1.55);
    let sy = params.squash_y.clamp(0.55, 1.55);
    let alpha = tint_alpha.clamp(0.0, 1.0);
    if alpha <= 0.01 {
        return;
    }

    let body_w = size * sx;
    let body_h = size * sy;
    let body_rect = Rect::from_center_size(center, vec2(body_w, body_h));

    // Layer 0 — Separated Floating Celestial Orb (Basic forms ONLY; isolated from all code effects).
    if let Some(orb_id) = form.celestial_sprite_id() {
        let orb_tex = sprite_texture_id(ctx, orb_id);
        let orb_size = size * 0.50;
        let orb_center = center + vec2(params.celestial_offset.x * size, params.celestial_offset.y * size);
        let orb_rect = Rect::from_center_size(orb_center, vec2(orb_size, orb_size));
        let orb_tint = if alpha >= 0.99 {
            Color32::WHITE
        } else {
            unorm_tint(Color32::WHITE, alpha)
        };
        paint_sprite_quad(painter, orb_tex, orb_rect, orb_tint);
    }

    // Compute Layer 2 face center early so `FullMatrix` can carve a clean eye window.
    let melt_t = if params.melt_t.is_finite() {
        params.melt_t.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let droop_y = melt_eye_droop_px(melt_t, body_h);
    let gaze_px = vec2(
        params.gaze.x.clamp(-1.0, 1.0) * size * 0.055,
        params.gaze.y.clamp(-1.0, 1.0) * size * 0.035,
    );
    let face_center = pos2(
        body_rect.left() + body_w * 0.5 + gaze_px.x,
        body_rect.top() + body_h * SPRITE_FACE_CENTER_V + gaze_px.y + droop_y,
    );

    // Layer 1 — Eyeless 3D Cloud Body (`Mesh::with_texture` or active code effect).
    let body_sprite_id = form.sprite_id();
    let body_tex = sprite_texture_id(ctx, body_sprite_id);
    let body_tint = if alpha >= 0.99 {
        Color32::WHITE
    } else {
        unorm_tint(Color32::WHITE, alpha)
    };

    if params.full_matrix_active {
        let high_res = size >= 72.0;
        paint_full_matrix_sprite(
            painter,
            body_sprite_id,
            body_rect,
            high_res,
            params.accent,
            params.is_light,
            params.ppp,
            face_center,
            vec2(body_w * 0.21, body_h * 0.11),
        );
    } else if melt_t > 0.001 {
        let mesh = build_melt_mesh(body_tex, body_rect, melt_t, body_tint);
        painter.add(Shape::mesh(mesh));
    } else if params.partial_decay_active {
        paint_partial_decay_sprite(
            painter,
            body_tex,
            body_rect,
            params.decay_progress,
            params.glitch_phase,
            params.accent,
        );
    } else {
        paint_sprite_quad(painter, body_tex, body_rect, body_tint);
    }

    // Layer 2 — Direct Curved Vector Eyes (strictly ZERO dark visor/screen container).
    let eye_col = if alpha >= 0.99 {
        eye_ink_for_form(form)
    } else {
        unorm_tint(eye_ink_for_form(form), alpha)
    };
    paint_direct_curved_eyes(
        painter,
        face_center,
        size,
        sx,
        sy,
        melt_t,
        params,
        eye_col,
    );
}

/// Renders directional `ShatterSwap` between two 3-layer sprites.
/// Layer 0 celestial orb remains isolated from shattering.
#[allow(clippy::too_many_arguments)]
pub fn paint_shatter_swap_3layer(
    ctx: &Context,
    painter: &Painter,
    center: Pos2,
    size: f32,
    outgoing: MascotBaseForm,
    incoming: MascotBaseForm,
    progress: f32,
    dir: f32,
    params: &MascotPaintParams,
) {
    if !size.is_finite() || size <= 2.0 {
        return;
    }
    let t = if progress.is_finite() {
        progress.clamp(0.0, 1.0)
    } else {
        1.0
    };
    let sx = params.squash_x.clamp(0.55, 1.55);
    let sy = params.squash_y.clamp(0.55, 1.55);

    // Layer 0 — Isolated celestial orb crossfade (never shattered).
    let orb_size = size * 0.50;
    let orb_center = center + vec2(params.celestial_offset.x * size, params.celestial_offset.y * size);
    let orb_rect = Rect::from_center_size(orb_center, vec2(orb_size, orb_size));
    if let Some(out_orb) = outgoing.celestial_sprite_id() {
        let out_a = (1.0 - t * 1.4).clamp(0.0, 1.0);
        if out_a > 0.02 {
            let tex = sprite_texture_id(ctx, out_orb);
            paint_sprite_quad(painter, tex, orb_rect, unorm_tint(Color32::WHITE, out_a));
        }
    }
    if let Some(in_orb) = incoming.celestial_sprite_id() {
        let in_a = ((t - 0.15) / 0.85).clamp(0.0, 1.0);
        if in_a > 0.02 {
            let tex = sprite_texture_id(ctx, in_orb);
            paint_sprite_quad(painter, tex, orb_rect, unorm_tint(Color32::WHITE, in_a));
        }
    }

    // Layer 1 — Textured UV glitch slices + UV shard sub-quads.
    let out_tex = sprite_texture_id(ctx, outgoing.sprite_id());
    let in_tex = sprite_texture_id(ctx, incoming.sprite_id());
    paint_shatter_swap_sprites(
        painter,
        out_tex,
        in_tex,
        center,
        size,
        sx,
        sy,
        t,
        dir,
        params.accent,
    );

    // Layer 2 — Incoming form's direct curved eyes appear cleanly as it lands.
    if t > 0.35 {
        let eye_alpha = ((t - 0.35) / 0.45).clamp(0.0, 1.0);
        let body_w = size * sx;
        let body_h = size * sy;
        let body_rect = Rect::from_center_size(center, vec2(body_w, body_h));
        let gaze_px = vec2(
            params.gaze.x.clamp(-1.0, 1.0) * size * 0.055,
            params.gaze.y.clamp(-1.0, 1.0) * size * 0.035,
        );
        let face_center = pos2(
            body_rect.left() + body_w * 0.5 + gaze_px.x,
            body_rect.top() + body_h * SPRITE_FACE_CENTER_V + gaze_px.y,
        );
        paint_direct_curved_eyes(
            painter,
            face_center,
            size,
            sx,
            sy,
            0.0,
            params,
            unorm_tint(eye_ink_for_form(incoming), eye_alpha),
        );
    }
}

/// Paints Layer 2 direct curved vector eyes onto the cloud front face (zero visor box).
#[allow(clippy::too_many_arguments)]
fn paint_direct_curved_eyes(
    painter: &Painter,
    face_center: Pos2,
    size: f32,
    sx: f32,
    sy: f32,
    melt_t: f32,
    params: &MascotPaintParams,
    eye_col: Color32,
) {
    let half_span = size * SPRITE_EYE_HALF_SPAN_U * sx;
    let left_pos = pos2(face_center.x - half_span, face_center.y);
    let right_pos = pos2(face_center.x + half_span, face_center.y);

    let stroke_w = (size * 0.044).clamp(1.6, 5.4);
    let cap_r = stroke_w * 0.5;

    let draw_pill = |pos: Pos2, droop_factor: f32| {
        let pill_w = (size * 0.052).clamp(2.0, 6.4);
        let pill_h = (size * 0.128 * sy * (1.0 - 0.52 * droop_factor)).clamp(2.2, 16.0);
        let rect = Rect::from_center_size(pos, vec2(pill_w, pill_h));
        let r = (pill_w * 0.5).round().clamp(1.0, 255.0) as u8;
        painter.rect_filled(rect, egui::CornerRadius::same(r), eye_col);
    };

    // Soft smooth curved arc (`bend > 0` = downward `︶`, `bend < 0` = upward `◠`).
    let draw_arc = |pos: Pos2, hw: f32, bend: f32| {
        let segs = 12usize;
        let mut pts = Vec::with_capacity(segs + 1);
        for i in 0..=segs {
            let s = (i as f32 / segs as f32) * 2.0 - 1.0; // -1..1
            let x = pos.x + s * hw;
            let y = pos.y + (1.0 - s * s) * bend - bend * 0.35;
            pts.push(pos2(x, y));
        }
        let first = pts[0];
        let last = pts[segs];
        painter.add(Shape::line(pts, Stroke::new(stroke_w, eye_col)));
        // Rounded stroke caps for silky vector curves at every DPI.
        painter.circle_filled(first, cap_r, eye_col);
        painter.circle_filled(last, cap_r, eye_col);
    };

    let arc_hw = (size * 0.068 * sx).clamp(2.6, 9.5);
    let arc_bend = (size * 0.044 * sy).clamp(1.8, 6.4);

    match params.eye_expression {
        EyeExpression::Sleepy => {
            // `︶ ︶` soft downward arcs (even heavier/droopier when melting).
            let heavy = 1.0 + 0.28 * melt_t;
            draw_arc(left_pos, arc_hw, arc_bend * heavy);
            draw_arc(right_pos, arc_hw, arc_bend * heavy);
        }
        EyeExpression::Normal => {
            if melt_t > 0.38 {
                // Soften into drowsy/heavy downward arcs as the body sags.
                let heavy = 0.72 + 0.48 * ((melt_t - 0.38) / 0.62).clamp(0.0, 1.0);
                draw_arc(left_pos, arc_hw, arc_bend * heavy);
                draw_arc(right_pos, arc_hw, arc_bend * heavy);
            } else {
                // `| |` crisp rounded vertical pills with subtle melt droop.
                draw_pill(left_pos, melt_t);
                draw_pill(right_pos, melt_t);
            }
        }
        EyeExpression::Happy { .. } => {
            // `◠ ◠` upward arcs.
            draw_arc(left_pos, arc_hw, -arc_bend);
            draw_arc(right_pos, arc_hw, -arc_bend);
        }
        EyeExpression::Wink { .. } => {
            // `| <` left vertical pill + right curved chevron.
            draw_pill(left_pos, melt_t * 0.4);
            let hw = (size * 0.058 * sx).clamp(2.4, 8.2);
            let hh = (size * 0.050 * sy).clamp(2.0, 7.2);
            let p0 = right_pos + vec2(hw, -hh);
            let p1 = right_pos + vec2(-hw * 0.68, 0.0);
            let p2 = right_pos + vec2(hw, hh);
            painter.add(Shape::line(vec![p0, p1, p2], Stroke::new(stroke_w, eye_col)));
            painter.circle_filled(p0, cap_r, eye_col);
            painter.circle_filled(p1, cap_r, eye_col);
            painter.circle_filled(p2, cap_r, eye_col);
        }
        EyeExpression::Dizzy { .. } => {
            // `@ @` clean opposing spirals.
            let max_r = (size * 0.072).clamp(3.0, 10.2);
            let spiral_stroke = Stroke::new((stroke_w * 0.72).max(1.1), eye_col);
            for (idx, pos) in [left_pos, right_pos].into_iter().enumerate() {
                let spin = if idx == 0 {
                    params.dizzy_angle
                } else {
                    -params.dizzy_angle
                };
                let steps = 20usize;
                let mut pts = Vec::with_capacity(steps);
                for k in 0..steps {
                    let frac = k as f32 / (steps - 1) as f32;
                    let theta = spin + frac * TAU * 1.9;
                    let rr = max_r * (0.12 + 0.88 * frac);
                    pts.push(pos + vec2(theta.cos() * rr, theta.sin() * rr));
                }
                painter.add(Shape::line(pts, spiral_stroke));
            }
        }
    }
}
