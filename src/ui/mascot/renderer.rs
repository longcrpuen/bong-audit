//! Overlay renderer for Bông Pet's 3-layer living cloud mascot.
//!
//! Renders strictly onto `M3eLayer::Mascot` with tight cloud-sized click hitboxes
//! (`mascot_hit_id(0/1)` with explicit `.default_size(...)`) that never intercept
//! Playbar buttons, seekbar drags, top-bar drags, or window controls.
//!
//! Preserves strict 0 Hz idle repainting when perched and settled, defaults to the
//! `(B) Bông` top-left badge on 100% of tabs including Vibe, and hops smoothly away
//! from the Playbar whenever the Queue Sheet opens or intersects the Playbar slot.

use egui::{Color32, Context, Pos2, Rect, Sense, pos2, vec2};

use crate::ui::m3e::layers::M3eLayer;
use crate::ui::m3e::motion::frame_animation_dt;

use super::forms::{
    MascotPaintParams, SPRITE_CLOUD_BOTTOM_V, paint_mascot_3layer, paint_shatter_swap_3layer,
};
use super::motion::MascotMotion;
use super::state::{
    MascotAnchorKind, MascotAnchors, MascotEngine, MascotFrameContext, MascotLifecycle,
};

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

/// Computes `(perch_center, sprite_size)` for a specific shell anchor.
pub fn resolve_anchor_pose(
    anchor: MascotAnchorKind,
    anchors: &MascotAnchors,
    screen_rect: Rect,
    dock_scale: f32,
) -> (Pos2, f32) {
    let scale = dock_scale.clamp(0.75, 1.35);
    let perch_size = (54.0 * scale).clamp(40.0, 68.0);
    let compact_size = (46.0 * scale).clamp(36.0, 58.0);
    let bottom_offset = (SPRITE_CLOUD_BOTTOM_V - 0.5) * perch_size;

    let clamp_to_screen = |p: Pos2, sz: f32| -> Pos2 {
        let half = sz * 0.45;
        pos2(
            p.x.clamp(screen_rect.left() + half, (screen_rect.right() - half).max(screen_rect.left() + half)),
            p.y.clamp(screen_rect.top() + half * 0.6, (screen_rect.bottom() - half).max(screen_rect.top() + half)),
        )
    };

    match anchor {
        MascotAnchorKind::TopLeftBadge => {
            if let Some(slot) = anchors.top_left_badge.filter(|r| r.width() >= 12.0 && r.height() >= 12.0) {
                // Visually center the cloud body (v in 0.27..0.83 -> midpoint 0.55) inside the top bar slot.
                let center = pos2(slot.center().x, slot.center().y - perch_size * 0.04);
                (clamp_to_screen(center, perch_size), perch_size)
            } else {
                let fallback = pos2(screen_rect.left() + 132.0, screen_rect.top() + 26.0);
                (clamp_to_screen(fallback, perch_size), perch_size)
            }
        }
        MascotAnchorKind::Playbar => {
            if let Some(slot) = anchors.above_playbar.filter(|r| r.width() >= 24.0 && r.height() >= 12.0) {
                // Perch flush on the Playbar rim with bottom cloud edge aligned to `slot.bottom()`.
                let center = pos2(slot.center().x, slot.bottom() - bottom_offset + 1.0);
                (clamp_to_screen(center, perch_size), perch_size)
            } else {
                resolve_anchor_pose(MascotAnchorKind::TopLeftBadge, anchors, screen_rect, scale)
            }
        }
        MascotAnchorKind::SearchBar => {
            if let Some(slot) = anchors.search_bar.filter(|r| r.width() >= 40.0 && r.height() >= 20.0) {
                let center = pos2(slot.right() - compact_size * 0.42, slot.center().y - compact_size * 0.04);
                (clamp_to_screen(center, compact_size), compact_size)
            } else {
                resolve_anchor_pose(MascotAnchorKind::TopLeftBadge, anchors, screen_rect, scale)
            }
        }
        MascotAnchorKind::VibePlayerCard => {
            if let Some(card) = anchors.vibe_player_card.filter(|r| r.width() >= 80.0 && r.height() >= 60.0) {
                let center = pos2(
                    card.right() - perch_size * 0.72,
                    card.top() - bottom_offset + 6.0,
                );
                (clamp_to_screen(center, perch_size), perch_size)
            } else {
                resolve_anchor_pose(MascotAnchorKind::TopLeftBadge, anchors, screen_rect, scale)
            }
        }
    }
}

/// Steps and paints the 3-layer mascot overlay onto `M3eLayer::Mascot`.
///
/// Returns `true` ONLY while a short transient animation or unsettled spring is active;
/// returns `false` immediately when disabled, hidden, or settled (**0 Hz idle GPU**).
pub fn render_mascot_overlay(
    ctx: &Context,
    mascot: &mut MascotEngine,
    anchors: MascotAnchors,
    theme: MascotRenderTheme,
    is_playing: bool,
    window_hidden: bool,
) -> bool {
    mascot.last_anchors = anchors;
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

    // Sync active anchor with live shell anchors & Queue Sheet exclusion before stepping.
    mascot.sync_anchors(&anchors);

    let (active_pose_center, active_pose_size) =
        resolve_anchor_pose(mascot.active_anchor, &anchors, screen_rect, dock_scale);

    let reference_pos = mascot.last_perch_pos.unwrap_or(active_pose_center);
    let pointer_offset = pointer_pos.map(|pos| {
        let delta = pos - reference_pos;
        vec2(
            (delta.x / 180.0).clamp(-1.0, 1.0),
            (delta.y / 140.0).clamp(-1.0, 1.0),
        )
    });

    let needs_repaint = mascot.step(MascotFrameContext {
        is_playing,
        window_hidden,
        pointer_offset,
        hour,
        dt,
    });

    let painter = M3eLayer::Mascot.painter(ctx).with_clip_rect(screen_rect);
    let paint_params = MascotPaintParams {
        squash_x: mascot.motion.squash_x.value,
        squash_y: mascot.motion.squash_y.value,
        celestial_offset: vec2(
            mascot.motion.celestial_x.value,
            mascot.motion.celestial_y.value,
        ),
        eye_expression: mascot.eye_expression,
        gaze: mascot.motion.gaze,
        dizzy_angle: mascot.motion.dizzy_angle,
        partial_decay_active: mascot.settings.partial_decay_active,
        decay_progress: mascot.decay_progress,
        full_matrix_active: mascot.settings.full_matrix_active,
        melt_t: mascot.melt_t,
        glitch_phase: mascot.motion.glitch_phase,
        accent: theme.accent,
        is_light: theme.is_light,
        ppp,
    };

    let hop_y = mascot.motion.hop_y.value;

    // 1) Intro hop: center-screen (~88px) -> TopLeft `(B) Bông` badge (~54px), works on Vibe too.
    if let MascotLifecycle::IntroHop { progress } = mascot.lifecycle {
        let (badge_center, badge_size) =
            resolve_anchor_pose(MascotAnchorKind::TopLeftBadge, &anchors, screen_rect, dock_scale);
        let (pos, size) = MascotMotion::eval_intro_pose(
            progress,
            screen_rect.center(),
            badge_center,
            badge_size,
        );
        mascot.last_perch_pos = Some(pos);
        paint_mascot_3layer(
            ctx,
            &painter,
            pos,
            size,
            mascot.active_base_form,
            &paint_params,
            1.0,
        );
        return needs_repaint;
    }

    // 2) Context-aware parabolic hop (with optional Ekko afterimage ghosts).
    if let MascotLifecycle::AnchorHop {
        progress,
        from,
        to_anchor,
        ekko_dash,
    } = mascot.lifecycle
    {
        let (to_center, to_size) = resolve_anchor_pose(to_anchor, &anchors, screen_rect, dock_scale);
        let pos = MascotMotion::eval_hop_arc(progress, from, to_center) + vec2(0.0, hop_y * 0.25);
        mascot.last_perch_pos = Some(pos);

        if ekko_dash {
            for (lag, alpha) in [(0.14_f32, 0.16_f32), (0.07_f32, 0.28_f32)] {
                let ghost_t = (progress - lag).clamp(0.0, 1.0);
                if ghost_t > 0.01 {
                    let ghost_pos = MascotMotion::eval_hop_arc(ghost_t, from, to_center);
                    paint_mascot_3layer(
                        ctx,
                        &painter,
                        ghost_pos,
                        to_size,
                        mascot.active_base_form,
                        &paint_params,
                        alpha,
                    );
                }
            }
        }

        paint_mascot_3layer(
            ctx,
            &painter,
            pos,
            to_size,
            mascot.active_base_form,
            &paint_params,
            1.0,
        );
        return needs_repaint;
    }

    // 3) Perched (or ShatterSwap at perch).
    let center = pos2(active_pose_center.x, active_pose_center.y + hop_y);
    mascot.last_perch_pos = Some(active_pose_center);

    match mascot.lifecycle {
        MascotLifecycle::ShatterSwap {
            progress,
            outgoing,
            incoming,
            dir,
        } => {
            paint_shatter_swap_3layer(
                ctx,
                &painter,
                center,
                active_pose_size,
                outgoing,
                incoming,
                progress,
                dir,
                &paint_params,
            );
        }
        _ => {
            paint_mascot_3layer(
                ctx,
                &painter,
                center,
                active_pose_size,
                mascot.active_base_form,
                &paint_params,
                1.0,
            );
        }
    }

    // Tight cloud-sized click hitbox using `mascot_hit_id(0/1)` with explicit `.default_size(...)`.
    let hit_tag: u8 = if mascot.active_anchor == MascotAnchorKind::Playbar {
        1
    } else {
        0
    };
    let hit_center = pos2(center.x, center.y + active_pose_size * 0.05);
    let hit_rect = Rect::from_center_size(
        hit_center,
        vec2(active_pose_size * 0.86, active_pose_size * 0.64),
    )
    .intersect(screen_rect);

    if hit_rect.width() > 6.0 && hit_rect.height() > 6.0 {
        let area_id = crate::ui::m3e::layers::mascot_hit_id(hit_tag);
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
                let (_rect, resp) = ui.allocate_exact_size(hit_rect.size(), Sense::click());
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if resp.clicked() && !is_dragging {
                    mascot.on_clicked(now_secs);
                    ui.ctx().request_repaint();
                }
            });
    }

    needs_repaint
}
