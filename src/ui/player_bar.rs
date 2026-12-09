use std::collections::HashSet;
use std::time::{Duration, Instant};

use bong::audio::AudioState;
use bong::models::{RepeatMode, Track};
use egui::epaint::PathShape;
use egui::{
    Align, Color32, CornerRadius, CursorIcon, Layout, Rect, RichText, Sense, Stroke, UiBuilder,
    pos2, vec2,
};

use crate::ui::artwork::{ArtworkCache, paint_artwork_thumb};
use crate::ui::icons::{self, HeartAction};
use crate::ui::preset::{BarLayout, ClassicPreset, PlayButtonStyle, ProgressPlacement};
use crate::ui::theme::{BongTheme, medium, regular};
use crate::ui::{MascotSlots, format_duration_ms};

pub const PLAYER_BAR_HEIGHT: f32 = 72.0;
/// egui temp-memory key holding the Clarity mini disc angle in radians (written by `app.rs`).
pub const DISC_ANGLE_KEY: &str = "bong_clarity_disc_angle";
pub const SEEK_LATCH_TIMEOUT: Duration = Duration::from_millis(1500);
const SEEK_HIT_HEIGHT: f32 = 12.0;

#[derive(Debug, Default)]
pub struct SeekLatchState {
    pub seek_drag_ms: Option<u64>,
    pub pending_seek: Option<(u64, Instant)>,
    pub pending_seek_gen: u64,
    pub last_seek_track_id: Option<u64>,
    pub last_seek_prefetch: Option<(u64, Instant)>,
    pub pending_key_seek: Option<(u64, Instant)>,
}

impl SeekLatchState {
    pub fn clear(&mut self) {
        self.seek_drag_ms = None;
        self.pending_seek = None;
        self.pending_seek_gen = 0;
        self.last_seek_prefetch = None;
        self.pending_key_seek = None;
    }
}

#[derive(Debug, Default)]
pub struct PlayerBarActions {
    pub toggle_pause: bool,
    pub prev: bool,
    pub next: bool,
    pub toggle_shuffle: bool,
    pub cycle_repeat: bool,
    pub seek_commit_ms: Option<u64>,
    pub seek_preview_ms: Option<u64>,
    pub set_volume: Option<f32>,
    pub toggle_like_track: Option<Track>,
    pub open_artist: Option<(String, String)>,
    pub toggle_queue_drawer: bool,
    pub toggle_now_playing: bool,
}

/// Reusable custom M3E slim slider with strictly inset `thumb_r = 6.0` endpoints
/// so the track and active fill never protrude past the handle or container edge.
pub fn paint_slim_slider(
    ui: &mut egui::Ui,
    id: egui::Id,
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

/// Computes the centered/inset floating player bar rect for `player_bar_floating == true`.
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

/// Shared zero-jump `SeekLatchState` evaluation + pointer scrubbing + hover tooltip renderer.
#[allow(clippy::too_many_arguments)]
fn step_seek_interaction(
    ui: &mut egui::Ui,
    seek_id: egui::Id,
    hit_rect: Rect,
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

    let hover_t = crate::ui::theme::anim_bool_timed(
        ui.ctx(),
        seek_id.with("hover_t"),
        hovered_or_down,
        theme.scaled_anim_secs(0.12),
    );
    let (track_rect, track_rounding) = calc_track_rect(hover_t);

    let base_prog = theme.classic.progress_color.unwrap_or(theme.primary);
    let active_color = base_prog.gamma_multiply(theme.classic.progress_alpha);

    let painter = ui.painter();
    painter.rect_filled(
        track_rect,
        track_rounding,
        if theme.classic.progress_color.is_some() && !theme.is_light {
            Color32::from_white_alpha(38)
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

    let show_knob = has_track
        && (theme.seek_knob_always || (theme.classic.progress_thumb && hover_t > 0.02));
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
            let tip_layer =
                egui::LayerId::new(egui::Order::Tooltip, egui::Id::new("bong_seek_hover_tip"));
            let tip_painter = ui.ctx().layer_painter(tip_layer);
            let font = egui::FontId::monospace(10.5);
            let galley = tip_painter.layout_no_wrap(tip_text, font, theme.on_surface);
            let pill_size = galley.size() + vec2(10.0, 4.0);
            let screen = ui.ctx().screen_rect();
            let tip_x = hx.clamp(
                screen.left() + pill_size.x * 0.5 + 4.0,
                (screen.right() - pill_size.x * 0.5 - 4.0).max(screen.left()),
            );
            let tip_y = (track_rect.top() - pill_size.y * 0.5 - 6.0)
                .max(screen.top() + pill_size.y * 0.5 + 2.0);
            let pill_rect = Rect::from_center_size(pos2(tip_x, tip_y), pill_size);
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

/// Evaluates the zero-jump `pending_seek` latch and renders the `ytm-rs` full-width slim
/// seekbar flush along the top or bottom edge of the Player Bar.
/// Returns `(display_ms, committed_seek_ms, held_preview_ms, hit_rect)`.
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

/// Renders an inline rounded-pill seekbar (used by `Better-YTM` `ProgressPlacement::AboveTransport`).
fn step_inline_pill_seek_bar(
    ui: &mut egui::Ui,
    slot_rect: Rect,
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

/// Better-YTM center stack: timestamp row on top, then a short (`frac` of the bar, 140..260px)
/// centered pill seekbar. Returns `(time_rect, seek_slot)`; transport sits below.
pub fn inline_center_stack(bar_w: f32, center_rect: Rect, frac: f32) -> (Rect, Rect) {
    let seek_w = (bar_w * frac).clamp(140.0, 260.0).min(center_rect.width());
    let left = center_rect.center().x - seek_w * 0.5;
    let time_rect = Rect::from_min_size(pos2(left, center_rect.top() + 3.0), vec2(seek_w, 14.0));
    let seek_slot = Rect::from_min_size(pos2(left, time_rect.bottom()), vec2(seek_w, 12.0));
    (time_rect, seek_slot)
}

/// Subtle bar edge `(color, suppressed)`: `white(0.06)` Dark / `black(0.06)` Light, and no edge
/// at all over Now Playing for presets with `bar_np_no_edge`.
pub fn bar_edge(theme: &BongTheme, now_playing_open: bool) -> (Color32, bool) {
    let col = if theme.is_light {
        Color32::from_black_alpha(15)
    } else {
        Color32::from_white_alpha(15)
    };
    (col, theme.classic.bar_np_no_edge && now_playing_open)
}

/// Translucent or solid bar shading driven by active preset, `glass_on`, and `is_light`.
pub fn player_bar_fill(theme: &BongTheme, np_t: f32) -> Color32 {
    if theme.preset == crate::ui::theme::ThemePreset::LinuxRice {
        return theme.panel_fill(theme.surface_container_low);
    }
    if !theme.glass_on && theme.classic.bar_alpha > 0.0 {
        return theme.classic.bar_color.unwrap_or(theme.surface_container);
    }
    let base = theme.classic.bar_color.unwrap_or(if theme.is_light {
        theme.surface_container_low
    } else {
        Color32::BLACK
    });
    let base_a = match theme.classic.bar_alpha_np {
        Some(np_alpha) => {
            let t = np_t.clamp(0.0, 1.0);
            (theme.classic.bar_alpha + (np_alpha - theme.classic.bar_alpha) * t).clamp(0.0, 1.0)
                * 255.0
        }
        None => theme.classic.bar_alpha.clamp(0.0, 1.0) * 255.0,
    };
    let a = if base_a <= 1.0 {
        0
    } else if theme.classic.bar_alpha_np.is_some() {
        base_a.round() as u8
    } else {
        (base_a - 25.0 * np_t.clamp(0.0, 1.0))
            .clamp(0.0, 255.0)
            .round() as u8
    };
    Color32::from_rgba_unmultiplied(base.r(), base.g(), base.b(), a)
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
        egui::Id::new("now-playing-overlay"),
        now_playing_open,
        theme.scaled_anim_secs(0.28),
    );
    if theme.classic.player_bar_floating {
        // Multi-layer soft drop shadow; presets with `bar_shadow` get the stronger lift.
        let [dy, blur, alpha] = theme.classic.bar_shadow.unwrap_or([6.0, 20.0, 0.36]);
        let k = if theme.is_light { 0.35 } else { 1.0 };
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
    ui.painter()
        .rect_filled(bar_rect, bar_rounding, player_bar_fill(theme, np_t));
    let (edge_col, no_edge) = bar_edge(theme, now_playing_open);
    if no_edge {
        // `bar_np_no_edge` over Now Playing: no outline.
    } else if theme.classic.player_bar_floating {
        ui.painter().rect_stroke(
            bar_rect,
            bar_rounding,
            Stroke::new(1.0_f32, edge_col),
            egui::StrokeKind::Inside,
        );
    } else if theme.classic.bar_border {
        ui.painter().line_segment(
            [bar_rect.left_top(), bar_rect.right_top()],
            Stroke::new(1.0_f32, edge_col),
        );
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
            let center_w = 196.0_f32.min((row_w * 0.34).max(168.0));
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
            let transport_w = 190.0_f32.min((row_w * 0.28).max(168.0));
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
            let (inline_ms, seek_commit, seek_preview) =
                step_inline_pill_seek_bar(ui, seek_slot, has_track, state, latch, theme, now);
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
                egui::FontId::monospace(10.5),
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

    // Borderless: no box behind the title (Apple Music Refine). The art + text group is centered.
    let left_pad = if song_middle {
        let (t, s) = match state.active_track.as_ref().or(state.loading_track.as_ref()) {
            Some(tr) => (tr.title.as_str(), tr.artist.as_str()),
            None => ("Chưa phát bài nào", "Tìm kiếm để bắt đầu"),
        };
        let p = ui.painter();
        let tw = p
            .layout_no_wrap(t.to_owned(), medium(13.5), theme.on_surface)
            .size()
            .x
            .min(280.0);
        let sw = p
            .layout_no_wrap(s.to_owned(), regular(12.0), theme.on_surface)
            .size()
            .x
            .min(280.0);
        let heart = if state.active_track.is_some() { 36.0 } else { 0.0 };
        let group = art_dim + 12.0 + tw.max(sw) + heart;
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
            .data(|d| d.get_temp(egui::Id::new(DISC_ANGLE_KEY)))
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
    let heart_reserve = if state.active_track.is_some() { 36.0 } else { 0.0 };
    let max_text_w = (zone_rect.right() - text_left - heart_reserve - left_pad).clamp(64.0, 280.0);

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
        medium(13.5),
        title_color,
    );
    title_job.wrap = egui::text::TextWrapping {
        max_width: max_text_w,
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    let title_galley = ui.painter().layout_job(title_job);

    let mut sub_job = egui::text::LayoutJob::simple_singleline(
        sub_text.to_owned(),
        regular(sub_font_sz),
        theme.on_surface_variant,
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
            theme.on_surface_variant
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
        let heart_x = (text_left + stack_w + 6.0).min((zone_rect.right() - 30.0 - left_pad).max(text_left));
        let heart_slot = Rect::from_min_size(pos2(heart_x, mid_y - 15.0), vec2(30.0, 30.0));
        ui.scope_builder(
            UiBuilder::new()
                .max_rect(heart_slot)
                .layout(Layout::left_to_right(Align::Center)),
            |ui| {
                let (heart_act, _) = icons::borderless_heart_button(
                    ui,
                    ("player_bar_like", track.id),
                    liked,
                    vec2(30.0, 30.0),
                    19.0,
                    theme,
                );
                if matches!(heart_act, HeartAction::Like | HeartAction::Unlike) {
                    actions.toggle_like_track = Some(track.clone());
                }
            },
        );
    }
}

/// Clarity mini vinyl disc (black record, grooves, white label with a marker so rotation reads).
fn paint_mini_disc(painter: &egui::Painter, c: egui::Pos2, r: f32, angle: f32) {
    painter.circle_filled(c, r, Color32::from_rgb(0x12, 0x12, 0x14));
    for k in [0.86_f32, 0.72, 0.58] {
        painter.circle_stroke(c, r * k, Stroke::new(0.8_f32, Color32::from_white_alpha(18)));
    }
    painter.circle_stroke(c, r, Stroke::new(1.0_f32, Color32::from_white_alpha(36)));
    painter.circle_filled(c, r * 0.32, Color32::from_gray(0xE6));
    let dir = egui::Vec2::angled(angle);
    painter.circle_filled(c + dir * r * 0.18, r * 0.07, Color32::from_gray(0x30));
    painter.circle_filled(c, r * 0.06, Color32::from_rgb(0x12, 0x12, 0x14));
}

fn render_transport_zone(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    state: &AudioState,
    has_track: bool,
    zone_rect: Rect,
    actions: &mut PlayerBarActions,
) {
    let hover_pill = if theme.is_light {
        Color32::from_black_alpha(18)
    } else {
        Color32::from_white_alpha(24)
    };
    let active_fg = if theme.accent_controls {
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
            let controls_w = 28.0 + 30.0 + 40.0 + 30.0 + 28.0 + 4.0 * 6.0;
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
            if icons::icon_only_button(
                ui,
                vec2(28.0, 28.0),
                CornerRadius::same(14),
                Color32::TRANSPARENT,
                hover_pill,
                Some(shuf_tip),
                |painter, center, hovered| {
                    let fg = if state.shuffle_enabled {
                        active_fg
                    } else if hovered {
                        theme.on_surface
                    } else {
                        theme.on_surface_variant
                    };
                    icons::paint_shuffle_icon(painter, center, 15.0, fg);
                    if state.shuffle_enabled {
                        painter.circle_filled(center + vec2(0.0, 11.0), 1.5, active_fg);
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
            let play_size = vec2(40.0, 40.0);
            let (play_rect, play_resp) = ui.allocate_exact_size(
                play_size,
                if has_track {
                    Sense::click()
                } else {
                    Sense::hover()
                },
            );
            let play_hovered = has_track && play_resp.hovered();
            if play_hovered {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }

            let c = play_rect.center();
            let fg = match theme.classic.play_button {
                PlayButtonStyle::Ghost => {
                    let outline = if theme.accent_controls && (has_track || buffering) {
                        theme.primary.gamma_multiply(if play_hovered { 0.70 } else { 0.45 })
                    } else {
                        theme.on_surface.gamma_multiply(if play_hovered { 0.24 } else { 0.12 })
                    };
                    ui.painter().circle_stroke(c, 18.0, Stroke::new(1.2_f32, outline));
                    if has_track || buffering {
                        active_fg
                    } else {
                        theme.on_surface_variant
                    }
                }
                PlayButtonStyle::Filled => {
                    if theme.accent_controls && (has_track || buffering) {
                        let fill = if play_hovered {
                            theme.primary.linear_multiply(1.08)
                        } else {
                            theme.primary
                        };
                        ui.painter().circle_filled(c, 18.5, fill);
                        theme.on_primary
                    } else {
                        if play_hovered {
                            ui.painter().circle_filled(c, 19.0, hover_pill);
                        }
                        if has_track || buffering {
                            theme.on_surface
                        } else {
                            theme.on_surface_variant
                        }
                    }
                }
                PlayButtonStyle::Bare => {
                    if play_hovered {
                        ui.painter().circle_filled(c, 18.0, hover_pill);
                    }
                    if has_track || buffering {
                        active_fg
                    } else {
                        theme.on_surface_variant
                    }
                }
            };

            if buffering {
                let angle = ui.input(|i| i.time) as f32 * 6.0;
                let radius = 9.0_f32;
                let pts: Vec<egui::Pos2> = (0..=20)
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
                icons::paint_pause_icon(ui.painter(), c, 20.0, fg);
            } else {
                icons::paint_play_icon(ui.painter(), c, 20.0, fg);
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
            if icons::icon_only_button(
                ui,
                vec2(28.0, 28.0),
                CornerRadius::same(14),
                Color32::TRANSPARENT,
                hover_pill,
                Some(rep_tip),
                |painter, center, hovered| {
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
                        15.0,
                        state.repeat_mode,
                        fg,
                    );
                    if repeat_active {
                        painter.circle_filled(center + vec2(0.0, 11.0), 1.5, active_fg);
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
    let hover_pill = if theme.is_light {
        Color32::from_black_alpha(18)
    } else {
        Color32::from_white_alpha(24)
    };
    let active_fg = if theme.accent_controls {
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
            if icons::icon_only_button(
                ui,
                vec2(30.0, 30.0),
                CornerRadius::same(15),
                Color32::TRANSPARENT,
                hover_pill,
                Some(np_tip),
                |painter, center, hovered| {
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
                        15.0,
                        now_playing_open,
                        fg,
                    );
                },
            )
            .clicked()
            {
                actions.toggle_now_playing = true;
            }

            let q_count = state.queue.len();
            let count_label = if q_count > 99 {
                "99+".to_string()
            } else {
                q_count.to_string()
            };
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                if q_count > 0 {
                    ui.add(
                        egui::Label::new(
                            RichText::new(count_label)
                                .monospace()
                                .size(10.5)
                                .color(theme.on_surface_variant),
                        )
                        .selectable(false),
                    );
                }
                if icons::icon_only_button(
                    ui,
                    vec2(30.0, 30.0),
                    CornerRadius::same(15),
                    Color32::TRANSPARENT,
                    hover_pill,
                    Some("Hàng đợi"),
                    |painter, center, hovered| {
                        let fg = if queue_drawer_open {
                            active_fg
                        } else if hovered {
                            theme.on_surface
                        } else {
                            theme.on_surface_variant
                        };
                        icons::paint_queue_icon(painter, center, 15.0, fg);
                    },
                )
                .clicked()
                {
                    actions.toggle_queue_drawer = true;
                }
            });

            let mut vol_pct = (state.volume * 100.0).round();
            if paint_slim_slider(
                ui,
                egui::Id::new("bong_bar_vol_slider"),
                &mut vol_pct,
                0.0..=100.0,
                78.0,
                theme,
            )
            .changed()
            {
                actions.set_volume = Some((vol_pct / 100.0).clamp(0.0, 1.0));
            }

            let is_muted = state.volume <= 0.001;
            let mute_tip = if is_muted {
                "Bật tiếng"
            } else {
                "Tắt tiếng"
            };
            if icons::icon_only_button(
                ui,
                vec2(26.0, 26.0),
                CornerRadius::same(13),
                Color32::TRANSPARENT,
                hover_pill,
                Some(mute_tip),
                |painter, center, hovered| {
                    let fg = if is_muted || hovered {
                        theme.on_surface
                    } else {
                        theme.on_surface_variant
                    };
                    icons::paint_volume_icon(painter, center, 15.0, is_muted, fg);
                },
            )
            .clicked()
            {
                let mem_id = egui::Id::new("bong_bar_prev_volume");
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
                    .monospace()
                    .size(11.5)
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
        vec2(30.0, 30.0),
        if enabled { Sense::click() } else { Sense::hover() },
    );
    if resp.hovered() && enabled {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        ui.painter().circle_filled(rect.center(), 14.0, hover_pill);
    }
    let fg = theme.on_surface;
    let c = rect.center();
    if is_next {
        let pts = vec![
            c + vec2(-5.5, -5.5),
            c + vec2(3.5, 0.0),
            c + vec2(-5.5, 5.5),
        ];
        ui.painter().add(PathShape::convex_polygon(pts, fg, Stroke::NONE));
        ui.painter().rect_filled(
            Rect::from_center_size(c + vec2(5.2, 0.0), vec2(2.2, 10.5)),
            CornerRadius::same(1),
            fg,
        );
    } else {
        let pts = vec![
            c + vec2(5.5, -5.5),
            c + vec2(-3.5, 0.0),
            c + vec2(5.5, 5.5),
        ];
        ui.painter().add(PathShape::convex_polygon(pts, fg, Stroke::NONE));
        ui.painter().rect_filled(
            Rect::from_center_size(c + vec2(-5.2, 0.0), vec2(2.2, 10.5)),
            CornerRadius::same(1),
            fg,
        );
    }
    resp
}

#[cfg(test)]
mod tests {
    #[test]
    fn player_bar_fill_is_translucent() {
        let t = crate::ui::theme::BongTheme::from_preset(crate::ui::theme::ThemePreset::BongWarm);
        assert_eq!(super::player_bar_fill(&t, 1.0).a(), 115);
        assert_eq!(super::player_bar_fill(&t, 0.0).a(), 140);
    }

    use std::collections::HashSet;

    use bong::audio::AudioState;
    use bong::models::{CrossfadeStyle, RepeatMode};

    use super::{
        PLAYER_BAR_HEIGHT, SeekLatchState, paint_slim_slider, render_player_bar,
    };
    use crate::ui::MascotSlots;
    use crate::ui::artwork::ArtworkCache;
    use crate::ui::theme::{BongTheme, ThemePreset};

    fn sample_audio_state() -> AudioState {
        AudioState {
            is_playing: false,
            is_buffering: false,
            is_crossfading: false,
            next_ready: false,
            position_ms: 0,
            duration_ms: 180_000,
            active_track: None,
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
    fn paint_slim_slider_updates_value_within_inset_bounds() {
        let ctx = egui::Context::default();
        let theme = BongTheme::from_preset(ThemePreset::BongWarm);
        let mut val = 20.0_f32;
        let mut slider_rect = egui::Rect::NOTHING;

        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let resp = paint_slim_slider(
                    ui,
                    egui::Id::new("test_slim_slider"),
                    &mut val,
                    0.0..=100.0,
                    92.0,
                    &theme,
                );
                slider_rect = resp.rect;
            });
        });

        assert!((slider_rect.width() - 92.0).abs() < 0.01);

        let mid_pos = slider_rect.center();
        let press_mid = egui::RawInput {
            events: vec![
                egui::Event::PointerMoved(mid_pos),
                egui::Event::PointerButton {
                    pos: mid_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            ..Default::default()
        };
        let mut changed_mid = false;
        let _ = ctx.run(press_mid, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let resp = paint_slim_slider(
                    ui,
                    egui::Id::new("test_slim_slider"),
                    &mut val,
                    0.0..=100.0,
                    92.0,
                    &theme,
                );
                changed_mid = resp.changed();
            });
        });
        assert!(changed_mid);
        assert!((val - 50.0).abs() < 1.5, "expected ~50.0, got {val}");

        let past_right = egui::pos2(slider_rect.right() + 20.0, slider_rect.center().y);
        let drag_right = egui::RawInput {
            events: vec![egui::Event::PointerMoved(past_right)],
            ..Default::default()
        };
        let _ = ctx.run(drag_right, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                paint_slim_slider(
                    ui,
                    egui::Id::new("test_slim_slider"),
                    &mut val,
                    0.0..=100.0,
                    92.0,
                    &theme,
                );
            });
        });
        assert!((val - 100.0).abs() < 0.01, "expected clamp 100.0, got {val}");
    }

    #[test]
    fn player_bar_spans_full_screen_width_edge_to_edge_at_1920px_with_single_row() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let ctx = egui::Context::default();
        crate::ui::theme::configure_vietnamese_fonts(&ctx);
        let theme = BongTheme::from_preset(ThemePreset::BongWarm);
        theme.apply(&ctx);
        let mut state = sample_audio_state();
        state.active_track = Some(bong::models::Track {
            id: 99,
            title: "Maximized Parity Track".into(),
            artist: "Nghệ sĩ Demo".into(),
            duration_ms: 210_000,
            artwork_url: None,
            waveform_url: None,
            permalink_url: "https://soundcloud.com/demo/track".into(),
            transcodings: Vec::new(),
        });
        let liked = HashSet::new();
        let mut mascot_slots = MascotSlots::default();
        let mut latch = SeekLatchState::default();

        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1920.0, 1080.0));
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                egui::TopBottomPanel::bottom("test_player_bar_1920")
                    .exact_height(PLAYER_BAR_HEIGHT)
                    .show_separator_line(false)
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

        let full_bg = out
            .shapes
            .iter()
            .find_map(|cs| match &cs.shape {
                egui::Shape::Rect(r)
                    if (r.rect.left() - 0.0).abs() < 0.5
                        && (r.rect.right() - 1920.0).abs() < 0.5
                        && (r.rect.height() - PLAYER_BAR_HEIGHT).abs() < 1.5 =>
                {
                    Some(r.rect)
                }
                _ => None,
            })
            .expect("player bar background must span 100% of 1920px screen width");
        assert!((full_bg.width() - 1920.0).abs() < 0.5);

        // Top-edge full-width seek track must span 0..=1920px flush at bar top.
        let seek_track = out
            .shapes
            .iter()
            .find_map(|cs| match &cs.shape {
                egui::Shape::Rect(r)
                    if (r.rect.width() - 1920.0).abs() < 0.5
                        && (r.rect.top() - full_bg.top()).abs() < 0.5
                        && (2.5..=5.5).contains(&r.rect.height()) =>
                {
                    Some(r.rect)
                }
                _ => None,
            })
            .expect("top-edge slim seekbar must span full 1920px width flush at top edge");
        assert!((seek_track.right() - 1920.0).abs() < 0.5);
    }

    #[test]
    fn render_player_bar_records_above_player_mascot_slot_height_in_band() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let ctx = egui::Context::default();
        crate::ui::theme::configure_vietnamese_fonts(&ctx);
        let theme = BongTheme::from_preset(ThemePreset::BongWarm);
        let state = sample_audio_state();
        let liked = HashSet::new();
        let mut mascot_slots = MascotSlots::default();
        let mut latch = SeekLatchState::default();

        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024.0, 640.0));
        let rail_width = 68.0_f32;
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                egui::TopBottomPanel::bottom("test_player_bar")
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
                            rail_width,
                            &mut mascot_slots,
                            &mut latch,
                        );
                    });
            },
        );

        let slot = mascot_slots
            .above_player_rect
            .expect("above_player_rect must be populated");
        assert!(
            (36.0..=44.0).contains(&slot.height()),
            "expected slot height in 36..=44px, got {}",
            slot.height()
        );
        assert!(
            slot.left() >= rail_width - 1.0,
            "expected slot left inset by rail_width ({rail_width}), got {}",
            slot.left()
        );
        assert!(slot.width() > 200.0);
    }

    #[test]
    fn player_bar_empty_body_click_toggles_now_playing_without_stealing_button_clicks() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let ctx = egui::Context::default();
        crate::ui::theme::configure_vietnamese_fonts(&ctx);
        let theme = BongTheme::from_preset(ThemePreset::BongWarm);
        theme.apply(&ctx);

        let mut state = sample_audio_state();
        state.active_track = Some(bong::models::Track {
            id: 7,
            title: "Bông".into(),
            artist: "Đen".into(),
            duration_ms: 200_000,
            artwork_url: None,
            waveform_url: None,
            permalink_url: "https://soundcloud.com/den/bong".into(),
            transcodings: Vec::new(),
        });
        state.is_playing = true;
        let liked = HashSet::new();
        let mut mascot_slots = MascotSlots::default();
        let mut latch = SeekLatchState::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 720.0));

        // Frame 0: warm layout.
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                egui::TopBottomPanel::bottom("test_pb_clicks")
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

        let click_at = |ctx: &egui::Context,
                        pos: egui::Pos2,
                        artwork: &mut ArtworkCache,
                        slots: &mut MascotSlots,
                        latch: &mut SeekLatchState|
         -> super::PlayerBarActions {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events: vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed: true,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ctx| {
                    egui::TopBottomPanel::bottom("test_pb_clicks")
                        .exact_height(PLAYER_BAR_HEIGHT)
                        .frame(egui::Frame::NONE)
                        .show(ctx, |ui| {
                            render_player_bar(
                                ui, &theme, &state, &liked, artwork, false, false, 200.0, slots,
                                latch,
                            );
                        });
                },
            );
            let mut act = super::PlayerBarActions::default();
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events: vec![egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    }],
                    ..Default::default()
                },
                |ctx| {
                    act = egui::TopBottomPanel::bottom("test_pb_clicks")
                        .exact_height(PLAYER_BAR_HEIGHT)
                        .frame(egui::Frame::NONE)
                        .show(ctx, |ui| {
                            render_player_bar(
                                ui, &theme, &state, &liked, artwork, false, false, 200.0, slots,
                                latch,
                            )
                        })
                        .inner;
                },
            );
            act
        };

        // 1) Click empty space between short title/Heart and center transport (x = 340, y = 686).
        let empty_act = click_at(
            &ctx,
            egui::pos2(340.0, 686.0),
            &mut artwork,
            &mut mascot_slots,
            &mut latch,
        );
        assert!(
            empty_act.toggle_now_playing,
            "clicking empty Player Bar body must toggle Now Playing"
        );
        assert!(!empty_act.toggle_pause);

        // 2) Click center Play/Pause button (x = 640, y = 686) -> must pause without toggling Now Playing.
        let play_act = click_at(
            &ctx,
            egui::pos2(640.0, 686.0),
            &mut artwork,
            &mut mascot_slots,
            &mut latch,
        );
        assert!(play_act.toggle_pause);
        assert!(
            !play_act.toggle_now_playing,
            "clicking Play/Pause must not trigger background Now Playing toggle"
        );
    }

    #[test]
    fn player_bar_buffering_renders_inline_play_arc_without_status_pill_and_settles_to_zero_hz() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let ctx = egui::Context::default();
        crate::ui::theme::configure_vietnamese_fonts(&ctx);
        let theme = BongTheme::from_preset(ThemePreset::BongWarm);
        theme.apply(&ctx);

        let mut state = sample_audio_state();
        state.is_playing = false;
        state.is_buffering = true;
        let liked = HashSet::new();
        let mut mascot_slots = MascotSlots::default();
        let mut latch = SeekLatchState::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 720.0));

        let buf_out = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.5),
                ..Default::default()
            },
            |ctx| {
                egui::TopBottomPanel::bottom("test_buf_bar")
                    .exact_height(PLAYER_BAR_HEIGHT)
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

        let has_dang_tai_text = buf_out.shapes.iter().any(|cs| match &cs.shape {
            egui::Shape::Text(t) => t.galley.job.text.contains("Đang tải"),
            _ => false,
        });
        assert!(
            !has_dang_tai_text,
            "Player Bar must never render a 'Đang tải' status pill"
        );

        let arc_shape = buf_out.shapes.iter().find_map(|cs| match &cs.shape {
            egui::Shape::Path(p)
                if !p.closed && p.points.len() == 21 && (p.stroke.width - 2.5).abs() < 1e-3 =>
            {
                Some(p)
            }
            _ => None,
        });
        assert!(
            arc_shape.is_some(),
            "buffering Play/Pause button must emit the 20-segment (21-point) stroke=2.5 open arc"
        );
        assert!(
            buf_out.viewport_output[&egui::ViewportId::ROOT].repaint_delay
                <= std::time::Duration::from_millis(33),
            "buffering arc must request ~33ms repaint"
        );

        // Clearing `is_buffering` restores paused Play icon and 0 Hz idle repaint.
        state.is_buffering = false;
        let idle_out = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(1.0),
                ..Default::default()
            },
            |ctx| {
                egui::TopBottomPanel::bottom("test_buf_bar")
                    .exact_height(PLAYER_BAR_HEIGHT)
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
        let still_has_arc = idle_out.shapes.iter().any(|cs| {
            matches!(
                &cs.shape,
                egui::Shape::Path(p) if !p.closed && p.points.len() == 21
            )
        });
        assert!(!still_has_arc, "buffering arc must disappear once buffering finishes");
        assert_eq!(
            idle_out.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
            std::time::Duration::MAX,
            "paused non-buffering Player Bar must settle to 0 Hz idle"
        );
    }

    #[test]
    fn floating_bar_rect_centers_max_width_and_better_ytm_renders_headlessly() {
        use super::compute_floating_bar_rect;
        use crate::ui::preset::{AppearanceConfig, PresetId};
        use egui::{Color32, CornerRadius};
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1920.0, 1080.0));
        let at_rect = compute_floating_bar_rect(screen, &PresetId::AppleMusicRefine.spec());
        assert!((at_rect.width() - 1200.0).abs() < 0.5);
        assert!((at_rect.center().x - 960.0).abs() < 0.5);
        assert!((at_rect.bottom() - (1080.0 - 20.0)).abs() < 0.5);

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let ctx = egui::Context::default();
        crate::ui::theme::configure_vietnamese_fonts(&ctx);
        let cfg = AppearanceConfig {
            preset: PresetId::BetterYtm,
            ..Default::default()
        };
        let theme = BongTheme::from_appearance(&cfg, None, Color32::WHITE, false);
        theme.apply(&ctx);
        let mut state = sample_audio_state();
        state.active_track = Some(bong::models::Track {
            id: 42,
            title: "Better-YTM Track".into(),
            artist: "Nghệ sĩ Test".into(),
            duration_ms: 195_000,
            artwork_url: None,
            waveform_url: None,
            permalink_url: "https://soundcloud.com/test/bytm".into(),
            transcodings: Vec::new(),
        });
        let liked = HashSet::new();
        let mut mascot_slots = MascotSlots::default();
        let mut latch = SeekLatchState::default();
        let float_rect = compute_floating_bar_rect(screen, &theme.classic);

        let mut out = egui::FullOutput::default();
        for _ in 0..2 {
            out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ctx| {
                    egui::Area::new(egui::Id::new("test_floating_bar"))
                        .fixed_pos(float_rect.min)
                        .default_size(float_rect.size())
                        .constrain(false)
                        .fade_in(false)
                        .show(ctx, |ui| {
                            ui.set_min_size(float_rect.size());
                            ui.set_max_size(float_rect.size());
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
        let has_pill = out.shapes.iter().any(|cs| match &cs.shape {
            egui::Shape::Rect(r) => {
                (r.rect.width() - float_rect.width()).abs() < 1.0
                    && r.corner_radius == CornerRadius::same(theme.classic.bar_radius)
            }
            _ => false,
        });
        assert!(has_pill, "floating player bar must render floating pill rect");
    }

    #[test]
    fn better_ytm_stack_is_centered_20pct_with_time_above_and_refine_bar_is_opaque() {
        use crate::ui::player_bar::{inline_center_stack, player_bar_fill};
        use crate::ui::preset::{AppearanceConfig, PresetId};
        use egui::{Color32, Rect, pos2, vec2};
        let center = Rect::from_min_size(pos2(300.0, 0.0), vec2(400.0, 83.0));
        let (time, seek) = inline_center_stack(1000.0, center, 0.20);
        assert!((seek.width() - 200.0).abs() < 0.5);
        assert!((seek.center().x - center.center().x).abs() < 0.5);
        assert!(time.bottom() <= seek.top() + 0.01);

        let theme_of = |preset| {
            let cfg = AppearanceConfig { preset, ..Default::default() };
            BongTheme::from_appearance(&cfg, None, Color32::WHITE, false)
        };
        let amr = theme_of(PresetId::AppleMusicRefine);
        assert!(player_bar_fill(&amr, 0.0).a() >= 216);
        assert!(player_bar_fill(&amr, 1.0).a() >= 216);
        assert_eq!(amr.classic.progress_color, Some(Color32::WHITE));
        assert_eq!(theme_of(PresetId::Clarity).classic.progress_color, Some(Color32::WHITE));
    }
}