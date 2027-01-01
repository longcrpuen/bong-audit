//! Overlay renderer for Bông's living cloud mascot.
//!
//! Renders strictly onto `M3eLayer::Mascot` with tight cloud-sized click hitboxes
//! that never intercept Playbar buttons, seekbar drags, top-bar drags, or window
//! controls. Preserves strict 0 Hz idle repainting when paused and settled.

use egui::{Color32, Context, Pos2, Rect, Sense, pos2, vec2};

use crate::ui::m3e::layers::M3eLayer;
use crate::ui::m3e::motion::frame_animation_dt;
use crate::ui::state::MascotSlots;

use super::forms::{MascotPaintParams, paint_mascot_form, paint_shatter_swap};
use super::motion::MascotMotion;
use super::sdf;
use super::state::{MascotEngine, MascotFrameContext, MascotLifecycle};

/// Resolved theme tokens used when painting the floating mascot overlay.
#[derive(Debug, Clone, Copy)]
pub struct MascotRenderTheme {
    pub accent: Color32,
    pub is_light: bool,
}

impl MascotRenderTheme {
    pub fn from_m3e(palette: &crate::ui::m3e::color::M3ePalette, is_dark: bool) -> Self {
        Self {
            accent: palette.primary,
            is_light: !is_dark,
        }
    }

    pub fn from_classic(theme: &crate::ui::classic::theme::BongTheme) -> Self {
        Self {
            accent: theme.primary,
            is_light: theme.is_light,
        }
    }
}

/// Steps and paints the mascot overlay onto `M3eLayer::Mascot`.
///
/// Returns `true` only when the mascot still needs another animation frame; returns
/// `false` immediately with zero painter calls when disabled, hidden, or settled.
pub fn render_mascot_overlay(
    ctx: &Context,
    mascot: &mut MascotEngine,
    slots: MascotSlots,
    theme: MascotRenderTheme,
    is_playing: bool,
    window_hidden: bool,
    track_progress: f32,
) -> bool {
    if !mascot.settings.enabled || window_hidden {
        return false;
    }

    let dt = frame_animation_dt(ctx);
    let (pointer_pos, now_secs, is_dragging) = ctx.input(|i| {
        (
            i.pointer.hover_pos(),
            i.time,
            i.pointer.is_decidedly_dragging(),
        )
    });
    let hour = bong::db::local_now().hour;
    let ppp = ctx.pixels_per_point().max(1.0);
    let screen_rect = ctx.screen_rect();
    let dock_scale = mascot.settings.dock_scale.clamp(0.75, 1.35);

    let (bmin, bmax) = sdf::cloud_bounds_normalized();
    let aspect_h = ((bmax.y - bmin.y) * 0.5).max(0.5);

    let top_left_target = if mascot.settings.dock_slot.includes_top_left() {
        slots.top_left_rect.filter(|r| r.width() > 8.0 && r.height() > 8.0)
    } else {
        None
    };
    let above_bar_target = if mascot.settings.dock_slot.includes_above_playbar() {
        slots.above_player_rect.filter(|r| r.width() > 24.0 && r.height() > 16.0)
    } else {
        None
    };

    let primary_anchor = above_bar_target
        .map(|slot| {
            let w = (40.0 * dock_scale).clamp(28.0, 54.0);
            let half_w = w * 0.5;
            let half_h = half_w * aspect_h;
            (
                pos2(slot.center().x, slot.bottom() - half_h - 1.0),
                w,
            )
        })
        .or_else(|| {
            top_left_target.map(|slot| {
                let w = (34.0 * dock_scale).clamp(26.0, 46.0);
                (slot.center(), w)
            })
        })
        .unwrap_or_else(|| {
            let w = (40.0 * dock_scale).clamp(28.0, 54.0);
            (pos2(screen_rect.right() - 80.0, screen_rect.bottom() - 100.0), w)
        });

    let pointer_offset = pointer_pos.map(|pos| {
        let delta = pos - primary_anchor.0;
        vec2(
            (delta.x / 180.0).clamp(-1.0, 1.0),
            (delta.y / 140.0).clamp(-1.0, 1.0),
        )
    });

    let needs_repaint = mascot.step(MascotFrameContext {
        is_playing,
        window_hidden,
        track_progress,
        pointer_offset,
        dt,
    });

    let painter = M3eLayer::Mascot.painter(ctx).with_clip_rect(screen_rect);
    let paint_params = MascotPaintParams {
        squash_x: mascot.motion.squash_x.value,
        squash_y: mascot.motion.squash_y.value,
        phase: mascot.motion.bob_phase,
        eye_expression: mascot.eye_expression,
        blink_openness: mascot.blink_openness(),
        gaze: mascot.motion.gaze,
        dizzy_angle: mascot.motion.dizzy_angle,
        decay_progress: mascot.decay_progress,
        hour,
        accent: theme.accent,
        is_light: theme.is_light,
        ppp,
    };

    let bob_y = if is_playing {
        mascot.motion.bob_phase.sin() * 2.2
    } else {
        0.0
    };
    let hop_y = mascot.motion.hop_y.value;

    if let MascotLifecycle::IntroHop { progress } = mascot.lifecycle {
        let (pos, diameter) = MascotMotion::eval_intro_pose(
            progress,
            screen_rect.center(),
            primary_anchor.0,
            primary_anchor.1,
        );
        paint_mascot_form(&painter, pos, diameter * 0.5, mascot.active_form, &paint_params);
        return needs_repaint;
    }

    let patrol_t = (mascot.motion.patrol_norm + 1.0) * 0.5;
    let mut draw_slot = |tag: u8, center: Pos2, width: f32, slot: Rect| {
        let radius = width * 0.5;
        let half_h = radius * aspect_h;
        match mascot.lifecycle {
            MascotLifecycle::ShatterSwap {
                progress,
                outgoing,
                incoming,
                dir,
            } => {
                paint_shatter_swap(
                    &painter,
                    center,
                    radius,
                    outgoing,
                    incoming,
                    progress,
                    dir,
                    &paint_params,
                );
            }
            _ => {
                paint_mascot_form(&painter, center, radius, mascot.active_form, &paint_params);
            }
        }

        let hit_rect = Rect::from_center_size(
            center,
            vec2(width + 4.0, half_h * 2.0 + 2.0),
        )
        .intersect(slot)
        .intersect(screen_rect);

        if hit_rect.width() > 6.0 && hit_rect.height() > 6.0 {
            let area_id = crate::ui::m3e::layers::mascot_hit_id(tag);
            M3eLayer::Mascot
                .area_with(area_id)
                .fixed_pos(hit_rect.min)
                .default_size(hit_rect.size())
                .movable(false)
                .fade_in(false)
                .constrain(false)
                .show(ctx, |ui| {
                    ui.set_min_size(hit_rect.size());
                    ui.set_max_size(hit_rect.size());
                    let (rect, resp) = ui.allocate_exact_size(hit_rect.size(), Sense::click());
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if resp.clicked() && !is_dragging {
                        mascot.on_clicked(now_secs);
                        ui.ctx().request_repaint();
                    }
                    let _ = rect;
                });
        }
    };

    if let Some(slot) = top_left_target {
        let w = (34.0 * dock_scale).clamp(26.0, 46.0);
        let center = pos2(slot.center().x, slot.center().y + bob_y * 0.55 + hop_y * 0.4);
        draw_slot(0, center, w, slot);
    }

    if let Some(slot) = above_bar_target {
        let w = (40.0 * dock_scale).clamp(28.0, 54.0);
        let half_w = w * 0.5;
        let half_h = half_w * aspect_h;
        let min_x = (slot.left() + half_w + 6.0).min(slot.center().x);
        let max_x = (slot.right() - half_w - 6.0).max(slot.center().x);
        let cx = min_x + (max_x - min_x) * patrol_t;
        let cy = slot.bottom() - half_h - 1.0 + bob_y + hop_y;
        draw_slot(1, pos2(cx, cy), w, slot);
    }

    needs_repaint
}
