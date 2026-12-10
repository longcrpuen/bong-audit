use std::collections::HashSet;
use std::time::{Duration, Instant};

use bong::audio::AudioState;
use bong::models::RepeatMode;
use egui::epaint::PathShape;
use egui::{
    Align, Color32, CornerRadius, CursorIcon, Frame, Id, Layout, Margin, Order, Pos2, Rect,
    RichText, Sense, Stroke, UiBuilder, Vec2, pos2, vec2,
};

use crate::ui::artwork::ArtworkCache;
use crate::ui::classic::icons::{self, HeartAction, VolumeIconLevel};
use crate::ui::classic::preset::{
    BarLayout, ClassicPreset, PlayButtonStyle, ProgressPlacement, paint_frosted_glass,
};
use crate::ui::classic::theme::{BongTheme, TEXT_LIGHT, ThemePreset};
use crate::ui::classic::widgets::paint_artwork_thumb;
use crate::ui::color::{anim_bool_timed, unorm_black, unorm_ink, unorm_tint, unorm_white};
use crate::ui::state::{MascotSlots, PlayerBarActions, SeekLatchState, format_duration_ms};

pub const PLAYER_BAR_HEIGHT: f32 = 72.0;
pub const DISC_ANGLE_KEY: &str = "bong_clarity_disc_angle";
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
fn step_seek_interaction(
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
    calc_track_rect: impl FnOnce(f32) -> (Rect, CornerRadius),
) -> (u64, Option<u64>, Option<u64>, Rect) {
    if !has_track {
        latch.seek_drag_ms = None;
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

    let active_color = theme.progress_color();

    let painter = ui.painter();
    painter.rect_filled(
        track_rect,
        track_rounding,
        if theme.is_light {
            unorm_black(0.14)
        } else if theme.classic.progress_color.is_some() {
            unorm_white(0.15)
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

    let show_knob = has_track && (theme.seek_knob_always || hover_t > 0.02);
    if show_knob {
        let knob_r = if theme.seek_knob_always {
            5.2 + 1.2 * hover_t
        } else {
            6.2 * hover_t
        };
        let knob_y = track_rect.center().y;
        let clamped_x = thumb_x.clamp(left + knob_r, (right - knob_r).max(left));
        painter.circle_filled(pos2(clamped_x, knob_y), knob_r, active_color);
    }

    if hovered_or_down {
        if let Some(hx) = ui
            .input(|i| i.pointer.hover_pos().or(i.pointer.interact_pos()))
            .map(|p| p.x.clamp(left, right))
        {
            let frac = ((hx - left) / (right - left)).clamp(0.0, 1.0);
            let hover_ms = ((duration_ms as f64) * f64::from(frac)).round() as u64;
            let tip_text = format_duration_ms(hover_ms);
            let tip_layer = egui::LayerId::new(egui::Order::Tooltip, Id::new("bong_seek_hover_tip"));
            let tip_painter = ui.ctx().layer_painter(tip_layer);
            let font = theme.mono(10.5);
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

pub fn step_top_edge_seek_bar(
    ui: &mut egui::Ui,
    bar_rect: Rect,
    has_track: bool,
    state: &AudioState,
    latch: &mut SeekLatchState,
    theme: &BongTheme,
    now: Instant,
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
        None,
        left,
        right,
        has_track,
        state,
        latch,
        theme,
        now,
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

/// Strictly honors `bar_border` and `bar_np_no_edge`: returns `(col, suppressed)`.
/// When enabled, uses true UNORM `0.06` (`unorm_white(0.06)` Dark / `unorm_black(0.06)` Light).
pub fn bar_edge(theme: &BongTheme, now_playing_open: bool) -> (Color32, bool) {
    let col = unorm_ink(theme.is_light, 0.06);
    let suppressed = !theme.classic.bar_border || (theme.classic.bar_np_no_edge && now_playing_open);
    (col, suppressed)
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
            0.95
        };
        return unorm_tint(light_base, a);
    }
    let bar_color = theme.classic.bar_color.filter(|_| !theme.is_light);
    if !theme.glass_on && theme.classic.bar_alpha > 0.0 {
        return bar_color.unwrap_or(theme.surface_container);
    }
    let base = bar_color.unwrap_or(Color32::BLACK);
    let eff_alpha = match theme.classic.bar_alpha_np {
        Some(np_alpha) => {
            let t = np_t.clamp(0.0, 1.0);
            (theme.classic.bar_alpha + (np_alpha - theme.classic.bar_alpha) * t).clamp(0.0, 1.0)
        }
        None => theme.classic.bar_alpha.clamp(0.0, 1.0),
    };
    let final_alpha = if eff_alpha <= 1.0 / 255.0 {
        0.0
    } else if theme.classic.bar_alpha_np.is_some() {
        eff_alpha
    } else {
        (eff_alpha - (25.0 / 255.0) * np_t.clamp(0.0, 1.0)).clamp(0.0, 1.0)
    };
    unorm_tint(base, final_alpha)
}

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
        theme.scaled_anim_secs(0.28),
    );
    if theme.classic.player_bar_floating {
        let [dy, blur, alpha] = theme.classic.bar_shadow.unwrap_or([6.0, 20.0, 0.36]);
        let k = if theme.is_light { 0.42 } else { 1.0 };
        for (f, a) in [(1.0_f32, 0.55_f32), (0.45, 0.45)] {
            ui.painter().add(
                egui::epaint::Shadow {
                    offset: [0, (dy * f).round() as i8],
                    blur: (blur * f).round().min(255.0) as u8,
                    spread: 0,
                    color: Color32::from_black_alpha((alpha * a * k * 255.0).round() as u8),
                }
                .as_shape(bar_rect, bar_rounding),
            );
        }
    }
    if theme.glass_on && !theme.is_light {
        if let Some(glass) = theme.classic.bar_glass {
            let glass_op = if theme.classic.bar_alpha_np.is_some() {
                1.0 - 0.35 * np_t.clamp(0.0, 1.0)
            } else {
                1.0
            };
            paint_frosted_glass(
                ui.painter(),
                bar_rect,
                f32::from(bar_rounding.nw),
                glass,
                glass_op,
            );
        }
    }
    ui.painter()
        .rect_filled(bar_rect, bar_rounding, player_bar_fill(theme, np_t));
    let (edge_col, no_edge) = bar_edge(theme, now_playing_open);
    let draw_light_edge = theme.is_light && !(theme.classic.bar_np_no_edge && now_playing_open);
    if !no_edge || draw_light_edge {
        let stroke_col = if theme.is_light {
            unorm_black(0.08)
        } else {
            edge_col
        };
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
            f32::from(theme.classic.bar_radius) * 0.55
        } else {
            0.0
        });
        let max_inset = ((bar_rect.width() - 80.0) * 0.5).max(0.0);
        let clamped_inset = inset.min(max_inset);
        let seek_bar_bounds = Rect::from_min_max(
            pos2(bar_rect.left() + clamped_inset, bar_rect.top()),
            pos2(bar_rect.right() - clamped_inset, bar_rect.bottom()),
        );
        let (ms, seek_commit, seek_preview, _) =
            step_top_edge_seek_bar(ui, seek_bar_bounds, has_track, state, latch, theme, now);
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
    let row_rect = Rect::from_min_max(
        pos2(bar_rect.left() + pad_x, bar_rect.top() + top_pad),
        pos2(bar_rect.right() - pad_x, bar_rect.bottom() - bot_pad),
    );
    let row_w = row_rect.width().max(320.0);

    match theme.classic.bar_layout {
        BarLayout::Standard => {
            let center_w = 220.0_f32.min((row_w * 0.34).max(214.0));
            let center_left = (bar_rect.center().x - center_w * 0.5).clamp(
                row_rect.left() + 170.0,
                (row_rect.right() - center_w - 220.0).max(row_rect.left()),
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
                &mut actions,
            );
            render_transport_zone(ui, theme, state, has_track, center_rect, &mut actions);
            render_right_controls_zone(
                ui,
                theme,
                state,
                has_track,
                display_ms,
                true,
                right_rect,
                queue_drawer_open,
                now_playing_open,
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
            render_transport_zone(ui, theme, state, has_track, left_rect, &mut actions);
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
                &mut actions,
            );
            render_right_controls_zone(
                ui,
                theme,
                state,
                has_track,
                display_ms,
                true,
                right_rect,
                queue_drawer_open,
                now_playing_open,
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
                theme.mono(10.5),
                theme.on_surface_variant,
            );

            let transport_rect = Rect::from_min_max(
                pos2(center_rect.left(), seek_slot.bottom() + 2.0),
                center_rect.max,
            );
            render_transport_zone(ui, theme, state, has_track, transport_rect, &mut actions);
            render_right_controls_zone(
                ui,
                theme,
                state,
                has_track,
                inline_ms,
                false,
                right_rect,
                queue_drawer_open,
                now_playing_open,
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
    actions: &mut PlayerBarActions,
) {
    let mid_y = zone_rect.center().y;
    let art_dim = if large_art {
        (zone_rect.height() - 12.0).clamp(44.0, 60.0)
    } else {
        (zone_rect.height() - 14.0).clamp(36.0, 44.0)
    };
    let art_corner = CornerRadius::same(if large_art {
        theme.classic.cover_radius
    } else {
        theme.classic.thumb_radius.max(5)
    });

    let actions_reserve = if state.active_track.is_some() { 76.0 } else { 0.0 };
    let left_pad = if song_middle {
        let (t, s) = match state.active_track.as_ref().or(state.loading_track.as_ref()) {
            Some(tr) => (tr.title.as_str(), tr.artist.as_str()),
            None => ("Chưa phát bài nào", "Tìm kiếm để bắt đầu"),
        };
        let p = ui.painter();
        let tw = p
            .layout_no_wrap(t.to_owned(), theme.semibold(13.5), theme.on_surface)
            .size()
            .x
            .min(280.0);
        let sw = p
            .layout_no_wrap(s.to_owned(), theme.body_font(12.0), theme.on_surface)
            .size()
            .x
            .min(280.0);
        let group = art_dim + 12.0 + tw.max(sw) + actions_reserve;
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
        let r = art_dim * 0.46;
        let angle: f32 = ui
            .ctx()
            .data(|d| d.get_temp(Id::new(DISC_ANGLE_KEY)))
            .unwrap_or(0.0);
        paint_mini_disc(ui.painter(), pos2(art_slot.right() - r * 0.1, mid_y), r, angle);
        r * 0.9
    } else {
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
        "Thu gọn Đang phát"
    } else {
        "Mở Đang phát"
    };
    if art_resp.on_hover_text(cover_tip).clicked() {
        actions.toggle_now_playing = true;
    }

    let text_left = (art_rect.right() + 12.0 + disc_peek).min(zone_rect.right());
    let max_text_w = (zone_rect.right() - text_left - actions_reserve - left_pad).clamp(64.0, 280.0);

    let (title_text, title_color, sub_text, sub_font_sz, artist_target) =
        if let Some(ref track) = state.active_track {
            (
                track.title.as_str(),
                theme.on_surface,
                track.artist.as_str(),
                12.0_f32,
                Some((track.artist.clone(), track.permalink_url.clone())),
            )
        } else if let Some(ref loading) = state.loading_track {
            (
                loading.title.as_str(),
                theme.on_surface,
                loading.artist.as_str(),
                12.0_f32,
                Some((loading.artist.clone(), loading.permalink_url.clone())),
            )
        } else {
            (
                "Chưa phát bài nào",
                theme.on_surface_variant,
                "Tìm kiếm để bắt đầu",
                11.5_f32,
                None,
            )
        };

    let mut title_job = egui::text::LayoutJob::simple_singleline(
        title_text.to_owned(),
        theme.semibold(13.5),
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
        theme
            .classic
            .artist_alpha
            .map_or(theme.on_surface_variant, |a| theme.on_surface.gamma_multiply(a))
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

    ui.painter()
        .galley(pos2(text_left, stack_top), title_galley, title_color);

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
        ui.painter().galley(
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
        ui.painter()
            .galley(pos2(text_left, sub_top), sub_galley, theme.on_surface_variant);
    }

    if let Some(ref track) = state.active_track {
        let liked = liked_ids.contains(&track.id);
        let actions_x = (text_left + stack_w + 6.0)
            .min((zone_rect.right() - 70.0 - left_pad).max(text_left));
        let actions_slot = Rect::from_min_size(pos2(actions_x, mid_y - 17.0), vec2(70.0, 34.0));
        let hover_pill = unorm_ink(theme.is_light, 0.09);
        let mut more_rect = Rect::NOTHING;

        ui.scope_builder(
            UiBuilder::new()
                .max_rect(actions_slot)
                .layout(Layout::left_to_right(Align::Center)),
            |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                let (heart_act, _) = icons::borderless_heart_button(
                    ui,
                    ("player_bar_like", track.id),
                    liked,
                    vec2(34.0, 34.0),
                    18.0,
                    theme,
                );
                if matches!(heart_act, HeartAction::Like | HeartAction::Unlike) {
                    actions.toggle_like_track = Some(track.clone());
                }

                let menu_id = Id::new(BAR_MENU_MEMORY_KEY);
                let menu_open = ui.ctx().data(|d| d.get_temp::<bool>(menu_id)).unwrap_or(false);
                let more_resp = icons::icon_only_button(
                    ui,
                    vec2(34.0, 34.0),
                    CornerRadius::same(17),
                    if menu_open { hover_pill } else { Color32::TRANSPARENT },
                    hover_pill,
                    Some("Tùy chọn bài hát"),
                    |p, c, hovered| {
                        let fg = if hovered || menu_open {
                            theme.on_surface
                        } else {
                            theme.on_surface_variant
                        };
                        icons::paint_more_vert_icon(p, c, 18.0, fg);
                    },
                );
                more_rect = more_resp.rect;
                if more_resp.clicked() {
                    ui.ctx().data_mut(|d| d.insert_temp(menu_id, !menu_open));
                }
            },
        );

        let menu_id = Id::new(BAR_MENU_MEMORY_KEY);
        let is_open_now = ui.ctx().data(|d| d.get_temp::<bool>(menu_id)).unwrap_or(false);
        if is_open_now {
            let menu_w = 198.0_f32;
            let approx_h = 114.0_f32;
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
                        .corner_radius(CornerRadius::same(12))
                        .stroke(if theme.is_light {
                            Stroke::new(1.0_f32, unorm_black(0.08))
                        } else {
                            Stroke::NONE
                        })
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
                            for (idx, label) in [
                                "Sao chép liên kết",
                                "Mở nghệ sĩ",
                                "Mở trên SoundCloud",
                            ]
                            .iter()
                            .enumerate()
                            {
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
                                ui.painter().text(
                                    pos2(item_rect.left() + 10.0 + slide, item_rect.center().y),
                                    egui::Align2::LEFT_CENTER,
                                    *label,
                                    theme.medium(13.0),
                                    theme.on_surface,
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
                                        _ => {
                                            actions.open_external_url =
                                                Some(track.permalink_url.clone());
                                        }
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

fn paint_mini_disc(painter: &egui::Painter, c: Pos2, r: f32, angle: f32) {
    painter.circle_filled(c, r, Color32::from_rgb(0x12, 0x12, 0x14));
    for k in [0.86_f32, 0.72, 0.58] {
        painter.circle_stroke(c, r * k, Stroke::new(0.8_f32, unorm_white(0.07)));
    }
    painter.circle_stroke(c, r, Stroke::new(1.0_f32, unorm_white(0.14)));
    painter.circle_filled(c, r * 0.32, Color32::from_gray(0xE6));
    let dir = egui::Vec2::angled(angle);
    painter.circle_filled(c + dir * r * 0.18, r * 0.07, Color32::from_gray(0x30));
    painter.circle_filled(c, r * 0.06, Color32::from_rgb(0x12, 0x12, 0x14));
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

fn render_transport_zone(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    state: &AudioState,
    has_track: bool,
    zone_rect: Rect,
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
            .max_rect(zone_rect)
            .layout(Layout::left_to_right(Align::Center)),
        |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let play_scale = theme.classic.play_scale;
            let play_dim = 46.0 * play_scale;
            let controls_w = 34.0 + 38.0 + play_dim + 38.0 + 34.0 + 4.0 * 6.0;
            let lead = if matches!(theme.classic.bar_layout, BarLayout::SongMiddle) {
                0.0
            } else {
                ((zone_rect.width() - controls_w) * 0.5).max(0.0)
            };
            if lead > 0.0 {
                ui.add_space(lead);
            }

            let shuf_tip = if state.shuffle_enabled {
                "Tắt phát ngẫu nhiên"
            } else {
                "Phát ngẫu nhiên"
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
                    icons::paint_shuffle_icon(painter, center, 18.0 * scale, fg);
                    if state.shuffle_enabled {
                        let dot_y = (center.y + 19.0).min(zone_rect.bottom() - 2.5);
                        painter.circle_filled(pos2(center.x, dot_y), 2.0, active_fg);
                    }
                },
            )
            .clicked()
            {
                actions.toggle_shuffle = true;
            }

            if draw_circle_transport_btn(ui, theme, false, true, hover_pill)
                .on_hover_text("Bài trước")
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
                    "Tạm dừng"
                } else {
                    "Phát"
                };
                play_resp.on_hover_text(tip).clicked()
            } else {
                false
            };
            if play_clicked {
                actions.toggle_pause = true;
            }

            if draw_circle_transport_btn(ui, theme, true, true, hover_pill)
                .on_hover_text("Bài tiếp")
                .clicked()
            {
                actions.next = true;
            }

            let repeat_active = state.repeat_mode != RepeatMode::Off;
            let rep_tip = match state.repeat_mode {
                RepeatMode::Off => "Lặp lại: Tắt",
                RepeatMode::All => "Lặp lại: Tất cả",
                RepeatMode::One => "Lặp lại: Một bài",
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
                        18.0 * scale,
                        state.repeat_mode,
                        fg,
                    );
                    if repeat_active {
                        let dot_y = (center.y + 19.0).min(zone_rect.bottom() - 2.5);
                        painter.circle_filled(pos2(center.x, dot_y), 2.0, active_fg);
                    }
                },
            )
            .clicked()
            {
                actions.cycle_repeat = true;
            }
        },
    );
}

#[allow(clippy::too_many_arguments)]
fn render_right_controls_zone(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    state: &AudioState,
    has_track: bool,
    display_ms: u64,
    show_time: bool,
    right_rect: Rect,
    queue_drawer_open: bool,
    now_playing_open: bool,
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
                "Đóng Đang phát"
            } else {
                "Mở Đang phát"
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
                        18.0 * scale,
                        now_playing_open,
                        fg,
                    );
                },
            )
            .clicked()
            {
                actions.toggle_now_playing = true;
            }

            if scaled_control_icon_button(
                ui,
                theme,
                "bong_bar_queue_btn",
                vec2(34.0, 34.0),
                hover_pill,
                "Hàng đợi",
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
                        18.0 * scale,
                        theme.classic.id,
                        fg,
                    );
                },
            )
            .clicked()
            {
                actions.toggle_queue_drawer = true;
            }

            let vol_zone_id = Id::new("bong_bar_vol_zone");
            let vol_drag_id = Id::new("bong_bar_vol_drag");
            let mut slider_rect = Rect::NOTHING;
            let mut slider_dragging = false;
            let slider_w = if theme.classic.controls.volume_on_hover {
                let prev_zone = ui.ctx().data(|d| d.get_temp::<Rect>(vol_zone_id));
                let prev_drag = ui
                    .ctx()
                    .data(|d| d.get_temp::<bool>(vol_drag_id))
                    .unwrap_or(false);
                let want = prev_drag
                    || prev_zone.is_some_and(|r| ui.rect_contains_pointer(r.expand(6.0)));
                let hov_t = anim_bool_timed(
                    ui.ctx(),
                    Id::new("bong_bar_vol_hov"),
                    want,
                    theme.scaled_anim_secs(0.16),
                );
                78.0 * hov_t
            } else {
                78.0
            };
            if slider_w > 1.5 {
                let opacity = if theme.classic.controls.volume_on_hover {
                    (slider_w / 78.0).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                ui.scope(|ui| {
                    if opacity < 0.999 {
                        ui.multiply_opacity(opacity);
                    }
                    let mut vol_pct = (state.volume * 100.0).round();
                    let s_resp = paint_slim_slider(
                        ui,
                        Id::new("bong_bar_vol_slider"),
                        &mut vol_pct,
                        0.0..=100.0,
                        slider_w,
                        theme,
                    );
                    slider_rect = s_resp.rect;
                    slider_dragging = s_resp.dragged();
                    if s_resp.changed() {
                        actions.set_volume = Some((vol_pct / 100.0).clamp(0.0, 1.0));
                    }
                });
            }

            let vol_level = volume_icon_level(state.volume);
            let is_muted = vol_level == VolumeIconLevel::Muted;
            let mute_tip = if is_muted {
                "Bật tiếng"
            } else {
                "Tắt tiếng"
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
                    icons::paint_volume_icon_level(painter, center, 18.0 * scale, vol_level, fg);
                },
            );
            if theme.classic.controls.volume_on_hover {
                let zone = if slider_rect != Rect::NOTHING {
                    mute_resp.rect.union(slider_rect)
                } else {
                    mute_resp.rect
                };
                ui.ctx().data_mut(|d| {
                    d.insert_temp(vol_zone_id, zone);
                    d.insert_temp(vol_drag_id, slider_dragging);
                });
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
                    .font(theme.mono(11.5))
                    .color(theme.on_surface_variant),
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
        icons::paint_next_icon(ui.painter(), c, 22.0 * scale, fg);
    } else {
        icons::paint_prev_icon(ui.painter(), c, 22.0 * scale, fg);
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
            queue: Vec::new(),
            queue_index: None,
            crossfade_ms: 2500,
            crossfade_style: CrossfadeStyle::Smooth,
            repeat_mode: RepeatMode::Off,
            shuffle_enabled: false,
            volume: 0.8,
            auto_radio_enabled: true,
            generation_id: 1,
            confirmed_generation_id: 1,
            active_voices: 0,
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
        assert_eq!(player_bar_fill(&bytm, 1.0).a(), (0.25_f32 * 255.0).round() as u8);

        let spicy = BongTheme::from_appearance(
            &AppearanceConfig {
                preset: PresetId::Spicy,
                ..Default::default()
            },
            None,
            Color32::WHITE,
            false,
        );
        assert_eq!(bar_edge(&spicy, false), (unorm_white(0.06), false));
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
            let pause_bars: Vec<Rect> = playing_out
                .shapes
                .iter()
                .filter_map(|cs| match &cs.shape {
                    egui::Shape::Rect(r)
                        if (r.rect.height() >= min_bar_h)
                            && r.rect.width() >= 4.0
                            && r.rect.width() <= 6.0 =>
                    {
                        Some(r.rect)
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(
                pause_bars.len(),
                2,
                "{preset:?} must draw 2 bold pause bars (>= {min_bar_h}px)"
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
            let has_triangle = paused_out.shapes.iter().any(|cs| match &cs.shape {
                egui::Shape::Path(path) => path.closed && path.points.len() == 3,
                _ => false,
            });
            assert!(has_triangle, "{preset:?} paused state must draw 3-point play triangle");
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
}
