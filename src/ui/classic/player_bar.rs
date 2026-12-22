use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bong::audio::AudioState;
use bong::models::RepeatMode;
use egui::epaint::{Mesh, PathShape, Tessellator};
use egui::{
    Align, Color32, CornerRadius, CursorIcon, Frame, Id, Layout, Margin, Order, Pos2, Rect,
    RichText, Sense, Stroke, UiBuilder, Vec2, pos2, vec2,
};

use crate::ui::artwork::ArtworkCache;
use crate::ui::classic::icons::{self, HeartAction, VolumeIconLevel};
use crate::ui::classic::preset::{
    BarLayout, ClassicPreset, PlayButtonStyle, ProgressPlacement, TimeAt, paint_frosted_glass,
};
use crate::ui::classic::theme::{BongTheme, TEXT_LIGHT, ThemePreset, lerp_premul, np_chrome_t};
use crate::ui::classic::widgets::{
    download_menu_item, frame_download_status, paint_artwork_thumb, paint_progress_pill,
    reveal_menu_label,
};
use crate::ui::color::{anim_bool_timed, unorm_black, unorm_ink, unorm_tint, unorm_white};
use crate::ui::seek_wheel::SeekWheel;
use crate::ui::state::{
    DownloadMenuAction, MascotSlots, PlayerBarActions, SeekLatchState, TrackDownloadStatus,
    format_duration_ms,
};
use crate::ui::volume_wheel::VolumeWheel;

pub const PLAYER_BAR_HEIGHT: f32 = 72.0;
pub const DISC_ANGLE_KEY: &str = "bong_clarity_disc_angle";
pub const DISC_SLIDE_ANIM_KEY: &str = "bong_clarity_disc_sliding";
pub const SEEK_LATCH_TIMEOUT: Duration = Duration::from_millis(1500);
pub const VOLUME_MUTE_THRESHOLD: f32 = 0.005;
const SEEK_HIT_HEIGHT: f32 = 12.0;
const BAR_MENU_MEMORY_KEY: &str = "bong_player_bar_more_menu_open";

pub fn volume_icon_level(volume: f32) -> VolumeIconLevel {
    if volume <= VOLUME_MUTE_THRESHOLD {
        VolumeIconLevel::Muted
    } else if volume <= 0.5 {
        VolumeIconLevel::Low
    } else {
        VolumeIconLevel::High
    }
}

pub fn paint_slim_slider(
    ui: &mut egui::Ui,
    id: Id,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    width: f32,
    theme: &BongTheme,
) -> egui::Response {
    let (rect, _) = ui.allocate_exact_size(vec2(width, 22.0), Sense::hover());
    let mut resp = ui.interact(rect, id, Sense::click_and_drag());

    let thumb_r = 6.0_f32;
    let track_left = rect.left() + thumb_r;
    let track_right = (rect.right() - thumb_r).max(track_left + 1.0);
    let track_w = track_right - track_left;
    let cy = rect.center().y;

    let min = *range.start();
    let max = *range.end();
    let span = (max - min).max(f32::EPSILON);

    let active = resp.dragged() || resp.is_pointer_button_down_on();
    let hovered = resp.hovered() || active;
    if hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    if active || resp.clicked() {
        if let Some(pos) = resp
            .interact_pointer_pos()
            .or_else(|| ui.input(|i| i.pointer.interact_pos()))
        {
            let frac = ((pos.x - track_left) / track_w).clamp(0.0, 1.0);
            let new_val = (min + frac * span).clamp(min, max);
            if (*value - new_val).abs() > f32::EPSILON {
                *value = new_val;
                resp.mark_changed();
            }
        }
    }

    let frac = ((*value - min) / span).clamp(0.0, 1.0);
    let thumb_x = track_left + track_w * frac;

    let painter = ui.painter();
    let track_rect = Rect::from_min_max(pos2(track_left, cy - 2.0), pos2(track_right, cy + 2.0));
    painter.rect_filled(
        track_rect,
        CornerRadius::same(2),
        theme.surface_container_highest,
    );

    if thumb_x > track_left + 0.5 {
        let active_rect = Rect::from_min_max(pos2(track_left, cy - 2.0), pos2(thumb_x, cy + 2.0));
        painter.rect_filled(active_rect, CornerRadius::same(2), theme.primary);
    }

    let draw_r = if hovered { 7.0 } else { 6.0 };
    painter.circle_filled(pos2(thumb_x, cy), draw_r, theme.primary);

    resp
}

pub fn compute_floating_bar_rect(screen: Rect, classic: &ClassicPreset) -> Rect {
    let mx = classic.bar_margin[0];
    let my = classic.bar_margin[1];
    let bar_h = classic.bar_height;
    let avail_w = (screen.width() - mx * 2.0).max(280.0);
    let pill_w = classic.bar_max_px.map_or(avail_w, |m| avail_w.min(m));
    let left = (screen.center().x - pill_w * 0.5).max(screen.left() + mx);
    let bottom = (screen.bottom() - my).max(screen.top() + bar_h);
    Rect::from_min_size(pos2(left, bottom - bar_h), vec2(pill_w, bar_h))
}

/// Computes seek hover tooltip pill bounds positioned cleanly above `track_rect` and `avoid_rect`
/// so it never collides with `ProgressPlacement::AboveTransport` elapsed/total time text.
pub fn seek_tooltip_rect(
    screen: Rect,
    track_rect: Rect,
    avoid_rect: Option<Rect>,
    pointer_x: f32,
    pill_size: egui::Vec2,
) -> Rect {
    let tip_x = pointer_x.clamp(
        screen.left() + pill_size.x * 0.5 + 4.0,
        (screen.right() - pill_size.x * 0.5 - 4.0).max(screen.left()),
    );
    let anchor_top = avoid_rect.map_or(track_rect.top(), |r| track_rect.top().min(r.top()));
    let tip_y = (anchor_top - pill_size.y * 0.5 - 6.0)
        .max(screen.top() + pill_size.y * 0.5 + 2.0);
    Rect::from_center_size(pos2(tip_x, tip_y), pill_size)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn step_seek_interaction(
    ui: &mut egui::Ui,
    seek_id: Id,
    hit_rect: Rect,
    avoid_rect: Option<Rect>,
    left: f32,
    right: f32,
    has_track: bool,
    state: &AudioState,
    latch: &mut SeekLatchState,
    theme: &BongTheme,
    now: Instant,
    seek_wheel: Option<&mut SeekWheel>,
    include_total_tip: bool,
    calc_track_rect: impl FnOnce(f32) -> (Rect, CornerRadius),
) -> (u64, Option<u64>, Option<u64>, Rect) {
    if !has_track {
        latch.seek_drag_ms = None;
        latch.wheel_target_ms = None;
        latch.pending_seek = None;
        latch.pending_seek_gen = 0;
    }

    if let Some((target_ms, latched_at)) = latch.pending_seek {
        let timed_out = now.saturating_duration_since(latched_at) >= SEEK_LATCH_TIMEOUT;
        let mixer_confirmed = !state.is_buffering
            && state.generation_id >= latch.pending_seek_gen
            && (state.confirmed_generation_id >= latch.pending_seek_gen
                || (state.confirmed_generation_id == 0
                    && state.position_ms.abs_diff(target_ms) <= 1_000))
            && state.position_ms.abs_diff(target_ms) <= 2_500;
        if timed_out || mixer_confirmed {
            latch.pending_seek = None;
            latch.pending_seek_gen = 0;
        }
    }

    let duration_ms = state.duration_ms.max(1);
    let display_ms = if !has_track {
        0
    } else {
        latch
            .seek_drag_ms
            .or(latch.wheel_target_ms)
            .or_else(|| latch.pending_seek.map(|(ms, _)| ms))
            .unwrap_or(state.position_ms)
            .min(duration_ms)
    };

    let seek_resp = ui.interact(
        hit_rect,
        seek_id,
        if has_track {
            Sense::click_and_drag()
        } else {
            Sense::hover()
        },
    );
    if let Some(sw) = seek_wheel {
        sw.hover(&seek_resp);
    }
    let pointer_held = has_track && (seek_resp.is_pointer_button_down_on() || seek_resp.dragged());
    let hovered_or_down = has_track && (seek_resp.hovered() || pointer_held);
    if hovered_or_down {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let mut active_ms = display_ms;
    let mut committed: Option<u64> = None;
    let mut preview_out: Option<u64> = None;

    if has_track {
        if pointer_held {
            latch.wheel_target_ms = None;
            let preview_ms = if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                let frac = ((pos.x - left) / (right - left)).clamp(0.0, 1.0);
                ((duration_ms as f64) * f64::from(frac)).round() as u64
            } else {
                display_ms
            };
            latch.seek_drag_ms = Some(preview_ms);
            active_ms = preview_ms;
            preview_out = Some(preview_ms);
        } else if let Some(held_ms) = latch.seek_drag_ms.take() {
            latch.pending_seek = Some((held_ms, now));
            latch.pending_seek_gen = state.generation_id.saturating_add(1);
            active_ms = held_ms;
            committed = Some(held_ms);
        } else if seek_resp.clicked() {
            let target_ms = if let Some(pos) = seek_resp.interact_pointer_pos() {
                let frac = ((pos.x - left) / (right - left)).clamp(0.0, 1.0);
                ((duration_ms as f64) * f64::from(frac)).round() as u64
            } else {
                display_ms
            };
            latch.pending_seek = Some((target_ms, now));
            latch.pending_seek_gen = state.generation_id.saturating_add(1);
            active_ms = target_ms;
            committed = Some(target_ms);
        }
    }

    let progress = if has_track {
        (active_ms as f32 / duration_ms as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let thumb_x = left + (right - left) * progress;

    let hover_t = anim_bool_timed(
        ui.ctx(),
        seek_id.with("hover_t"),
        hovered_or_down,
        theme.scaled_anim_secs(0.12),
    );
    let (track_rect, track_rounding) = calc_track_rect(hover_t);

    let active_color = unorm_tint(theme.progress_color(), theme.classic.progress_alpha);

    let painter = ui.painter();
    painter.rect_filled(
        track_rect,
        track_rounding,
        if theme.is_light {
            unorm_black(0.14)
        } else if theme.classic.progress_color.is_some() {
            unorm_white(theme.classic.progress_track_alpha)
        } else {
            theme.surface_container_highest
        },
    );

    if has_track && thumb_x > left + 0.5 {
        let active_rect = Rect::from_min_max(
            pos2(left, track_rect.top()),
            pos2(thumb_x, track_rect.bottom()),
        );
        painter.rect_filled(active_rect, track_rounding, active_color);
    }

    let show_knob =
        has_track && theme.classic.progress_thumb && (theme.seek_knob_always || hover_t > 0.02);
    if show_knob {
        let k = if theme.seek_knob_always { 1.0 } else { hover_t };
        let knob_r = theme.classic.progress_thumb_px * k;
        let knob_y = track_rect.center().y;
        let knob_x = if theme.classic.player_bar_floating {
            thumb_x
        } else {
            thumb_x.clamp(left + knob_r, (right - knob_r).max(left))
        };
        let knob = pos2(knob_x, knob_y);
        // Fluent WinUI 3 thumb ring + inner accent dot (`ytm-rs` `shell.rs:2037`).
        if let Some(ring) = theme.classic.progress_thumb_color {
            if theme.is_light {
                painter.circle_filled(knob, knob_r, Color32::WHITE);
                painter.circle_stroke(knob, knob_r + 0.5, Stroke::new(1.0_f32, unorm_black(0.15)));
            } else {
                painter.circle_filled(knob, knob_r, ring);
            }
            if theme.classic.progress_thumb_dot_frac > 0.0 {
                painter.circle_filled(
                    knob,
                    knob_r * theme.classic.progress_thumb_dot_frac,
                    theme.primary,
                );
            }
        } else {
            painter.circle_filled(knob, knob_r, active_color);
        }
    }

    if hovered_or_down {
        if let Some(hx) = ui
            .input(|i| i.pointer.hover_pos().or(i.pointer.interact_pos()))
            .map(|p| p.x.clamp(left, right))
        {
            let frac = ((hx - left) / (right - left)).clamp(0.0, 1.0);
            let hover_ms = ((duration_ms as f64) * f64::from(frac)).round() as u64;
            let tip_text = if include_total_tip {
                format!(
                    "{} / {}",
                    format_duration_ms(hover_ms),
                    format_duration_ms(duration_ms)
                )
            } else {
                format_duration_ms(hover_ms)
            };
            let tip_layer = egui::LayerId::new(egui::Order::Tooltip, Id::new("bong_seek_hover_tip"));
            let tip_painter = ui.ctx().layer_painter(tip_layer);
            let font = theme.semibold(11.5);
            let galley = tip_painter.layout_no_wrap(tip_text, font, theme.on_surface);
            let pill_size = galley.size() + vec2(10.0, 4.0);
            let screen = ui.ctx().screen_rect();
            let pill_rect = seek_tooltip_rect(screen, track_rect, avoid_rect, hx, pill_size);
            tip_painter.rect_filled(
                pill_rect,
                CornerRadius::same(6),
                theme.surface_container_highest,
            );
            tip_painter.galley(
                pill_rect.center() - galley.size() * 0.5,
                galley,
                theme.on_surface,
            );
        }
    }

    (active_ms, committed, preview_out, hit_rect)
}

#[cfg(test)]
pub fn step_top_edge_seek_bar(
    ui: &mut egui::Ui,
    bar_rect: Rect,
    has_track: bool,
    state: &AudioState,
    latch: &mut SeekLatchState,
    theme: &BongTheme,
    now: Instant,
) -> (u64, Option<u64>, Option<u64>, Rect) {
    step_top_edge_seek_bar_ex(ui, bar_rect, has_track, state, latch, theme, now, None)
}

#[allow(clippy::too_many_arguments)]
fn step_top_edge_seek_bar_ex(
    ui: &mut egui::Ui,
    bar_rect: Rect,
    has_track: bool,
    state: &AudioState,
    latch: &mut SeekLatchState,
    theme: &BongTheme,
    now: Instant,
    seek_wheel: Option<&mut SeekWheel>,
) -> (u64, Option<u64>, Option<u64>, Rect) {
    let left = bar_rect.left();
    let right = bar_rect.right().max(left + 1.0);
    let at_bottom = theme.classic.progress_placement == ProgressPlacement::BottomEdge;
    let hit_rect = if at_bottom {
        Rect::from_min_max(
            pos2(left, (bar_rect.bottom() - SEEK_HIT_HEIGHT).max(bar_rect.top())),
            pos2(right, bar_rect.bottom()),
        )
    } else {
        Rect::from_min_max(
            pos2(left, bar_rect.top()),
            pos2(right, (bar_rect.top() + SEEK_HIT_HEIGHT).min(bar_rect.bottom())),
        )
    };
    let seek_id = ui.make_persistent_id("bong_top_edge_seekbar");
    step_seek_interaction(
        ui,
        seek_id,
        hit_rect,
        // Whole bar: a bottom-edge track sits under the transport time readout.
        Some(bar_rect),
        left,
        right,
        has_track,
        state,
        latch,
        theme,
        now,
        seek_wheel,
        false,
        |hover_t| {
            let idle_h = theme.classic.progress_px.max(2.0);
            let hover_h = (idle_h + 2.0).max(5.0);
            let track_h = idle_h + (hover_h - idle_h) * hover_t;
            let track_rounding = if idle_h >= 6.0 || theme.classic.player_bar_floating {
                CornerRadius::same((track_h * 0.5).round() as u8)
            } else {
                CornerRadius::ZERO
            };
            let track_rect = if at_bottom {
                Rect::from_min_max(
                    pos2(left, (bar_rect.bottom() - track_h).max(bar_rect.top())),
                    pos2(right, bar_rect.bottom()),
                )
            } else {
                Rect::from_min_max(
                    pos2(left, bar_rect.top()),
                    pos2(right, bar_rect.top() + track_h),
                )
            };
            (track_rect, track_rounding)
        },
    )
}

#[allow(clippy::too_many_arguments)]
fn step_inline_pill_seek_bar(
    ui: &mut egui::Ui,
    slot_rect: Rect,
    avoid_rect: Option<Rect>,
    has_track: bool,
    state: &AudioState,
    latch: &mut SeekLatchState,
    theme: &BongTheme,
    now: Instant,
    seek_wheel: Option<&mut SeekWheel>,
) -> (u64, Option<u64>, Option<u64>) {
    let left = slot_rect.left();
    let right = slot_rect.right().max(left + 1.0);
    let cy = slot_rect.center().y;
    let hit_rect = Rect::from_min_max(
        pos2(left, cy - SEEK_HIT_HEIGHT * 0.5),
        pos2(right, cy + SEEK_HIT_HEIGHT * 0.5),
    );
    let seek_id = ui.make_persistent_id("bong_inline_pill_seekbar");
    let (ms, commit, preview, _) = step_seek_interaction(
        ui,
        seek_id,
        hit_rect,
        avoid_rect,
        left,
        right,
        has_track,
        state,
        latch,
        theme,
        now,
        seek_wheel,
        false,
        |hover_t| {
            let idle_h = theme.classic.progress_px.max(4.0);
            let hover_h = (idle_h + 1.5).max(6.0);
            let track_h = idle_h + (hover_h - idle_h) * hover_t;
            let track_rect = Rect::from_min_max(
                pos2(left, cy - track_h * 0.5),
                pos2(right, cy + track_h * 0.5),
            );
            let rounding = CornerRadius::same((track_h * 0.5).ceil() as u8);
            (track_rect, rounding)
        },
    );
    (ms, commit, preview)
}

pub fn inline_center_stack(bar_w: f32, center_rect: Rect, frac: f32) -> (Rect, Rect) {
    let seek_w = (bar_w * frac).clamp(140.0, 260.0).min(center_rect.width());
    let left = center_rect.center().x - seek_w * 0.5;
    let time_rect = Rect::from_min_size(pos2(left, center_rect.top() + 3.0), vec2(seek_w, 14.0));
    let seek_slot = Rect::from_min_size(pos2(left, time_rect.bottom()), vec2(seek_w, 12.0));
    (time_rect, seek_slot)
}

/// Strictly honors `bar_border`, `bar_border_alpha`, and `bar_np_no_edge`: returns `(col, suppressed)`.
pub fn bar_edge(theme: &BongTheme, now_playing_open: bool) -> (Color32, bool) {
    if let Some(a) = theme.classic.bar_border_alpha {
        let col = unorm_ink(theme.is_light, a);
        let suppressed = a <= 0.0 || (theme.classic.bar_np_no_edge && now_playing_open);
        (col, suppressed)
    } else {
        let col = unorm_ink(theme.is_light, 0.06);
        let suppressed =
            !theme.classic.bar_border || (theme.classic.bar_np_no_edge && now_playing_open);
        (col, suppressed)
    }
}

/// Edge color for `theme`, `TRANSPARENT` when suppressed (so it can be lerped as a fade).
fn bar_edge_color(theme: &BongTheme, now_playing_open: bool) -> Color32 {
    let (edge_col, no_edge) = bar_edge(theme, now_playing_open);
    let draw_light_edge = theme.is_light
        && theme.classic.bar_border_alpha.is_none_or(|a| a > 0.0)
        && !(theme.classic.bar_np_no_edge && now_playing_open);
    if no_edge && !draw_light_edge {
        Color32::TRANSPARENT
    } else if theme.is_light {
        unorm_black(theme.classic.bar_border_alpha.unwrap_or(0.08))
    } else {
        edge_col
    }
}

pub fn player_bar_fill(theme: &BongTheme, np_t: f32) -> Color32 {
    if theme.preset == ThemePreset::LinuxRice {
        return theme.panel_fill(theme.surface_container_low);
    }
    if theme.is_light {
        let light_base = if theme.classic.player_bar_floating {
            Color32::WHITE
        } else {
            Color32::from_rgb(0xF6, 0xF4, 0xF8)
        };
        let a = if !theme.glass_on || theme.classic.bar_alpha >= 0.99 {
            1.0
        } else {
            theme.classic.bar_light_alpha.unwrap_or(0.95)
        };
        return unorm_tint(light_base, a);
    }
    let bar_color = theme.classic.bar_color.filter(|_| !theme.is_light);
    if !theme.glass_on && theme.classic.bar_alpha > 0.0 {
        return bar_color.unwrap_or(theme.surface_container);
    }
    let base = bar_color.unwrap_or(Color32::BLACK);
    let eff_alpha = match theme.classic.bar_np_alpha {
        Some(np_alpha) => {
            let t = np_t.clamp(0.0, 1.0);
            (theme.classic.bar_alpha + (np_alpha - theme.classic.bar_alpha) * t).clamp(0.0, 1.0)
        }
        None => theme.classic.bar_alpha.clamp(0.0, 1.0),
    };
    let final_alpha = if eff_alpha <= 1.0 / 255.0 {
        0.0
    } else if theme.classic.bar_np_alpha.is_some() {
        eff_alpha
    } else {
        (eff_alpha - (25.0 / 255.0) * np_t.clamp(0.0, 1.0)).clamp(0.0, 1.0)
    };
    unorm_tint(base, final_alpha)
}

#[derive(Clone, PartialEq, Eq)]
struct BarShadowCacheKey {
    min_x: u32,
    min_y: u32,
    max_x: u32,
    max_y: u32,
    rounding: CornerRadius,
    dy_bits: u32,
    blur_bits: u32,
    alpha_bits: u32,
    is_light: bool,
    ppp_bits: u32,
}

#[derive(Clone)]
struct CachedBarShadow {
    key: BarShadowCacheKey,
    mesh: Arc<Mesh>,
}

fn cached_player_bar_shadow_mesh(
    ctx: &egui::Context,
    bar_rect: Rect,
    bar_rounding: CornerRadius,
    [dy, blur, alpha]: [f32; 3],
    is_light: bool,
) -> Arc<Mesh> {
    let ppp = ctx.pixels_per_point().max(0.5);
    let key = BarShadowCacheKey {
        min_x: bar_rect.min.x.to_bits(),
        min_y: bar_rect.min.y.to_bits(),
        max_x: bar_rect.max.x.to_bits(),
        max_y: bar_rect.max.y.to_bits(),
        rounding: bar_rounding,
        dy_bits: dy.to_bits(),
        blur_bits: blur.to_bits(),
        alpha_bits: alpha.to_bits(),
        is_light,
        ppp_bits: ppp.to_bits(),
    };
    let cache_id = Id::new("bong_player_bar_shadow_cache");
    if let Some(hit) = ctx.data(|d| {
        d.get_temp::<CachedBarShadow>(cache_id)
            .filter(|c| c.key == key)
            .map(|c| Arc::clone(&c.mesh))
    }) {
        return hit;
    }

    let k = if is_light { 0.75 } else { 1.0 };
    let mut mesh = Mesh::default();
    let mut tess = Tessellator::new(
        ppp,
        ctx.tessellation_options(|o| *o),
        [1, 1],
        Vec::new(),
    );
    for (f, a) in [(1.0_f32, 0.55_f32), (0.45, 0.45)] {
        let shape = egui::epaint::Shadow {
            offset: [0, (dy * f).round() as i8],
            blur: (blur * f).round().min(255.0) as u8,
            spread: 0,
            color: unorm_black(alpha * a * k),
        }
        .as_shape(bar_rect, bar_rounding);
        tess.tessellate_rect(&shape, &mut mesh);
    }
    let arc = Arc::new(mesh);
    ctx.data_mut(|d| {
        d.insert_temp(
            cache_id,
            CachedBarShadow {
                key,
                mesh: Arc::clone(&arc),
            },
        );
    });
    arc
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub fn render_player_bar(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    state: &AudioState,
    liked_ids: &HashSet<u64>,
    artwork: &mut ArtworkCache,
    queue_drawer_open: bool,
    now_playing_open: bool,
    rail_width: f32,
    mascot_slots: &mut MascotSlots,
    latch: &mut SeekLatchState,
) -> PlayerBarActions {
    render_player_bar_ex(
        ui,
        theme,
        state,
        liked_ids,
        artwork,
        queue_drawer_open,
        now_playing_open,
        rail_width,
        mascot_slots,
        latch,
        None,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn render_player_bar_ex(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    state: &AudioState,
    liked_ids: &HashSet<u64>,
    artwork: &mut ArtworkCache,
    queue_drawer_open: bool,
    now_playing_open: bool,
    rail_width: f32,
    mascot_slots: &mut MascotSlots,
    latch: &mut SeekLatchState,
    mut seek_wheel: Option<&mut SeekWheel>,
    mut volume_wheel: Option<&mut VolumeWheel>,
) -> PlayerBarActions {
    let mut actions = PlayerBarActions::default();

    let cur_track_id = state.active_track.as_ref().map(|t| t.id);
    if cur_track_id != latch.last_seek_track_id {
        latch.last_seek_track_id = cur_track_id;
        latch.clear();
    }

    let screen = ui.ctx().screen_rect();
    let (bar_rect, bar_rounding) = if theme.classic.player_bar_floating {
        let r = compute_floating_bar_rect(screen, &theme.classic);
        ui.expand_to_include_rect(r);
        ui.set_clip_rect(r.expand(24.0));
        (r, CornerRadius::same(theme.classic.bar_radius))
    } else {
        let panel_top = ui.max_rect().top();
        let bar_h = ui
            .max_rect()
            .height()
            .max(theme.player_bar_reserve_height().min(PLAYER_BAR_HEIGHT));
        let full_rect = Rect::from_min_max(
            pos2(screen.left(), panel_top),
            pos2(screen.right(), panel_top + bar_h),
        );
        ui.set_min_width(screen.width());
        ui.expand_to_include_rect(full_rect);
        (full_rect, CornerRadius::ZERO)
    };

    let np_t = ui.ctx().animate_bool_with_time(
        Id::new("now-playing-overlay"),
        now_playing_open,
        theme.scaled_anim_secs(super::now_playing::NOW_PLAYING_ANIM_SECS),
    );
    // Light Mode: blend the whole bar to its Dark palette as Now Playing opens (no hard flip).
    let chrome_t = np_chrome_t(theme.is_light, np_t);
    let src_light = theme.is_light;
    let src = theme;
    let dark = src.dark_for_now_playing();
    let eff = src.lerp_to_dark(chrome_t);
    let theme = &eff;
    if theme.classic.player_bar_floating {
        let shadow_spec = theme.classic.bar_shadow.unwrap_or([0.0, 24.0, 0.45]);
        let cached = cached_player_bar_shadow_mesh(
            ui.ctx(),
            bar_rect,
            bar_rounding,
            shadow_spec,
            theme.is_light,
        );
        ui.painter().add(egui::Shape::Mesh(cached));
    }
    if theme.glass_on && (!src_light || chrome_t > 0.0) {
        if let Some(glass) = theme.classic.bar_glass {
            let glass_op = if theme.classic.bar_np_alpha.is_some() {
                1.0 - 0.35 * np_t.clamp(0.0, 1.0)
            } else {
                1.0
            } * if src_light { chrome_t } else { 1.0 };
            paint_frosted_glass(
                ui.painter(),
                bar_rect,
                f32::from(bar_rounding.nw),
                glass,
                glass_op,
            );
        }
    }
    let fill = if src_light {
        lerp_premul(
            player_bar_fill(src, np_t),
            player_bar_fill(&dark, np_t),
            chrome_t,
        )
    } else {
        player_bar_fill(theme, np_t)
    };
    ui.painter().rect_filled(bar_rect, bar_rounding, fill);
    let edge = if src_light {
        lerp_premul(
            bar_edge_color(src, now_playing_open),
            bar_edge_color(&dark, now_playing_open),
            chrome_t,
        )
    } else {
        bar_edge_color(theme, now_playing_open)
    };
    if edge != Color32::TRANSPARENT {
        let stroke_col = edge;
        if theme.classic.player_bar_floating {
            ui.painter().rect_stroke(
                bar_rect,
                bar_rounding,
                Stroke::new(1.0_f32, stroke_col),
                egui::StrokeKind::Inside,
            );
        } else {
            ui.painter().line_segment(
                [bar_rect.left_top(), bar_rect.right_top()],
                Stroke::new(1.0_f32, stroke_col),
            );
        }
    }

    let has_track = state.active_track.is_some();
    let now = Instant::now();
    let uses_edge_seek = theme.classic.progress_placement != ProgressPlacement::AboveTransport;
    let display_ms = if uses_edge_seek {
        let inset = theme.classic.progress_inset.max(if theme.classic.player_bar_floating {
            f32::from(theme.classic.bar_radius).min(bar_rect.height() * 0.5)
        } else {
            0.0
        });
        let max_inset = ((bar_rect.width() - 80.0) * 0.5).max(0.0);
        let clamped_inset = inset.min(max_inset);
        let seek_bar_bounds = Rect::from_min_max(
            pos2(bar_rect.left() + clamped_inset, bar_rect.top()),
            pos2(bar_rect.right() - clamped_inset, bar_rect.bottom()),
        );
        let (ms, seek_commit, seek_preview, _) = step_top_edge_seek_bar_ex(
            ui,
            seek_bar_bounds,
            has_track,
            state,
            latch,
            theme,
            now,
            seek_wheel.as_deref_mut(),
        );
        actions.seek_commit_ms = seek_commit;
        actions.seek_preview_ms = seek_preview;
        ms
    } else {
        0
    };

    let body_click_rect = match theme.classic.progress_placement {
        ProgressPlacement::BottomEdge => Rect::from_min_max(
            bar_rect.min,
            pos2(
                bar_rect.right(),
                (bar_rect.bottom() - SEEK_HIT_HEIGHT).max(bar_rect.top()),
            ),
        ),
        ProgressPlacement::TopEdge => Rect::from_min_max(
            pos2(
                bar_rect.left(),
                (bar_rect.top() + SEEK_HIT_HEIGHT).min(bar_rect.bottom()),
            ),
            bar_rect.max,
        ),
        ProgressPlacement::AboveTransport => bar_rect,
    };
    let bg_toggle_resp = ui.interact(
        body_click_rect,
        ui.make_persistent_id("player_bar_body_bg_toggle"),
        Sense::click(),
    );

    let row_rect = if let Some([px, py]) = theme.classic.bar_pad {
        Rect::from_min_max(
            pos2(bar_rect.left() + px, bar_rect.top() + py),
            pos2(bar_rect.right() - px, bar_rect.bottom()),
        )
    } else {
        let top_pad = if theme.classic.progress_placement == ProgressPlacement::TopEdge {
            theme.classic.progress_px.max(5.0)
        } else {
            2.0
        };
        let bot_pad = if theme.classic.progress_placement == ProgressPlacement::BottomEdge {
            theme.classic.progress_px.max(5.0)
        } else {
            2.0
        };
        let pad_x = if theme.classic.player_bar_floating && theme.classic.bar_radius >= 30 {
            26.0
        } else {
            22.0
        };
        Rect::from_min_max(
            pos2(bar_rect.left() + pad_x, bar_rect.top() + top_pad),
            pos2(bar_rect.right() - pad_x, bar_rect.bottom() - bot_pad),
        )
    };
    let row_w = row_rect.width().max(320.0);
    let dot_floor = bar_rect.bottom()
        - 5.0
        - if theme.classic.progress_placement == ProgressPlacement::BottomEdge {
            theme.classic.progress_px
        } else {
            0.0
        };
    let show_right_time = theme.classic.time_at != TimeAt::UnderTransport;

    match theme.classic.bar_layout {
        BarLayout::Standard => {
            let center_w = if let Some(g) = theme.classic.transport_gap {
                (34.0
                    + 38.0
                    + 46.0 * theme.classic.play_scale
                    + 38.0
                    + 34.0
                    + 64.0 * g
                    + 16.0)
                    .min(row_w * 0.45)
            } else {
                220.0_f32.min((row_w * 0.34).max(214.0))
            };
            let right_reserve = if theme.classic.controls.volume_on_hover
                && theme.classic.time_at == TimeAt::UnderTransport
            {
                128.0
            } else {
                220.0
            };
            let center_left = (bar_rect.center().x - center_w * 0.5).clamp(
                row_rect.left() + 170.0,
                (row_rect.right() - center_w - right_reserve).max(row_rect.left()),
            );
            let center_rect = Rect::from_min_max(
                pos2(center_left, row_rect.top()),
                pos2(center_left + center_w, row_rect.bottom()),
            );
            let left_rect = Rect::from_min_max(
                row_rect.min,
                pos2(
                    (center_rect.left() - 16.0).max(row_rect.left() + 80.0),
                    row_rect.bottom(),
                ),
            );
            let right_rect = Rect::from_min_max(
                pos2(
                    (center_rect.right() + 16.0).min(row_rect.right() - 80.0),
                    row_rect.top(),
                ),
                row_rect.max,
            );
            render_track_info_zone(
                ui,
                theme,
                state,
                liked_ids,
                artwork,
                left_rect,
                now_playing_open,
                false,
                false,
                volume_wheel.as_deref_mut(),
                &mut actions,
            );
            render_transport_zone(
                ui,
                theme,
                state,
                has_track,
                display_ms,
                dot_floor,
                center_rect,
                &mut actions,
            );
            render_right_controls_zone(
                ui,
                theme,
                state,
                has_track,
                display_ms,
                show_right_time,
                bar_rect.top(),
                dot_floor,
                right_rect,
                queue_drawer_open,
                now_playing_open,
                volume_wheel.as_deref_mut(),
                &mut actions,
            );
        }
        BarLayout::SongMiddle => {
            let transport_w = 220.0_f32.min((row_w * 0.30).max(214.0));
            let left_rect = Rect::from_min_max(
                row_rect.min,
                pos2((row_rect.left() + transport_w).min(row_rect.right()), row_rect.bottom()),
            );
            let mid_w = (row_w * 0.36).clamp(200.0, 380.0);
            let mid_left = (bar_rect.center().x - mid_w * 0.5).clamp(
                left_rect.right() + 12.0,
                (row_rect.right() - mid_w - 210.0).max(left_rect.right() + 12.0),
            );
            let center_rect = Rect::from_min_max(
                pos2(mid_left, row_rect.top()),
                pos2((mid_left + mid_w).min(row_rect.right() - 80.0), row_rect.bottom()),
            );
            let right_rect = Rect::from_min_max(
                pos2((center_rect.right() + 12.0).min(row_rect.right() - 80.0), row_rect.top()),
                row_rect.max,
            );
            render_transport_zone(
                ui,
                theme,
                state,
                has_track,
                display_ms,
                dot_floor,
                left_rect,
                &mut actions,
            );
            render_track_info_zone(
                ui,
                theme,
                state,
                liked_ids,
                artwork,
                center_rect,
                now_playing_open,
                true,
                false,
                volume_wheel.as_deref_mut(),
                &mut actions,
            );
            render_right_controls_zone(
                ui,
                theme,
                state,
                has_track,
                display_ms,
                show_right_time,
                bar_rect.top(),
                dot_floor,
                right_rect,
                queue_drawer_open,
                now_playing_open,
                volume_wheel.as_deref_mut(),
                &mut actions,
            );
        }
        BarLayout::SongLeft => {
            let center_w = (row_w * 0.42).clamp(240.0, 460.0);
            let center_left = (bar_rect.center().x - center_w * 0.5).clamp(
                row_rect.left() + 200.0,
                (row_rect.right() - center_w - 190.0).max(row_rect.left()),
            );
            let center_rect = Rect::from_min_max(
                pos2(center_left, row_rect.top()),
                pos2(center_left + center_w, row_rect.bottom()),
            );
            let left_rect = Rect::from_min_max(
                row_rect.min,
                pos2(
                    (center_rect.left() - 16.0).max(row_rect.left() + 100.0),
                    row_rect.bottom(),
                ),
            );
            let right_rect = Rect::from_min_max(
                pos2(
                    (center_rect.right() + 16.0).min(row_rect.right() - 80.0),
                    row_rect.top(),
                ),
                row_rect.max,
            );

            render_track_info_zone(
                ui,
                theme,
                state,
                liked_ids,
                artwork,
                left_rect,
                now_playing_open,
                false,
                true,
                volume_wheel.as_deref_mut(),
                &mut actions,
            );

            let (time_rect, seek_slot) = inline_center_stack(
                bar_rect.width(),
                center_rect,
                theme.classic.inline_progress_frac,
            );
            let (inline_ms, seek_commit, seek_preview) = step_inline_pill_seek_bar(
                ui,
                seek_slot,
                Some(time_rect),
                has_track,
                state,
                latch,
                theme,
                now,
                seek_wheel,
            );
            actions.seek_commit_ms = seek_commit;
            actions.seek_preview_ms = seek_preview;

            let cur_ms = if has_track { inline_ms } else { 0 };
            ui.painter().text(
                time_rect.center(),
                egui::Align2::CENTER_CENTER,
                format!(
                    "{} / {}",
                    format_duration_ms(cur_ms),
                    format_duration_ms(state.duration_ms)
                ),
                theme.regular(12.0),
                theme.byline_color(),
            );

            let transport_rect = Rect::from_min_max(
                pos2(center_rect.left(), seek_slot.bottom() + 2.0),
                center_rect.max,
            );
            render_transport_zone(
                ui,
                theme,
                state,
                has_track,
                inline_ms,
                dot_floor,
                transport_rect,
                &mut actions,
            );
            render_right_controls_zone(
                ui,
                theme,
                state,
                has_track,
                inline_ms,
                false,
                bar_rect.top(),
                dot_floor,
                right_rect,
                queue_drawer_open,
                now_playing_open,
                volume_wheel,
                &mut actions,
            );
        }
    }

    if bg_toggle_resp.clicked() {
        actions.toggle_now_playing = true;
    }

    mascot_slots.above_player_rect = Some(Rect::from_min_max(
        pos2(
            (bar_rect.left() + rail_width).min(bar_rect.right()),
            bar_rect.top() - 40.0,
        ),
        pos2(bar_rect.right(), bar_rect.top()),
    ));

    actions
}

const CLUSTER_BTN: f32 = 34.0;
const CLUSTER_GAP: f32 = 2.0;
const TEXT_GAP: f32 = 8.0;
const BADGE_W: f32 = 24.0;
const PILL_SLOT_W: f32 = 44.0;
/// `♡` + pill slot + `⋮` plus gaps: the widest the action cluster ever gets.
const CLUSTER_MAX_W: f32 = CLUSTER_BTN * 2.0 + PILL_SLOT_W + CLUSTER_GAP * 2.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum DlSlot {
    None,
    Badge,
    Pill,
}

struct ClusterRects {
    heart: Rect,
    download: Option<Rect>,
    more: Rect,
    text_max_x: f32,
}

/// Disjoint rects for `♡`, optional `✓`/`%`, `⋮`, left to right. `♡` never moves when the download
/// state changes (so a hold on it survives a state flip); text is clamped to `text_max_x`.
fn left_cluster_rects(
    text_left: f32,
    text_w: f32,
    right_edge: f32,
    mid_y: f32,
    dl: DlSlot,
) -> ClusterRects {
    let heart_left = (text_left + text_w + TEXT_GAP)
        .min(right_edge - CLUSTER_MAX_W)
        .max(text_left + TEXT_GAP);
    let top = mid_y - CLUSTER_BTN * 0.5;
    let btn = |x: f32, w: f32| Rect::from_min_size(pos2(x, top), vec2(w, CLUSTER_BTN));
    let heart = btn(heart_left, CLUSTER_BTN);
    let mut x = heart.right() + CLUSTER_GAP;
    let download = match dl {
        DlSlot::None => None,
        DlSlot::Badge => Some(btn(x, BADGE_W)),
        DlSlot::Pill => Some(btn(x, PILL_SLOT_W)),
    };
    if let Some(d) = download {
        x = d.right() + CLUSTER_GAP;
    }
    ClusterRects {
        heart,
        download,
        more: btn(x, CLUSTER_BTN),
        text_max_x: heart_left - TEXT_GAP,
    }
}

#[allow(clippy::too_many_arguments)]
fn render_track_info_zone(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    state: &AudioState,
    liked_ids: &HashSet<u64>,
    artwork: &mut ArtworkCache,
    zone_rect: Rect,
    now_playing_open: bool,
    song_middle: bool,
    large_art: bool,
    volume_wheel: Option<&mut VolumeWheel>,
    actions: &mut PlayerBarActions,
) {
    let mid_y = zone_rect.center().y;
    let art_dim = if let Some(px) = theme.classic.thumb_px {
        px.clamp(28.0, (zone_rect.height() - 4.0).max(28.0))
    } else if large_art {
        (zone_rect.height() - 12.0).clamp(44.0, 60.0)
    } else {
        (zone_rect.height() - 14.0).clamp(36.0, 44.0)
    };
    let art_corner = CornerRadius::same(if large_art {
        theme.classic.cover_radius
    } else if theme.classic.thumb_px.is_some() {
        theme.classic.thumb_radius
    } else {
        theme.classic.thumb_radius.max(5)
    });

    let actions_reserve = if state.active_track.is_some() {
        CLUSTER_MAX_W + TEXT_GAP
    } else {
        0.0
    };
    let left_pad = if song_middle {
        let (t, s) = match state.active_track.as_ref().or(state.loading_track.as_ref()) {
            Some(tr) => (tr.title.as_str(), tr.artist.as_str()),
            None => (
                theme.tr("Chưa phát bài nào", "Nothing playing"),
                theme.tr("Tìm kiếm để bắt đầu", "Search to start listening"),
            ),
        };
        let p = ui.painter();
        let tw = p
            .layout_no_wrap(
                t.to_owned(),
                theme.semibold(theme.classic.bar_title_px),
                theme.on_surface,
            )
            .size()
            .x
            .min(280.0);
        let sw = p
            .layout_no_wrap(
                s.to_owned(),
                theme.body_font(theme.classic.bar_byline_px),
                theme.on_surface,
            )
            .size()
            .x
            .min(280.0);
        let disc_gap = if theme.classic.disc_secs.is_some() {
            14.0 + art_dim * 0.46
        } else {
            12.0
        };
        let group = art_dim + disc_gap + tw.max(sw) + actions_reserve;
        ((zone_rect.width() - group) * 0.5).max(0.0)
    } else {
        0.0
    };
    let art_slot = Rect::from_min_size(
        pos2(zone_rect.left() + left_pad, mid_y - art_dim * 0.5),
        vec2(art_dim, art_dim),
    );
    let art_track = state
        .active_track
        .as_ref()
        .or(state.loading_track.as_ref());
    let mut art_rect = art_slot;
    let disc_peek = if theme.classic.disc_secs.is_some() {
        let disc_playing = state.is_playing && art_track.is_some();
        let slide_secs = if theme.classic.disc_slide_secs > 0.0 {
            theme.scaled_anim_secs(theme.classic.disc_slide_secs)
        } else {
            0.0
        };
        let raw_out = if slide_secs > 0.0 {
            ui.ctx().animate_bool_with_time(
                Id::new("bong_clarity_disc_out"),
                disc_playing,
                slide_secs,
            )
        } else if disc_playing {
            1.0
        } else {
            0.0
        };
        let target_out = if disc_playing { 1.0 } else { 0.0 };
        let sliding = slide_secs > 0.0 && (raw_out - target_out).abs() > 0.0005;
        ui.ctx()
            .data_mut(|d| d.insert_temp(Id::new(DISC_SLIDE_ANIM_KEY), sliding));
        let out = crate::ui::color::ease_in_out_cubic(raw_out);
        if art_track.is_some() && out > 0.001 {
            let r = art_dim * 0.46;
            let c = art_slot.center().lerp(art_slot.right_center(), out);
            let angle: f32 = ui
                .ctx()
                .data(|d| d.get_temp(Id::new(DISC_ANGLE_KEY)))
                .unwrap_or(0.0);
            paint_mini_disc(ui.painter(), c, r, art_dim, angle);
            let disc_rect = Rect::from_center_size(c, Vec2::splat(r * 2.0));
            if let Some(vw) = volume_wheel {
                if ui.is_enabled() && ui.rect_contains_pointer(disc_rect) {
                    vw.pointed(disc_rect, Some((c, r)));
                }
            }
        }
        art_dim * 0.46
    } else {
        ui.ctx()
            .data_mut(|d| d.insert_temp(Id::new(DISC_SLIDE_ANIM_KEY), false));
        0.0
    };
    ui.scope_builder(
        UiBuilder::new()
            .max_rect(art_slot)
            .layout(Layout::left_to_right(Align::Center)),
        |ui| {
            art_rect = paint_artwork_thumb(
                ui,
                artwork,
                art_track.and_then(|t| t.artwork_url.as_deref()),
                art_track.and_then(|t| t.title.chars().next()),
                vec2(art_dim, art_dim),
                art_corner,
                theme,
            );
        },
    );
    let art_resp = ui.interact(
        art_rect,
        ui.make_persistent_id("player_bar_cover_toggle"),
        Sense::click(),
    );
    if art_resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let cover_tip = if now_playing_open {
        theme.tr("Thu gọn Đang phát", "Collapse Now Playing")
    } else {
        theme.tr("Mở Đang phát", "Open Now Playing")
    };
    if art_resp.on_hover_text(cover_tip).clicked() {
        actions.toggle_now_playing = true;
    }

    let text_gap = if theme.classic.disc_secs.is_some() {
        14.0 + disc_peek
    } else {
        12.0
    };
    let text_left = (art_rect.right() + text_gap).min(zone_rect.right());
    let max_text_w = (zone_rect.right() - text_left - actions_reserve - left_pad).clamp(24.0, 280.0);

    let (title_text, title_color, sub_text, sub_font_sz, artist_target) =
        if let Some(ref track) = state.active_track {
            (
                track.title.as_str(),
                theme.on_surface,
                track.artist.as_str(),
                theme.classic.bar_byline_px,
                Some((track.artist.clone(), track.permalink_url.clone())),
            )
        } else if let Some(ref loading) = state.loading_track {
            (
                loading.title.as_str(),
                theme.on_surface,
                loading.artist.as_str(),
                theme.classic.bar_byline_px,
                Some((loading.artist.clone(), loading.permalink_url.clone())),
            )
        } else {
            (
                theme.tr("Chưa phát bài nào", "Nothing playing"),
                theme.on_surface_variant,
                theme.tr("Tìm kiếm để bắt đầu", "Search to start listening"),
                11.5_f32,
                None,
            )
        };

    let mut title_job = egui::text::LayoutJob::simple_singleline(
        title_text.to_owned(),
        theme.semibold(theme.classic.bar_title_px),
        title_color,
    );
    title_job.wrap = egui::text::TextWrapping {
        max_width: max_text_w,
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    let title_galley = ui.painter().layout_job(title_job);

    let artist_base = if state.active_track.is_some() || state.loading_track.is_some() {
        if let Some(a) = theme.classic.bar_byline_alpha {
            if theme.is_light {
                unorm_tint(theme.on_surface, a)
            } else {
                unorm_tint(theme.on_surface_variant, a)
            }
        } else {
            theme.byline_color()
        }
    } else {
        theme.on_surface_variant
    };
    let mut sub_job = egui::text::LayoutJob::simple_singleline(
        sub_text.to_owned(),
        theme.body_font(sub_font_sz),
        artist_base,
    );
    sub_job.wrap = egui::text::TextWrapping {
        max_width: max_text_w,
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    let sub_galley = ui.painter().layout_job(sub_job);

    let title_sz = title_galley.size();
    let sub_sz = sub_galley.size();
    let line_gap = 2.5_f32;
    let stack_h = title_sz.y + line_gap + sub_sz.y;
    let stack_w = title_sz.x.max(sub_sz.x).clamp(1.0, max_text_w);
    let stack_top = (mid_y - stack_h * 0.5).max(zone_rect.top() + 2.0);

    // Everything painted left of the heart is clipped to `text_max_x` so text never touches `♡`.
    let text_max_x = if state.active_track.is_some() {
        left_cluster_rects(
            text_left,
            stack_w,
            zone_rect.right() - left_pad,
            mid_y,
            DlSlot::None,
        )
        .text_max_x
    } else {
        zone_rect.right()
    };
    let text_painter = ui.painter().with_clip_rect(
        ui.clip_rect()
            .intersect(Rect::from_min_max(zone_rect.min, pos2(text_max_x, zone_rect.max.y))),
    );
    text_painter.galley(pos2(text_left, stack_top), title_galley, title_color);

    let sub_top = stack_top + title_sz.y + line_gap;
    if let Some((artist_name, permalink)) = artist_target {
        let artist_rect = Rect::from_min_size(
            pos2(text_left, sub_top),
            vec2(sub_sz.x.min(max_text_w).max(1.0), sub_sz.y.max(sub_font_sz + 2.0)),
        );
        let artist_resp = ui.interact(
            artist_rect,
            ui.make_persistent_id("player_bar_artist_link"),
            Sense::click(),
        );
        let artist_hovered = artist_resp.hovered();
        if artist_hovered {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        let artist_fg = if artist_hovered {
            theme.on_surface
        } else {
            artist_base
        };
        text_painter.galley(
            pos2(artist_rect.left(), artist_rect.center().y - sub_sz.y * 0.5),
            sub_galley,
            artist_fg,
        );
        if artist_hovered {
            let ul_y = (artist_rect.bottom() - 1.0).min(artist_rect.center().y + sub_font_sz * 0.55);
            ui.painter().line_segment(
                [pos2(artist_rect.left(), ul_y), pos2(artist_rect.right(), ul_y)],
                Stroke::new(1.0_f32, theme.on_surface.gamma_multiply(0.75)),
            );
        }
        if artist_resp.clicked() {
            actions.open_artist = Some((artist_name, permalink));
        }
    } else {
        text_painter.galley(pos2(text_left, sub_top), sub_galley, theme.on_surface_variant);
    }

    if let Some(ref track) = state.active_track {
        let liked = liked_ids.contains(&track.id);
        let bar_dl_status = frame_download_status(ui.ctx(), track.id);
        let dl_slot = match bar_dl_status {
            TrackDownloadStatus::NotDownloaded => DlSlot::None,
            TrackDownloadStatus::Downloaded => DlSlot::Badge,
            _ => DlSlot::Pill,
        };
        let cluster = left_cluster_rects(
            text_left,
            stack_w,
            zone_rect.right() - left_pad,
            mid_y,
            dl_slot,
        );
        let hover_pill = unorm_ink(theme.is_light, 0.09);
        let mut more_rect = Rect::NOTHING;

        let scoped = |r: Rect| {
            UiBuilder::new()
                .max_rect(r)
                .layout(Layout::left_to_right(Align::Center))
        };
        ui.scope_builder(scoped(cluster.heart), |ui| {
            {
                let (heart_act, _) = icons::borderless_heart_button(
                    ui,
                    ("player_bar_like", track.id),
                    liked,
                    vec2(34.0, 34.0),
                    19.5,
                    theme,
                );
                if matches!(heart_act, HeartAction::Like | HeartAction::Unlike) {
                    actions.toggle_like_track = Some(track.clone());
                }
            }
        });

        if let Some(dl_rect) = cluster.download {
            ui.scope_builder(scoped(dl_rect), |ui| {
                match bar_dl_status {
                    TrackDownloadStatus::NotDownloaded => {}
                    TrackDownloadStatus::Downloaded => {
                        let (rect, resp) =
                            ui.allocate_exact_size(vec2(24.0, 34.0), Sense::hover());
                        icons::paint_downloaded_badge_icon(
                            ui.painter(),
                            rect.center(),
                            15.0,
                            theme.primary,
                        );
                        resp.on_hover_text(theme.tr("Đã tải xuống", "Downloaded"));
                    }
                    TrackDownloadStatus::Queued | TrackDownloadStatus::Downloading { .. } => {
                        let progress = match bar_dl_status {
                            TrackDownloadStatus::Downloading { progress } => progress,
                            _ => 0.0,
                        };
                        let pct = (progress * 100.0).round() as u32;
                        let (slot, _) = ui.allocate_exact_size(vec2(44.0, 34.0), Sense::hover());
                        let rect = Rect::from_center_size(slot.center(), vec2(44.0, 20.0));
                        let resp = ui.interact(rect, Id::new(("player_bar_dl_pill", track.id)), Sense::click());
                        if resp.hovered() {
                            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                        }
                        paint_progress_pill(ui.painter(), rect, pct, theme);
                        if resp.clicked() {
                            actions.cancel_download = Some(track.id);
                        }
                        let dl_tip = match theme.lang {
                            crate::ui::i18n::AppLanguage::Vi => {
                                format!("Đang tải xuống ({pct}%) · bấm để hủy")
                            }
                            crate::ui::i18n::AppLanguage::En => {
                                format!("Downloading ({pct}%) · click to cancel")
                            }
                        };
                        resp.on_hover_text(dl_tip);
                    }
                }
            });
        }

        ui.scope_builder(scoped(cluster.more), |ui| {
            {
                let menu_id = Id::new(BAR_MENU_MEMORY_KEY);
                let menu_open = ui.ctx().data(|d| d.get_temp::<bool>(menu_id)).unwrap_or(false);
                let more_resp = icons::icon_only_button(
                    ui,
                    vec2(34.0, 34.0),
                    CornerRadius::same(17),
                    if menu_open { hover_pill } else { Color32::TRANSPARENT },
                    hover_pill,
                    Some(theme.tr("Tùy chọn bài hát", "Track options")),
                    |p, c, hovered| {
                        let fg = if hovered || menu_open {
                            theme.on_surface
                        } else {
                            theme.on_surface_variant
                        };
                        icons::paint_more_vert_icon(p, c, 19.5, fg);
                    },
                );
                more_rect = more_resp.rect;
                if more_resp.clicked() {
                    ui.ctx().data_mut(|d| d.insert_temp(menu_id, !menu_open));
                }
            }
        });

        let menu_id = Id::new(BAR_MENU_MEMORY_KEY);
        let is_open_now = ui.ctx().data(|d| d.get_temp::<bool>(menu_id)).unwrap_or(false);
        if is_open_now {
            let dl_status = frame_download_status(ui.ctx(), track.id);
            let (dl_label, dl_action) = download_menu_item(dl_status, theme.lang);
            let menu_w = 198.0_f32;
            let downloaded = matches!(dl_status, TrackDownloadStatus::Downloaded);
            let approx_h = if downloaded { 182.0_f32 } else { 148.0_f32 };
            let screen = ui.ctx().screen_rect();
            let x = more_rect
                .left()
                .clamp(screen.left() + 8.0, (screen.right() - menu_w - 8.0).max(screen.left() + 8.0));
            let y = (more_rect.top() - 6.0 - approx_h).max(screen.top() + 8.0);
            let mut close_menu = ui.input(|i| i.key_pressed(egui::Key::Escape));

            let area_resp = egui::Area::new(Id::new("bong_player_bar_more_menu_popup"))
                .order(Order::Tooltip)
                .fade_in(false)
                .default_size(vec2(menu_w, approx_h))
                .fixed_pos(pos2(x, y))
                .show(ui.ctx(), |ui| {
                    Frame::new()
                        .fill(theme.menu_fill())
                        .corner_radius(CornerRadius::same(theme.classic.menu_radius))
                        .stroke(theme.menu_stroke())
                        .shadow(if theme.is_light {
                            egui::epaint::Shadow {
                                offset: [0, 6],
                                blur: 18,
                                spread: 0,
                                color: unorm_black(0.14),
                            }
                        } else {
                            egui::epaint::Shadow::NONE
                        })
                        .inner_margin(Margin::same(6))
                        .show(ui, |ui| {
                            ui.set_width(menu_w - 12.0);
                            ui.spacing_mut().item_spacing.y = 2.0;
                            let mut items = vec![
                                theme.tr("Sao chép liên kết", "Copy link"),
                                theme.tr("Mở nghệ sĩ", "Go to artist"),
                                theme.tr("Mở trên SoundCloud", "Open on SoundCloud"),
                                dl_label,
                            ];
                            if downloaded {
                                items.push(reveal_menu_label(theme.lang));
                            }
                            for (idx, label) in items.iter().enumerate() {
                                let item_w = ui.available_width();
                                let (item_rect, item_resp) =
                                    ui.allocate_exact_size(vec2(item_w, 32.0), Sense::click());
                                let item_hov = item_resp.hovered();
                                if item_hov {
                                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                }
                                let mh = anim_bool_timed(
                                    ui.ctx(),
                                    item_resp.id.with("mh"),
                                    item_hov,
                                    theme.scaled_anim_secs(0.12),
                                );
                                if mh > 0.004 {
                                    ui.painter().rect_filled(
                                        item_rect,
                                        CornerRadius::same(8),
                                        unorm_ink(theme.is_light, theme.classic.menu_look.hover_alpha * mh),
                                    );
                                }
                                let slide = theme.classic.menu_look.item_slide * mh;
                                let fg = if idx == 3 && matches!(dl_action, DownloadMenuAction::Remove) {
                                    theme.error
                                } else {
                                    theme.on_surface
                                };
                                ui.painter().text(
                                    pos2(item_rect.left() + 10.0 + slide, item_rect.center().y),
                                    egui::Align2::LEFT_CENTER,
                                    *label,
                                    theme.medium(13.0),
                                    fg,
                                );
                                if item_resp.clicked() {
                                    match idx {
                                        0 => actions.copy_url = Some(track.permalink_url.clone()),
                                        1 => {
                                            actions.open_artist = Some((
                                                track.artist.clone(),
                                                track.permalink_url.clone(),
                                            ));
                                        }
                                        2 => {
                                            actions.open_external_url =
                                                Some(track.permalink_url.clone());
                                        }
                                        4 => actions.reveal_download = Some(track.id),
                                        _ => match dl_action {
                                            DownloadMenuAction::Download => {
                                                actions.download_track = Some(track.clone());
                                            }
                                            DownloadMenuAction::Cancel => {
                                                actions.cancel_download = Some(track.id);
                                            }
                                            DownloadMenuAction::Remove => {
                                                actions.remove_download = Some(track.id);
                                            }
                                            DownloadMenuAction::Reveal => {
                                                actions.reveal_download = Some(track.id);
                                            }
                                        },
                                    }
                                    close_menu = true;
                                }
                            }
                        });
                });

            let popup_rect = area_resp.response.rect;
            if !close_menu {
                let outside_press = ui.input(|i| {
                    let pressed = i.pointer.primary_pressed() || i.pointer.secondary_pressed();
                    pressed
                        && i.pointer.interact_pos().is_some_and(|p| {
                            !popup_rect.contains(p) && !more_rect.contains(p)
                        })
                });
                if outside_press {
                    close_menu = true;
                }
            }
            if close_menu {
                ui.ctx().data_mut(|d| d.insert_temp(menu_id, false));
            }
        }
    }
}

fn paint_mini_disc(painter: &egui::Painter, c: Pos2, r: f32, art_dim: f32, angle: f32) {
    painter.circle_filled(c, r, Color32::from_gray(18));
    for k in [0.82_f32, 0.64] {
        painter.circle_stroke(c, r * k, Stroke::new(0.75_f32, unorm_white(0.07)));
    }
    painter.circle_stroke(c, r, Stroke::new(1.0_f32, unorm_white(0.25)));
    painter.circle_filled(c, art_dim * 0.14, unorm_white(0.92));
    painter.circle_filled(c, 1.8, Color32::from_gray(18));
    let dot = c + vec2(angle.cos(), angle.sin()) * (art_dim * 0.28);
    painter.circle_filled(dot, 1.6, unorm_white(0.50));
}

fn scaled_control_icon_button(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    id_salt: &str,
    size: Vec2,
    hover_bg: Color32,
    tooltip: &str,
    paint_icon: impl FnOnce(&egui::Painter, Pos2, bool, f32),
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let hovered = resp.hovered();
    if hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let bh = anim_bool_timed(
        ui.ctx(),
        ui.make_persistent_id(id_salt).with("h"),
        hovered,
        theme.scaled_anim_secs(0.13),
    );
    if bh > 0.004 {
        ui.painter()
            .circle_filled(rect.center(), size.x.min(size.y) * 0.5, hover_bg.gamma_multiply(bh));
    }
    let scale = 1.0 + (theme.classic.controls.hover_scale - 1.0) * bh;
    paint_icon(ui.painter(), rect.center(), hovered, scale);
    resp.on_hover_text(tooltip)
}

#[allow(clippy::too_many_arguments)]
fn render_transport_zone(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    state: &AudioState,
    has_track: bool,
    display_ms: u64,
    dot_floor: f32,
    zone_rect: Rect,
    actions: &mut PlayerBarActions,
) {
    let hover_pill = unorm_ink(theme.is_light, 0.09);
    let active_fg = if theme.accent_controls || theme.classic.accent_toggles {
        theme.primary
    } else {
        theme.on_surface
    };
    let play_scale = theme.classic.play_scale;
    let play_dim = 46.0 * play_scale;
    let spacing_x = theme.classic.transport_gap.map_or(6.0, |g| 16.0 * g);
    let time_under = theme.classic.time_at == TimeAt::UnderTransport;
    let btn_cy = if time_under {
        zone_rect.center().y - 9.0
    } else {
        zone_rect.center().y
    };
    let buttons_rect = if time_under {
        Rect::from_min_max(
            pos2(zone_rect.left(), (btn_cy - play_dim * 0.5).max(zone_rect.top())),
            pos2(zone_rect.right(), (btn_cy + play_dim * 0.5).min(zone_rect.bottom())),
        )
    } else {
        zone_rect
    };

    ui.scope_builder(
        UiBuilder::new()
            .max_rect(buttons_rect)
            .layout(Layout::left_to_right(Align::Center)),
        |ui| {
            ui.spacing_mut().item_spacing.x = spacing_x;
            let controls_w = 34.0 + 38.0 + play_dim + 38.0 + 34.0 + 4.0 * spacing_x;
            let lead = if matches!(theme.classic.bar_layout, BarLayout::SongMiddle) {
                0.0
            } else {
                ((buttons_rect.width() - controls_w) * 0.5).max(0.0)
            };
            if lead > 0.0 {
                ui.add_space(lead);
            }

            let shuf_tip = if state.shuffle_enabled {
                theme.tr("Tắt phát ngẫu nhiên", "Disable shuffle")
            } else {
                theme.tr("Phát ngẫu nhiên", "Shuffle")
            };
            if scaled_control_icon_button(
                ui,
                theme,
                "bong_bar_shuffle_btn",
                vec2(34.0, 34.0),
                hover_pill,
                shuf_tip,
                |painter, center, hovered, scale| {
                    let fg = if state.shuffle_enabled {
                        active_fg
                    } else if hovered {
                        theme.on_surface
                    } else {
                        theme.on_surface_variant
                    };
                    icons::paint_shuffle_icon(painter, center, 19.5 * scale, fg);
                    if state.shuffle_enabled {
                        let dot_y = (center.y + 19.0).min(dot_floor);
                        painter.circle_filled(pos2(center.x, dot_y), 2.0, theme.primary);
                    }
                },
            )
            .clicked()
            {
                actions.toggle_shuffle = true;
            }

            if draw_circle_transport_btn(ui, theme, false, true, hover_pill)
                .on_hover_text(theme.tr("Bài trước", "Previous"))
                .clicked()
            {
                actions.prev = true;
            }

            let buffering = state.is_buffering || state.loading_track.is_some();
            let active = has_track || buffering;
            let (play_rect, play_resp) = ui.allocate_exact_size(
                vec2(play_dim, play_dim),
                if has_track {
                    Sense::click()
                } else {
                    Sense::hover()
                },
            );
            let play_hovered = active && play_resp.hovered();
            if play_hovered {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            let ph = anim_bool_timed(
                ui.ctx(),
                play_resp.id.with("h"),
                play_hovered,
                theme.scaled_anim_secs(0.15),
            );
            let scale = if active && play_resp.is_pointer_button_down_on() {
                0.92
            } else {
                1.0 + (theme.classic.controls.play_hover_scale - 1.0) * ph
            };
            let r = 23.0 * play_scale * scale;

            let c = play_rect.center();
            let dim = if active { 1.0 } else { 0.5 };
            let fg = if theme.accent_controls {
                ui.painter()
                    .circle_filled(c, r, theme.primary.gamma_multiply(dim));
                theme.on_primary.gamma_multiply(dim)
            } else {
                match theme.classic.play_button {
                    PlayButtonStyle::Filled => {
                        let fill = if theme.is_light {
                            TEXT_LIGHT
                        } else {
                            Color32::WHITE
                        };
                        let glyph = if theme.is_light {
                            Color32::WHITE
                        } else {
                            Color32::from_rgb(0x0C, 0x0A, 0x0E)
                        };
                        ui.painter().circle_filled(c, r, fill.gamma_multiply(dim));
                        glyph.gamma_multiply(dim)
                    }
                    PlayButtonStyle::Bare => {
                        if ph > 0.001 && active {
                            ui.painter()
                                .circle_filled(c, r, unorm_ink(theme.is_light, 0.10 * ph));
                        }
                        theme.on_surface.gamma_multiply(dim)
                    }
                }
            };

            if buffering {
                let angle = ui.input(|i| i.time) as f32 * 6.0;
                let radius = 9.0 * play_scale;
                let pts: Vec<Pos2> = (0..=20)
                    .map(|i| {
                        let a = angle + i as f32 * 0.22;
                        c + vec2(a.cos() * radius, a.sin() * radius)
                    })
                    .collect();
                ui.painter().add(PathShape::line(
                    pts,
                    egui::epaint::PathStroke::new(2.5_f32, fg),
                ));
                ui.ctx().request_repaint_after(Duration::from_millis(33));
            } else if state.is_playing {
                icons::paint_pause_bars(ui.painter(), c, 8.0 * play_scale * scale, fg);
            } else {
                icons::paint_play_triangle(ui.painter(), c, 8.5 * play_scale * scale, fg);
            }
            let play_clicked = if has_track {
                let tip = if state.is_playing {
                    theme.tr("Tạm dừng", "Pause")
                } else {
                    theme.tr("Phát", "Play")
                };
                play_resp.on_hover_text(tip).clicked()
            } else {
                false
            };
            if play_clicked {
                actions.toggle_pause = true;
            }

            if draw_circle_transport_btn(ui, theme, true, true, hover_pill)
                .on_hover_text(theme.tr("Bài tiếp", "Next"))
                .clicked()
            {
                actions.next = true;
            }

            let repeat_active = state.repeat_mode != RepeatMode::Off;
            let rep_tip = match state.repeat_mode {
                RepeatMode::Off => theme.tr("Lặp lại: Tắt", "Repeat: Off"),
                RepeatMode::All => theme.tr("Lặp lại: Tất cả", "Repeat: All"),
                RepeatMode::One => theme.tr("Lặp lại: Một bài", "Repeat: One"),
            };
            if scaled_control_icon_button(
                ui,
                theme,
                "bong_bar_repeat_btn",
                vec2(34.0, 34.0),
                hover_pill,
                rep_tip,
                |painter, center, hovered, scale| {
                    let fg = if repeat_active {
                        active_fg
                    } else if hovered {
                        theme.on_surface
                    } else {
                        theme.on_surface_variant
                    };
                    icons::paint_repeat_icon(
                        painter,
                        center,
                        19.5 * scale,
                        state.repeat_mode,
                        fg,
                    );
                    if repeat_active {
                        let dot_y = (center.y + 19.0).min(dot_floor);
                        painter.circle_filled(pos2(center.x, dot_y), 2.0, theme.primary);
                    }
                },
            )
            .clicked()
            {
                actions.cycle_repeat = true;
            }
        },
    );

    if time_under {
        let cur_ms = if has_track { display_ms } else { 0 };
        let ta = theme.classic.time_alpha.unwrap_or(1.0);
        let time_col = if theme.is_light {
            unorm_tint(theme.on_surface, ta)
        } else {
            unorm_tint(theme.on_surface_variant, ta)
        };
        ui.painter().text(
            pos2(buttons_rect.center().x, btn_cy + 21.0),
            egui::Align2::CENTER_TOP,
            format!(
                "{} / {}",
                format_duration_ms(cur_ms),
                format_duration_ms(state.duration_ms)
            ),
            theme.medium(13.0),
            time_col,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn render_right_controls_zone(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    state: &AudioState,
    has_track: bool,
    display_ms: u64,
    show_time: bool,
    bar_top: f32,
    dot_floor: f32,
    right_rect: Rect,
    queue_drawer_open: bool,
    now_playing_open: bool,
    mut volume_wheel: Option<&mut VolumeWheel>,
    actions: &mut PlayerBarActions,
) {
    let hover_pill = unorm_ink(theme.is_light, 0.09);
    let active_fg = if theme.accent_controls || theme.classic.accent_toggles {
        theme.primary
    } else {
        theme.on_surface
    };

    ui.scope_builder(
        UiBuilder::new()
            .max_rect(right_rect)
            .layout(Layout::right_to_left(Align::Center)),
        |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;

            let np_tip = if now_playing_open {
                theme.tr("Đóng Đang phát", "Close Now Playing")
            } else {
                theme.tr("Mở Đang phát", "Open Now Playing")
            };
            if scaled_control_icon_button(
                ui,
                theme,
                "bong_bar_np_btn",
                vec2(34.0, 34.0),
                hover_pill,
                np_tip,
                |painter, center, hovered, scale| {
                    let fg = if now_playing_open {
                        active_fg
                    } else if hovered {
                        theme.on_surface
                    } else {
                        theme.on_surface_variant
                    };
                    icons::paint_chevron_up_down_icon(
                        painter,
                        center,
                        20.0 * scale,
                        now_playing_open,
                        fg,
                    );
                    if now_playing_open {
                        let dot_y = (center.y + 19.0).min(dot_floor);
                        painter.circle_filled(pos2(center.x, dot_y), 2.0, theme.primary);
                    }
                },
            )
            .clicked()
            {
                actions.toggle_now_playing = true;
            }

            if scaled_control_icon_button(
                ui,
                theme,
                "bong_bar_mini_btn",
                vec2(34.0, 34.0),
                hover_pill,
                theme.tr("Mini Player (Ctrl+M)", "Mini Player (Ctrl+M)"),
                |painter, center, hovered, scale| {
                    let fg = if hovered {
                        theme.on_surface
                    } else {
                        theme.on_surface_variant
                    };
                    icons::paint_mini_player_icon(painter, center, 18.5 * scale, fg);
                },
            )
            .clicked()
            {
                actions.toggle_mini_player = true;
            }

            if scaled_control_icon_button(
                ui,
                theme,
                "bong_bar_queue_btn",
                vec2(34.0, 34.0),
                hover_pill,
                theme.tr("Hàng đợi", "Queue"),
                |painter, center, hovered, scale| {
                    let fg = if queue_drawer_open {
                        active_fg
                    } else if hovered {
                        theme.on_surface
                    } else {
                        theme.on_surface_variant
                    };
                    icons::paint_queue_icon_for_preset(
                        painter,
                        center,
                        19.0 * scale,
                        theme.classic.id,
                        fg,
                    );
                    if queue_drawer_open {
                        let dot_y = (center.y + 19.0).min(dot_floor);
                        painter.circle_filled(pos2(center.x, dot_y), 2.0, theme.primary);
                    }
                },
            )
            .clicked()
            {
                actions.toggle_queue_drawer = true;
            }

            if !theme.classic.controls.volume_on_hover {
                let mut vol_pct = (state.volume * 100.0).round();
                let s_resp = paint_slim_slider(
                    ui,
                    Id::new("bong_bar_vol_slider"),
                    &mut vol_pct,
                    0.0..=100.0,
                    78.0,
                    theme,
                );
                if let Some(vw) = volume_wheel.as_deref_mut() {
                    vw.rect_target(ui, s_resp.rect.expand2(vec2(0.0, 6.0)));
                }
                if s_resp.changed() {
                    actions.set_volume = Some((vol_pct / 100.0).clamp(0.0, 1.0));
                }
            }

            let vol_level = volume_icon_level(state.volume);
            let is_muted = vol_level == VolumeIconLevel::Muted;
            let mute_tip = if is_muted {
                theme.tr("Bật tiếng", "Unmute")
            } else {
                theme.tr("Tắt tiếng", "Mute")
            };
            let mute_resp = scaled_control_icon_button(
                ui,
                theme,
                "bong_bar_mute_btn",
                vec2(34.0, 34.0),
                hover_pill,
                mute_tip,
                |painter, center, hovered, scale| {
                    let fg = if is_muted || hovered {
                        theme.on_surface
                    } else {
                        theme.on_surface_variant
                    };
                    icons::paint_volume_icon_level(painter, center, 19.5 * scale, vol_level, fg);
                },
            );
            if let Some(vw) = volume_wheel.as_deref_mut() {
                vw.rect_target(ui, mute_resp.rect);
            }
            if theme.classic.controls.volume_on_hover {
                let screen = ui.ctx().screen_rect();
                let pop_w = 140.0_f32;
                let pop_h = 40.0_f32;
                let pop_cx = mute_resp.rect.center().x.clamp(
                    screen.left() + pop_w * 0.5 + 8.0,
                    (screen.right() - pop_w * 0.5 - 8.0).max(screen.left() + pop_w * 0.5),
                );
                let pop_rect = Rect::from_center_size(
                    pos2(pop_cx, (bar_top - 26.0).max(screen.top() + pop_h * 0.5 + 4.0)),
                    vec2(pop_w, pop_h),
                );
                let pop_state_id = Id::new("bong_bar_vol_pop_state");
                let (was_open, was_dragging) = ui
                    .ctx()
                    .data(|d| d.get_temp::<(bool, bool)>(pop_state_id))
                    .unwrap_or((false, false));
                let pointer_in = ui
                    .ctx()
                    .input(|i| i.pointer.hover_pos().or(i.pointer.interact_pos()))
                    .is_some_and(|p| pop_rect.union(mute_resp.rect).expand(6.0).contains(p));
                let open = mute_resp.hovered() || (was_open && (pointer_in || was_dragging));
                if open {
                    if let Some(vw) = volume_wheel {
                        vw.rect_target(ui, pop_rect);
                    }
                }
                let pop_a = anim_bool_timed(
                    ui.ctx(),
                    Id::new("bong_bar_vol_pop_a"),
                    open,
                    theme.scaled_anim_secs(0.12),
                );
                let mut now_dragging = false;
                if pop_a > 0.004 {
                    egui::Area::new(Id::new("bong_bar_vol_popup"))
                        .order(Order::Tooltip)
                        .fade_in(false)
                        .fixed_pos(pop_rect.min)
                        .interactable(open)
                        .show(ui.ctx(), |ui| {
                            ui.multiply_opacity(pop_a);
                            let (bg_rect, _) =
                                ui.allocate_exact_size(vec2(pop_w, pop_h), Sense::hover());
                            let rounding = CornerRadius::same(20);
                            if theme.is_light {
                                ui.painter().add(
                                    egui::epaint::Shadow {
                                        offset: [0, 6],
                                        blur: 18,
                                        spread: 0,
                                        color: unorm_black(0.14),
                                    }
                                    .as_shape(bg_rect, rounding),
                                );
                            }
                            ui.painter().rect_filled(bg_rect, rounding, theme.menu_fill());
                            ui.painter().rect_stroke(
                                bg_rect,
                                rounding,
                                Stroke::new(1.0_f32, unorm_ink(theme.is_light, 0.08)),
                                egui::StrokeKind::Inside,
                            );
                            let slider_w = pop_w - 32.0;
                            let slider_slot =
                                Rect::from_center_size(bg_rect.center(), vec2(slider_w, 22.0));
                            ui.scope_builder(
                                UiBuilder::new()
                                    .max_rect(slider_slot)
                                    .layout(Layout::left_to_right(Align::Center)),
                                |ui| {
                                    let mut vol_pct = (state.volume * 100.0).round();
                                    let s_resp = paint_slim_slider(
                                        ui,
                                        Id::new("bong_bar_vol_popup_slider"),
                                        &mut vol_pct,
                                        0.0..=100.0,
                                        slider_w,
                                        theme,
                                    );
                                    now_dragging =
                                        s_resp.dragged() || s_resp.is_pointer_button_down_on();
                                    if s_resp.changed() {
                                        actions.set_volume =
                                            Some((vol_pct / 100.0).clamp(0.0, 1.0));
                                    }
                                },
                            );
                        });
                }
                ui.ctx()
                    .data_mut(|d| d.insert_temp(pop_state_id, (open, now_dragging)));
            }
            if mute_resp.clicked() {
                let mem_id = Id::new("bong_bar_prev_volume");
                if is_muted {
                    let restored = ui
                        .ctx()
                        .data(|d| d.get_temp::<f32>(mem_id))
                        .filter(|v| *v > 0.01)
                        .unwrap_or(0.8);
                    actions.set_volume = Some(restored.clamp(0.0, 1.0));
                } else {
                    ui.ctx().data_mut(|d| d.insert_temp(mem_id, state.volume));
                    actions.set_volume = Some(0.0);
                }
            }

            if show_time {
                let cur_ms = if has_track { display_ms } else { 0 };
                ui.label(
                    RichText::new(format!(
                        "{} / {}",
                        format_duration_ms(cur_ms),
                        format_duration_ms(state.duration_ms)
                    ))
                    .font(theme.regular(12.0))
                    .color(theme.byline_color()),
                );
            }
        },
    );
}

fn draw_circle_transport_btn(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    is_next: bool,
    enabled: bool,
    hover_pill: Color32,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(
        vec2(38.0, 38.0),
        if enabled { Sense::click() } else { Sense::hover() },
    );
    let hovered = resp.hovered() && enabled;
    if hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let bh = anim_bool_timed(
        ui.ctx(),
        resp.id.with(if is_next { "next_h" } else { "prev_h" }),
        hovered,
        theme.scaled_anim_secs(0.13),
    );
    if bh > 0.004 {
        ui.painter()
            .circle_filled(rect.center(), 19.0, hover_pill.gamma_multiply(bh));
    }
    let scale = 1.0 + (theme.classic.controls.hover_scale - 1.0) * bh;
    let fg = theme.on_surface;
    let c = rect.center();
    if is_next {
        icons::paint_next_icon_for_preset(ui.painter(), theme.classic.id, c, 22.0 * scale, fg);
    } else {
        icons::paint_prev_icon_for_preset(ui.painter(), theme.classic.id, c, 22.0 * scale, fg);
    }
    resp
}

#[cfg(test)]
mod tests {
    use bong::audio::AudioState;
    use bong::models::{CrossfadeStyle, RepeatMode, Track};

    use super::*;
    use crate::ui::classic::preset::{AppearanceConfig, PresetId};
    use crate::ui::classic::theme::ThemePreset;
    use crate::ui::fonts::configure_vietnamese_fonts;

    fn sample_audio_state() -> AudioState {
        AudioState {
            is_playing: false,
            is_buffering: false,
            is_crossfading: false,
            next_ready: false,
            position_ms: 0,
            duration_ms: 180_000,
            active_track: Some(Track {
                id: 99,
                title: "Track 99".into(),
                artist: "Nghệ sĩ Demo".into(),
                duration_ms: 180_000,
                artwork_url: None,
                waveform_url: None,
                permalink_url: "https://soundcloud.com/demo/track".into(),
                transcodings: Vec::new(),
            }),
            loading_track: None,
            queue: Vec::new().into(),
            queue_index: None,
            crossfade_ms: 2500,
            crossfade_style: CrossfadeStyle::Smooth,
            repeat_mode: RepeatMode::Off,
            shuffle_enabled: false,
            volume: 0.8,
            auto_radio_enabled: true,
            instant_pause: false,
            generation_id: 1,
            confirmed_generation_id: 1,
            active_voices: 0,
            active_stream_preset: None,
            last_error: None,
        }
    }

    #[test]
    fn bar_edge_honors_bar_border_and_np_no_edge_with_unorm_006() {
        let mut amr = BongTheme::from_appearance(
            &AppearanceConfig {
                preset: PresetId::AppleMusicRefine,
                ..Default::default()
            },
            None,
            Color32::WHITE,
            false,
        );
        amr.is_light = false;
        assert_eq!(bar_edge(&amr, false), (unorm_white(0.06), true));

        let bytm = BongTheme::from_appearance(
            &AppearanceConfig {
                preset: PresetId::BetterYtm,
                ..Default::default()
            },
            None,
            Color32::WHITE,
            false,
        );
        assert!(bar_edge(&bytm, true).1);
        assert_eq!(player_bar_fill(&bytm, 0.0).a(), (0.70_f32 * 255.0).round() as u8);
        assert_eq!(player_bar_fill(&bytm, 1.0).a(), (0.2_f32 * 255.0).round() as u8);

        let spicy = BongTheme::from_appearance(
            &AppearanceConfig {
                preset: PresetId::Spicy,
                ..Default::default()
            },
            None,
            Color32::WHITE,
            false,
        );
        assert_eq!(bar_edge(&spicy, false), (unorm_white(0.08), false));
    }

    #[test]
    fn volume_mute_threshold_matches_mixer_0005() {
        assert_eq!(volume_icon_level(0.0), VolumeIconLevel::Muted);
        assert_eq!(volume_icon_level(0.005), VolumeIconLevel::Muted);
        assert_eq!(volume_icon_level(0.006), VolumeIconLevel::Low);
        assert_eq!(volume_icon_level(0.5), VolumeIconLevel::Low);
        assert_eq!(volume_icon_level(0.51), VolumeIconLevel::High);
    }

    #[test]
    fn left_cluster_rects_are_strictly_disjoint_in_all_download_states_and_widths() {
        for zone_right in [300.0_f32, 420.0, 600.0, 900.0] {
            for text_w in [0.0_f32, 40.0, 150.0, 280.0] {
                let text_left = 70.0;
                let mut heart_x = None;
                for dl in [DlSlot::None, DlSlot::Pill, DlSlot::Badge] {
                    let c = left_cluster_rects(text_left, text_w, zone_right, 40.0, dl);
                    let text_right = text_left + text_w.min(c.text_max_x - text_left);
                    assert!(text_right <= c.heart.left(), "text touches heart");
                    assert!(c.text_max_x <= c.heart.left() - TEXT_GAP + 1e-3);
                    let mut prev_right = c.heart.right();
                    if let Some(d) = c.download {
                        assert!(c.heart.right() <= d.left(), "heart/download overlap");
                        prev_right = d.right();
                    }
                    assert!(prev_right <= c.more.left(), "download/more overlap");
                    assert!(c.heart.right() <= c.more.left());
                    assert_eq!(*heart_x.get_or_insert(c.heart.left()), c.heart.left());
                }
            }
        }
    }

    #[test]
    fn player_bar_renders_three_dot_menu_next_to_heart() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let theme = BongTheme::from_preset(ThemePreset::BongWarm);
        theme.apply(&ctx);
        let state = sample_audio_state();
        let liked = HashSet::new();
        let mut mascot_slots = MascotSlots::default();
        let mut latch = SeekLatchState::default();

        // Open menu directly via persisted state; run 2 frames to clear egui's Frame-0 Area sizing pass.
        ctx.data_mut(|d| d.insert_temp(Id::new(BAR_MENU_MEMORY_KEY), true));
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));
        let mut out = egui::FullOutput::default();
        for f in 0..2 {
            out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(f as f64 * 0.016),
                    ..Default::default()
                },
                |ctx| {
                    egui::TopBottomPanel::bottom("test_bar_menu")
                        .exact_height(PLAYER_BAR_HEIGHT)
                        .frame(egui::Frame::NONE)
                        .show(ctx, |ui| {
                            render_player_bar(
                                ui,
                                &theme,
                                &state,
                                &liked,
                                &mut artwork,
                                false,
                                false,
                                200.0,
                                &mut mascot_slots,
                                &mut latch,
                            );
                        });
                },
            );
        }

        for expected in ["Sao chép liên kết", "Mở nghệ sĩ", "Mở trên SoundCloud"] {
            assert!(
                out.shapes.iter().any(|cs| match &cs.shape {
                    egui::Shape::Text(t) => t.galley.job.text.contains(expected),
                    _ => false,
                }),
                "player bar 3-dot menu must render '{expected}'"
            );
        }
    }

    #[test]
    fn floating_bar_rect_centers_max_width_and_slim_slider_updates_value() {
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1920.0, 1080.0));
        let amr = PresetId::AppleMusicRefine.spec();
        let rect = compute_floating_bar_rect(screen, &amr);
        assert_eq!(rect.width(), 1200.0);
        assert_eq!(rect.height(), 60.0);
        assert!((rect.center().x - screen.center().x).abs() < 0.5);
        assert!((rect.bottom() - (screen.bottom() - 20.0)).abs() < 0.5);

        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let theme = BongTheme::from_preset(ThemePreset::BongWarm);
        let mut val = 50.0_f32;
        let slider_screen = Rect::from_min_size(Pos2::ZERO, vec2(200.0, 40.0));
        let mut slider_rect = Rect::NOTHING;
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(slider_screen),
                time: Some(0.0),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        slider_rect =
                            paint_slim_slider(ui, Id::new("test_slider"), &mut val, 0.0..=100.0, 100.0, &theme)
                                .rect;
                    });
            },
        );
        let click_pos = pos2(slider_rect.left() + 85.0, slider_rect.center().y);
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(slider_screen),
                time: Some(0.016),
                events: vec![
                    egui::Event::PointerMoved(click_pos),
                    egui::Event::PointerButton {
                        pos: click_pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: Default::default(),
                    },
                    egui::Event::PointerButton {
                        pos: click_pos,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: Default::default(),
                    },
                ],
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        let _ = paint_slim_slider(ui, Id::new("test_slider"), &mut val, 0.0..=100.0, 100.0, &theme);
                    });
            },
        );
        assert!(val > 70.0 && val <= 100.0, "expected updated slider value near 85, got {val}");
    }

    #[test]
    fn player_bar_empty_body_click_toggles_now_playing() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let theme = BongTheme::from_preset(ThemePreset::BongWarm);
        let state = sample_audio_state();
        let liked = HashSet::new();
        let mut mascot_slots = MascotSlots::default();
        let mut latch = SeekLatchState::default();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));
        let empty_body_pt = pos2(920.0, 800.0 - 30.0);
        let mut toggled = false;

        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.0),
                ..Default::default()
            },
            |ctx| {
                egui::TopBottomPanel::bottom("test_body_click")
                    .exact_height(theme.player_bar_reserve_height())
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        let _ = render_player_bar(
                            ui,
                            &theme,
                            &state,
                            &liked,
                            &mut artwork,
                            false,
                            false,
                            200.0,
                            &mut mascot_slots,
                            &mut latch,
                        );
                    });
            },
        );
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.016),
                events: vec![
                    egui::Event::PointerMoved(empty_body_pt),
                    egui::Event::PointerButton {
                        pos: empty_body_pt,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: Default::default(),
                    },
                    egui::Event::PointerButton {
                        pos: empty_body_pt,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: Default::default(),
                    },
                ],
                ..Default::default()
            },
            |ctx| {
                egui::TopBottomPanel::bottom("test_body_click")
                    .exact_height(theme.player_bar_reserve_height())
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        let act = render_player_bar(
                            ui,
                            &theme,
                            &state,
                            &liked,
                            &mut artwork,
                            false,
                            false,
                            200.0,
                            &mut mascot_slots,
                            &mut latch,
                        );
                        toggled = act.toggle_now_playing;
                    });
            },
        );
        assert!(toggled);
        assert!(mascot_slots.above_player_rect.is_some());
    }

    #[test]
    fn player_bar_play_pause_renders_bold_bars_and_triangle_on_bare_and_filled() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let mut state = sample_audio_state();
        let liked = HashSet::new();
        let mut mascot_slots = MascotSlots::default();
        let mut latch = SeekLatchState::default();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));

        for (preset, min_bar_h, expect_bare) in [
            (PresetId::AppleMusicRefine, 17.5_f32, true),
            (PresetId::Clarity, 15.9_f32, true),
            (PresetId::BetterYtm, 15.9_f32, false),
        ] {
            let ctx = egui::Context::default();
            configure_vietnamese_fonts(&ctx);
            let cfg = AppearanceConfig {
                preset,
                ..Default::default()
            };
            let theme = BongTheme::from_appearance(&cfg, None, Color32::WHITE, false);

            state.is_playing = true;
            let playing_out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        render_player_bar(
                            ui,
                            &theme,
                            &state,
                            &liked,
                            &mut artwork,
                            false,
                            false,
                            200.0,
                            &mut mascot_slots,
                            &mut latch,
                        );
                    });
                },
            );
            let expected_pause_h = 8.0 * theme.classic.play_scale * 3.0;
            let pause_quads: Vec<Rect> = playing_out
                .shapes
                .iter()
                .filter_map(|cs| match &cs.shape {
                    egui::Shape::Mesh(m)
                        if m.texture_id != egui::TextureId::default() && m.vertices.len() == 4 =>
                    {
                        let b = m.calc_bounds();
                        if (b.height() - expected_pause_h).abs() < 1.5 {
                            Some(b)
                        } else {
                            None
                        }
                    }
                    _ => None,
                })
                .collect();
            assert!(
                !pause_quads.is_empty(),
                "{preset:?} must draw SVG pause icon (~{expected_pause_h}px >= {min_bar_h}px)"
            );
            if expect_bare {
                let has_play_disc = playing_out.shapes.iter().any(|cs| match &cs.shape {
                    egui::Shape::Circle(c) => (c.radius - 23.0 * theme.classic.play_scale).abs() < 0.5,
                    _ => false,
                });
                assert!(!has_play_disc, "{preset:?} Bare resting play button must not fill disc");
            }

            state.is_playing = false;
            let paused_out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        render_player_bar(
                            ui,
                            &theme,
                            &state,
                            &liked,
                            &mut artwork,
                            false,
                            false,
                            200.0,
                            &mut mascot_slots,
                            &mut latch,
                        );
                    });
                },
            );
            let expected_play_h = 8.5 * theme.classic.play_scale * 3.0;
            let has_play_svg = paused_out.shapes.iter().any(|cs| match &cs.shape {
                egui::Shape::Mesh(m)
                    if m.texture_id != egui::TextureId::default() && m.vertices.len() == 4 =>
                {
                    let b = m.calc_bounds();
                    (b.height() - expected_play_h).abs() < 1.5
                }
                _ => false,
            });
            assert!(has_play_svg, "{preset:?} paused state must draw SVG play icon");
        }
    }

    #[test]
    fn better_ytm_seek_tooltip_clears_above_transport_time_label_and_glass_callbacks_emit() {
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));
        let bar_rect = compute_floating_bar_rect(screen, &PresetId::BetterYtm.spec());
        let center_rect = Rect::from_min_max(
            pos2(bar_rect.center().x - 160.0, bar_rect.top() + 2.0),
            pos2(bar_rect.center().x + 160.0, bar_rect.bottom() - 2.0),
        );
        let (time_rect, seek_slot) = inline_center_stack(bar_rect.width(), center_rect, 0.20);
        let tip_rect = seek_tooltip_rect(
            screen,
            seek_slot,
            Some(time_rect),
            seek_slot.center().x,
            vec2(46.0, 18.0),
        );
        assert!(
            tip_rect.bottom() <= time_rect.top() - 4.0 && !tip_rect.intersects(time_rect),
            "seek tooltip {tip_rect:?} must sit cleanly above time label {time_rect:?}"
        );

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let state = sample_audio_state();
        let liked = HashSet::new();
        let mut mascot_slots = MascotSlots::default();
        let mut latch = SeekLatchState::default();

        for (preset, expect_glass) in [
            (PresetId::AppleMusicRefine, true),
            (PresetId::BetterYtm, true),
            (PresetId::Spicy, true),
            (PresetId::Clarity, true),
            (PresetId::Fluent, false),
        ] {
            let ctx = egui::Context::default();
            configure_vietnamese_fonts(&ctx);
            let theme = BongTheme::from_appearance(
                &AppearanceConfig {
                    preset,
                    glass_on: true,
                    ..Default::default()
                },
                None,
                Color32::WHITE,
                false,
            );
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        render_player_bar(
                            ui,
                            &theme,
                            &state,
                            &liked,
                            &mut artwork,
                            false,
                            false,
                            200.0,
                            &mut mascot_slots,
                            &mut latch,
                        );
                    });
                },
            );
            let has_glass_cb = out.shapes.iter().any(|cs| {
                matches!(&cs.shape, egui::Shape::Callback(cb) if cb.callback.is::<crate::ui::classic::preset::FrostedGlassRequest>())
            });
            assert_eq!(
                has_glass_cb, expect_glass,
                "{preset:?} player bar frosted glass callback expectation"
            );
        }
    }

    #[test]
    fn light_mode_player_bar_ignores_dark_bar_color_and_disables_frosted_glass_across_all_5_presets() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let state = sample_audio_state();
        let liked = HashSet::new();
        let mut mascot_slots = MascotSlots::default();
        let mut latch = SeekLatchState::default();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));

        for preset in PresetId::ALL {
            let ctx = egui::Context::default();
            configure_vietnamese_fonts(&ctx);
            let theme = BongTheme::from_appearance(
                &AppearanceConfig {
                    preset,
                    theme_mode: crate::ui::classic::preset::ThemeMode::Light,
                    glass_on: true,
                    ..Default::default()
                },
                None,
                Color32::WHITE,
                true,
            );
            let fill = player_bar_fill(&theme, 0.0);
            assert!(
                crate::ui::color::relative_luminance(fill) > 0.70,
                "{preset:?} Light Mode player bar fill {fill:?} must be bright (ignoring dark bar_color)"
            );
            assert!(
                crate::ui::color::wcag_contrast(theme.on_surface, fill) >= 4.5,
                "{preset:?} Light Mode player bar text must contrast against {fill:?}"
            );

            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        render_player_bar(
                            ui,
                            &theme,
                            &state,
                            &liked,
                            &mut artwork,
                            false,
                            false,
                            200.0,
                            &mut mascot_slots,
                            &mut latch,
                        );
                    });
                },
            );
            let has_glass_cb = out.shapes.iter().any(|cs| {
                matches!(&cs.shape, egui::Shape::Callback(cb) if cb.callback.is::<crate::ui::classic::preset::FrostedGlassRequest>())
            });
            assert!(
                !has_glass_cb,
                "{preset:?} Light Mode must not emit dark frosted glass callbacks on player bar"
            );
        }
    }

    #[test]
    fn clarity_player_bar_1_to_1_layout_vinyl_disc_idle_halt_and_light_mode() {
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));
        let clarity_spec = PresetId::Clarity.spec();
        let float_rect = compute_floating_bar_rect(screen, &clarity_spec);
        assert_eq!(float_rect.height(), 92.0);
        assert_eq!(float_rect.left(), 16.0);
        assert_eq!(float_rect.right(), 1264.0);
        assert_eq!(float_rect.bottom(), 795.0);

        let dark_theme = BongTheme::from_appearance(
            &AppearanceConfig {
                preset: PresetId::Clarity,
                theme_mode: crate::ui::classic::preset::ThemeMode::Dark,
                glass_on: true,
                ..Default::default()
            },
            None,
            Color32::WHITE,
            false,
        );
        assert_eq!(
            player_bar_fill(&dark_theme, 0.0),
            unorm_tint(Color32::from_rgb(0x0E, 0x0E, 0x12), 0.86)
        );
        assert_eq!(bar_edge(&dark_theme, false), (unorm_white(0.08), false));

        let light_theme = BongTheme::from_appearance(
            &AppearanceConfig {
                preset: PresetId::Clarity,
                theme_mode: crate::ui::classic::preset::ThemeMode::Light,
                glass_on: true,
                ..Default::default()
            },
            None,
            Color32::WHITE,
            true,
        );
        let light_fill = player_bar_fill(&light_theme, 0.0);
        assert_eq!(light_fill, unorm_tint(Color32::WHITE, 0.92));
        assert_eq!(bar_edge(&light_theme, false), (unorm_black(0.08), false));

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let liked = HashSet::new();
        let mut mascot_slots = MascotSlots::default();
        let mut latch = SeekLatchState::default();

        // 1) UnderTransport centered time text + 3 #1db954 green active dots (Shuffle, Queue, NP)
        let ctx_layout = egui::Context::default();
        configure_vietnamese_fonts(&ctx_layout);
        let mut active_state = sample_audio_state();
        active_state.position_ms = 65_000;
        active_state.duration_ms = 180_000;
        active_state.shuffle_enabled = true;
        active_state.is_playing = true;
        let layout_out = ctx_layout.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.0),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    render_player_bar(
                        ui,
                        &dark_theme,
                        &active_state,
                        &liked,
                        &mut artwork,
                        true,
                        true,
                        200.0,
                        &mut mascot_slots,
                        &mut latch,
                    );
                });
            },
        );

        let time_shapes: Vec<&egui::epaint::TextShape> = layout_out
            .shapes
            .iter()
            .filter_map(|cs| match &cs.shape {
                egui::Shape::Text(t) if t.galley.job.text.contains("01:05 / 03:00") => Some(t),
                _ => None,
            })
            .collect();
        assert_eq!(
            time_shapes.len(),
            1,
            "Clarity UnderTransport time must render once (not duplicated in right cluster)"
        );
        let time_cx = time_shapes[0].pos.x + time_shapes[0].galley.size().x * 0.5;
        assert!(
            (time_cx - screen.center().x).abs() < 4.0,
            "Clarity UnderTransport time center X ({time_cx}) must align with bar center ({})",
            screen.center().x
        );

        let clarity_green = Color32::from_rgb(0x1D, 0xB9, 0x54);
        let green_dots: Vec<Pos2> = layout_out
            .shapes
            .iter()
            .filter_map(|cs| match &cs.shape {
                egui::Shape::Circle(c)
                    if (c.radius - 2.0).abs() < 0.05 && c.fill == clarity_green =>
                {
                    Some(c.center)
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            green_dots.len(),
            3,
            "expected 3 #1db954 green indicator dots (Shuffle, Queue, Now Playing), got {green_dots:?}"
        );
        assert_eq!(
            green_dots.iter().filter(|p| p.x < screen.center().x).count(),
            1
        );
        assert_eq!(
            green_dots
                .iter()
                .filter(|p| p.x > screen.center().x + 200.0)
                .count(),
            2
        );

        // 2) Vinyl disc 0.7s slide-out on play & slide-in to DISC_SLIDE_ANIM_KEY == false on pause
        let ctx_disc = egui::Context::default();
        configure_vietnamese_fonts(&ctx_disc);
        let mut disc_state = sample_audio_state();
        disc_state.is_playing = false;
        let expected_disc_r = 56.0 * 0.46;

        let mut run_disc_frame = |t: f64, playing: bool| -> (egui::FullOutput, bool) {
            disc_state.is_playing = playing;
            let out = ctx_disc.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(t),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        render_player_bar(
                            ui,
                            &dark_theme,
                            &disc_state,
                            &liked,
                            &mut artwork,
                            false,
                            false,
                            200.0,
                            &mut mascot_slots,
                            &mut latch,
                        );
                    });
                },
            );
            let sliding = ctx_disc
                .data(|d| d.get_temp::<bool>(Id::new(DISC_SLIDE_ANIM_KEY)))
                .unwrap_or(false);
            (out, sliding)
        };

        let (idle_out, idle_sliding) = run_disc_frame(0.0, false);
        assert!(!idle_sliding);
        assert!(
            !idle_out.shapes.iter().any(|cs| matches!(
                &cs.shape,
                egui::Shape::Circle(c) if (c.radius - expected_disc_r).abs() < 0.1
            )),
            "paused resting Clarity bar must keep vinyl disc tucked behind sleeve"
        );

        // Start playback: slides out over 0.7s and settles at sleeve right edge (16 + 22 + 56 = 94.0)
        let (_, start_sliding) = run_disc_frame(0.1, true);
        assert!(start_sliding);
        let (mid_out, mid_sliding) = run_disc_frame(0.45, true);
        assert!(mid_sliding);
        let mid_disc_x = mid_out
            .shapes
            .iter()
            .find_map(|cs| match &cs.shape {
                egui::Shape::Circle(c) if (c.radius - expected_disc_r).abs() < 0.1 => {
                    Some(c.center.x)
                }
                _ => None,
            })
            .expect("vinyl disc painted mid-slide");
        assert!(mid_disc_x > 66.0 && mid_disc_x < 94.0);

        let (settled_play_out, settled_play_sliding) = run_disc_frame(1.0, true);
        assert!(!settled_play_sliding);
        let full_disc_x = settled_play_out
            .shapes
            .iter()
            .find_map(|cs| match &cs.shape {
                egui::Shape::Circle(c) if (c.radius - expected_disc_r).abs() < 0.1 => {
                    Some(c.center.x)
                }
                _ => None,
            })
            .expect("vinyl disc painted at full peek");
        assert!((full_disc_x - 94.0).abs() < 0.5);

        // Pause playback: slides back in over 0.7s, then halts completely (DISC_SLIDE_ANIM_KEY == false)
        let (_, pause_start_sliding) = run_disc_frame(1.1, false);
        assert!(pause_start_sliding);
        let (_, pause_mid_sliding) = run_disc_frame(1.45, false);
        assert!(pause_mid_sliding);
        let (settled_pause_out, settled_pause_sliding) = run_disc_frame(2.0, false);
        assert!(!settled_pause_sliding);
        assert!(
            !settled_pause_out.shapes.iter().any(|cs| matches!(
                &cs.shape,
                egui::Shape::Circle(c) if (c.radius - expected_disc_r).abs() < 0.1
            )),
            "settled paused Clarity bar must stop painting vinyl disc"
        );
    }
}
