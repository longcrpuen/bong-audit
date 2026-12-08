use std::collections::HashSet;
use std::f32::consts::TAU;
use std::time::{Duration, Instant};

use bong::audio::AudioState;
use bong::models::Track;
use egui::epaint::PathShape;
use egui::{
    Align, CornerRadius, CursorIcon, Frame, Layout, Margin, Rect, RichText, Sense, Stroke, pos2,
    vec2,
};

use crate::ui::artwork::{ArtworkCache, paint_artwork_thumb};
use crate::ui::format_duration_ms;
use crate::ui::icons;
use crate::ui::theme::BongTheme;

pub const SEEK_LATCH_TIMEOUT: Duration = Duration::from_millis(1500);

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
    pub seek_commit_ms: Option<u64>,
    pub seek_preview_ms: Option<u64>,
    pub set_volume: Option<f32>,
    pub set_crossfade_ms: Option<u32>,
    pub toggle_like_track: Option<Track>,
    pub toggle_queue_drawer: bool,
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

/// Evaluates the zero-jump `pending_seek` latch and renders an M3E Wavy Progress Seek Bar
/// (animated sine wave while playing, flat when paused or `<= 10%` / `>= 95%`).
/// Returns `(display_ms, committed_seek_ms, held_preview_ms, rect)`.
#[allow(dead_code)]
pub fn step_wavy_seek_bar(
    ui: &mut egui::Ui,
    has_track: bool,
    state: &AudioState,
    latch: &mut SeekLatchState,
    wave_phase: f32,
    theme: &BongTheme,
    now: Instant,
) -> (u64, Option<u64>, Option<u64>, Rect) {
    step_seek_bar(ui, has_track, state, latch, wave_phase, theme, now, None)
}

/// Evaluates the zero-jump `pending_seek` latch and renders either the SoundCloud real
/// waveform seek bar (when `waveform` is present) or the M3E Wavy Progress fallback.
/// Returns `(display_ms, committed_seek_ms, held_preview_ms, rect)`.
#[allow(clippy::too_many_arguments)]
pub fn step_seek_bar(
    ui: &mut egui::Ui,
    has_track: bool,
    state: &AudioState,
    latch: &mut SeekLatchState,
    wave_phase: f32,
    theme: &BongTheme,
    now: Instant,
    waveform: Option<&[f32]>,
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

    let bars = waveform.filter(|b| !b.is_empty());
    let desired_w = ui.available_width().max(120.0);
    let (rect, seek_resp) = ui.allocate_exact_size(
        vec2(desired_w, 24.0),
        if has_track {
            Sense::click_and_drag()
        } else {
            Sense::hover()
        },
    );
    if has_track && (seek_resp.hovered() || seek_resp.is_pointer_button_down_on()) {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let handle_r = if has_track && bars.is_some() {
        2.0_f32
    } else {
        7.0_f32
    };
    let left = rect.left() + handle_r;
    let right = (rect.right() - handle_r).max(left + 1.0);
    let cy = rect.center().y;

    let mut active_ms = display_ms;
    let mut committed: Option<u64> = None;
    let mut preview_out: Option<u64> = None;

    if has_track {
        let pointer_held = seek_resp.is_pointer_button_down_on() || seek_resp.dragged();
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

    if has_track {
        if let Some(wave_bars) = bars {
            let hovered = seek_resp.hovered() || seek_resp.is_pointer_button_down_on();
            let hover_x = if hovered {
                ui.input(|i| i.pointer.hover_pos())
                    .map(|p| p.x.clamp(left, right))
            } else {
                None
            };

            let bar_w = 2.0_f32;
            let gap = 1.5_f32;
            let pitch = bar_w + gap;
            let num_bars = ((right - left + gap) / pitch).floor().max(1.0) as usize;
            let base_y = rect.top() + rect.height() * 0.70;
            let up_max = rect.height() * 0.64;
            let down_max = rect.height() * 0.24;

            let painter = ui.painter();
            for i in 0..num_bars {
                let x = left + i as f32 * pitch;
                if x + bar_w > right + 0.5 {
                    break;
                }
                let src_idx = ((i as f32 + 0.5) * wave_bars.len() as f32 / num_bars as f32)
                    .floor()
                    .clamp(0.0, (wave_bars.len() - 1) as f32) as usize;
                let amp = wave_bars[src_idx].clamp(0.08, 1.0);
                let bar_cx = x + bar_w * 0.5;
                let color = if bar_cx <= thumb_x {
                    if hover_x.is_some_and(|hx| hx < thumb_x && bar_cx > hx) {
                        theme.primary.gamma_multiply(0.75)
                    } else {
                        theme.primary
                    }
                } else if hover_x.is_some_and(|hx| bar_cx <= hx) {
                    theme.primary.gamma_multiply(0.45)
                } else {
                    theme.surface_container_highest
                };

                let top_rect = Rect::from_min_max(
                    pos2(x, base_y - amp * up_max),
                    pos2(x + bar_w, base_y - 0.5),
                );
                painter.rect_filled(top_rect, CornerRadius::same(1), color);

                let ref_rect = Rect::from_min_max(
                    pos2(x, base_y + 0.5),
                    pos2(x + bar_w, base_y + amp * down_max),
                );
                painter.rect_filled(ref_rect, CornerRadius::same(1), color.gamma_multiply(0.42));
            }

            let cursor_rect = Rect::from_center_size(
                pos2(thumb_x, rect.center().y),
                vec2(2.0, rect.height() - 2.0),
            );
            painter.rect_filled(cursor_rect, CornerRadius::same(1), theme.on_surface);

            if let Some(hx) = hover_x {
                let frac = ((hx - left) / (right - left)).clamp(0.0, 1.0);
                let hover_ms = ((duration_ms as f64) * f64::from(frac)).round() as u64;
                let tip_text = format_duration_ms(hover_ms);
                let tip_layer = egui::LayerId::new(
                    egui::Order::Tooltip,
                    egui::Id::new("bong_waveform_hover_tip"),
                );
                let tip_painter = ui.ctx().layer_painter(tip_layer);
                let font = egui::FontId::monospace(10.5);
                let galley =
                    tip_painter.layout_no_wrap(tip_text, font, theme.on_surface);
                let pill_size = galley.size() + vec2(10.0, 4.0);
                let screen = ui.ctx().screen_rect();
                let tip_x = hx.clamp(
                    screen.left() + pill_size.x * 0.5 + 4.0,
                    (screen.right() - pill_size.x * 0.5 - 4.0).max(screen.left()),
                );
                let tip_y = (rect.top() - pill_size.y * 0.5 - 4.0)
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

            return (active_ms, committed, preview_out, rect);
        }
    }

    // Paint wavy progress bar fallback.
    let painter = ui.painter();
    if thumb_x < right {
        painter.line_segment(
            [pos2(thumb_x, cy), pos2(right, cy)],
            Stroke::new(3.0_f32, theme.surface_container_high),
        );
    }

    if has_track && thumb_x > left + 1.0 {
        let active_len = thumb_x - left;
        let edge_amp = if !state.is_playing || progress <= 0.10 || progress >= 0.95 {
            0.0
        } else {
            let low_fade = ((progress - 0.10) / 0.04).clamp(0.0, 1.0);
            let high_fade = ((0.95 - progress) / 0.04).clamp(0.0, 1.0);
            2.6 * low_fade * high_fade
        };

        if edge_amp <= 0.05 {
            painter.line_segment(
                [pos2(left, cy), pos2(thumb_x, cy)],
                Stroke::new(3.2_f32, theme.primary),
            );
        } else {
            let segments = ((active_len / 4.5).ceil() as usize).clamp(12, 72);
            let mut pts = Vec::with_capacity(segments + 1);
            for i in 0..=segments {
                let f = i as f32 / segments as f32;
                let x = left + active_len * f;
                // Taper wave cleanly right before the thumb dot.
                let end_taper = (1.0 - f).min(0.12) / 0.12;
                let y = cy + edge_amp * end_taper * (x * 0.24 - wave_phase * TAU).sin();
                pts.push(pos2(x, y));
            }
            painter.add(PathShape::line(pts, Stroke::new(3.0_f32, theme.primary)));
        }
    }

    if has_track {
        let hovered = seek_resp.hovered() || seek_resp.is_pointer_button_down_on();
        let r = if hovered { 6.8 } else { 5.4 };
        painter.circle_filled(pos2(thumb_x, cy), r, theme.primary);
    }

    (active_ms, committed, preview_out, rect)
}

#[allow(clippy::too_many_arguments)]
pub fn render_player_bar(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    state: &AudioState,
    liked_ids: &HashSet<u64>,
    artwork: &mut ArtworkCache,
    active_waveform: Option<&[f32]>,
    queue_drawer_open: bool,
    latch: &mut SeekLatchState,
    play_morph_t: f32,
    wave_phase: f32,
) -> PlayerBarActions {
    let mut actions = PlayerBarActions::default();

    let cur_track_id = state.active_track.as_ref().map(|t| t.id);
    if cur_track_id != latch.last_seek_track_id {
        latch.last_seek_track_id = cur_track_id;
        latch.clear();
    }

    Frame::new()
        .fill(theme.surface_container_low)
        .stroke(Stroke::NONE)
        .inner_margin(Margin {
            left: 16,
            right: 12,
            top: 6,
            bottom: 6,
        })
        .show(ui, |ui| {
            let avail_w = ui.available_width();
            let right_w = 276.0_f32;
            let left_w = (avail_w * 0.26).clamp(190.0, 275.0);
            let center_w = (avail_w - left_w - right_w - 16.0).max(240.0);

            ui.horizontal_centered(|ui| {
                // LEFT: 48x48 rounded artwork + title/artist + vector heart
                ui.allocate_ui_with_layout(
                    vec2(left_w, 62.0),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        let art_track = state
                            .active_track
                            .as_ref()
                            .or(state.loading_track.as_ref());
                        paint_artwork_thumb(
                            ui,
                            artwork,
                            art_track.and_then(|t| t.artwork_url.as_deref()),
                            art_track.and_then(|t| t.title.chars().next()),
                            vec2(48.0, 48.0),
                            CornerRadius::same(10),
                            theme,
                        );

                        ui.add_space(2.0);
                        ui.vertical(|ui| {
                            ui.set_max_width((left_w - 94.0).max(86.0));
                            if let Some(ref track) = state.active_track {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&track.title)
                                            .strong()
                                            .size(13.5)
                                            .color(theme.on_surface),
                                    )
                                    .truncate(),
                                );
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&track.artist)
                                            .size(12.0)
                                            .color(theme.on_surface_variant),
                                    )
                                    .truncate(),
                                );
                            } else if let Some(ref loading) = state.loading_track {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&loading.title)
                                            .strong()
                                            .size(13.5)
                                            .color(theme.on_surface),
                                    )
                                    .truncate(),
                                );
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&loading.artist)
                                            .size(12.0)
                                            .color(theme.on_surface_variant),
                                    )
                                    .truncate(),
                                );
                            } else {
                                ui.label(
                                    RichText::new("Chưa phát bài nào")
                                        .size(13.5)
                                        .color(theme.on_surface_variant),
                                );
                                ui.label(
                                    RichText::new("Tìm kiếm để bắt đầu")
                                        .size(11.5)
                                        .color(theme.on_surface_variant),
                                );
                            }
                        });

                        if let Some(ref track) = state.active_track {
                            let liked = liked_ids.contains(&track.id);
                            let like_out = icons::like_button(
                                ui,
                                ("player_bar_like", track.id),
                                liked,
                                vec2(28.0, 28.0),
                                15.0,
                                theme.secondary_container,
                                theme,
                            );
                            if like_out.toggled {
                                actions.toggle_like_track = Some(track.clone());
                            }
                        }
                    },
                );

                // CENTER: Transport buttons + Squircle-Morph Play/Pause + Waveform/Wavy Seek Bar
                ui.allocate_ui_with_layout(
                    vec2(center_w, 62.0),
                    Layout::top_down(Align::Center),
                    |ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        let has_track = state.active_track.is_some();
                        ui.horizontal(|ui| {
                            let prev_resp = draw_circle_transport_btn(ui, theme, false, true);
                            if prev_resp.clicked() {
                                actions.prev = true;
                            }

                            // Squircle-morph Play/Pause button: 17px (pill/circle) paused <-> 10px playing
                            let play_size = vec2(40.0, 34.0);
                            let (play_rect, play_resp) = ui.allocate_exact_size(
                                play_size,
                                if has_track {
                                    Sense::click()
                                } else {
                                    Sense::hover()
                                },
                            );
                            if has_track && play_resp.hovered() {
                                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                            }
                            let r = 17.0 + (10.0 - 17.0) * play_morph_t.clamp(0.0, 1.0);
                            let bg = if !has_track {
                                theme.surface_container_high
                            } else if play_resp.hovered() {
                                theme.primary.linear_multiply(1.08)
                            } else {
                                theme.primary
                            };
                            let fg = if has_track {
                                theme.on_primary
                            } else {
                                theme.on_surface_variant
                            };
                            ui.painter()
                                .rect_filled(play_rect, CornerRadius::same(r.round() as u8), bg);
                            let c = play_resp.rect.center();
                            if state.is_playing {
                                icons::paint_pause_icon(ui.painter(), c, 14.0, fg);
                            } else {
                                icons::paint_play_icon(ui.painter(), c, 14.0, fg);
                            }
                            if has_track && play_resp.clicked() {
                                actions.toggle_pause = true;
                            }

                            let next_resp = draw_circle_transport_btn(ui, theme, true, true);
                            if next_resp.clicked() {
                                actions.next = true;
                            }

                            if state.is_buffering || state.loading_track.is_some() {
                                draw_status_pill(ui, theme, "Đang tải", theme.primary);
                            } else if state.is_crossfading {
                                draw_status_pill(ui, theme, "Auto-Mix", theme.primary);
                            } else if state.next_ready {
                                draw_status_pill(ui, theme, "[Next Ready]", theme.ready_badge);
                            }
                        });

                        ui.horizontal(|ui| {
                            let now = Instant::now();
                            let pre_pos = latch
                                .seek_drag_ms
                                .or_else(|| latch.pending_seek.map(|(ms, _)| ms))
                                .unwrap_or(state.position_ms)
                                .min(state.duration_ms.max(1));
                            ui.label(
                                RichText::new(format_duration_ms(if has_track {
                                    pre_pos
                                } else {
                                    0
                                }))
                                .monospace()
                                .size(11.5)
                                .color(theme.on_surface_variant),
                            );

                            let time_reserve = if state.duration_ms >= 3_600_000 {
                                132.0
                            } else {
                                108.0
                            };
                            let slider_w = (center_w - time_reserve).max(100.0);
                            let (_disp, commit, preview, _) = ui
                                .allocate_ui(vec2(slider_w, 24.0), |ui| {
                                    step_seek_bar(
                                        ui,
                                        has_track,
                                        state,
                                        latch,
                                        wave_phase,
                                        theme,
                                        now,
                                        active_waveform,
                                    )
                                })
                                .inner;
                            actions.seek_commit_ms = commit;
                            actions.seek_preview_ms = preview;

                            ui.label(
                                RichText::new(format_duration_ms(state.duration_ms))
                                    .monospace()
                                    .size(11.5)
                                    .color(theme.on_surface_variant),
                            );
                        });
                    },
                );

                // RIGHT: Volume + Auto-Mix slim sliders + Global Queue Drawer toggle button
                ui.allocate_ui_with_layout(
                    vec2(right_w, 62.0),
                    Layout::right_to_left(Align::Center),
                    |ui| {
                        let q_count = state.queue.len();
                        let count_label = if q_count > 99 {
                            "99+".to_string()
                        } else {
                            q_count.to_string()
                        };
                        let q_bg = if queue_drawer_open {
                            theme.primary_container
                        } else {
                            theme.surface_container_high
                        };
                        let q_hover = if queue_drawer_open {
                            theme.primary_container.linear_multiply(1.12)
                        } else {
                            theme.secondary_container
                        };
                        let q_fg = if queue_drawer_open {
                            theme.on_primary_container
                        } else {
                            theme.on_surface_variant
                        };
                        let (q_rect, q_resp) =
                            ui.allocate_exact_size(vec2(52.0, 36.0), Sense::click());
                        if q_resp.hovered() {
                            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                        }
                        ui.painter().rect_filled(
                            q_rect,
                            CornerRadius::same(14),
                            if q_resp.hovered() { q_hover } else { q_bg },
                        );
                        icons::paint_queue_icon(
                            ui.painter(),
                            pos2(q_rect.left() + 16.0, q_rect.center().y),
                            15.0,
                            q_fg,
                        );
                        ui.painter().text(
                            pos2(q_rect.right() - 10.0, q_rect.center().y),
                            egui::Align2::RIGHT_CENTER,
                            count_label,
                            egui::FontId::monospace(11.0),
                            if queue_drawer_open {
                                theme.primary
                            } else {
                                theme.on_surface
                            },
                        );
                        if q_resp.on_hover_text("Hàng đợi").clicked() {
                            actions.toggle_queue_drawer = true;
                        }

                        ui.add_space(10.0);

                        ui.allocate_ui_with_layout(
                            vec2(210.0, 48.0),
                            Layout::top_down(Align::Min),
                            |ui| {
                                ui.spacing_mut().item_spacing = vec2(6.0, 4.0);

                                ui.horizontal(|ui| {
                                    let mut vol_pct = (state.volume * 100.0).round();
                                    ui.allocate_ui_with_layout(
                                        vec2(52.0, 22.0),
                                        Layout::right_to_left(Align::Center),
                                        |ui| {
                                            let (v_rect, v_resp) = ui.allocate_exact_size(
                                                vec2(20.0, 20.0),
                                                Sense::hover(),
                                            );
                                            icons::paint_volume_icon(
                                                ui.painter(),
                                                v_rect.center(),
                                                15.0,
                                                vol_pct <= 0.0,
                                                theme.on_surface_variant,
                                            );
                                            v_resp.on_hover_text("Âm lượng");
                                        },
                                    );
                                    if paint_slim_slider(
                                        ui,
                                        egui::Id::new("bong_bar_vol_slider"),
                                        &mut vol_pct,
                                        0.0..=100.0,
                                        92.0,
                                        theme,
                                    )
                                    .changed()
                                    {
                                        actions.set_volume = Some((vol_pct / 100.0).clamp(0.0, 1.0));
                                    }
                                    ui.allocate_ui_with_layout(
                                        vec2(54.0, 22.0),
                                        Layout::right_to_left(Align::Center),
                                        |ui| {
                                            ui.label(
                                                RichText::new(format!("{vol_pct:>3.0}%"))
                                                    .monospace()
                                                    .size(11.0)
                                                    .color(theme.on_surface),
                                            );
                                        },
                                    );
                                });

                                ui.horizontal(|ui| {
                                    let mut xfade_f = state.crossfade_ms.min(8_000) as f32;
                                    ui.allocate_ui_with_layout(
                                        vec2(52.0, 22.0),
                                        Layout::right_to_left(Align::Center),
                                        |ui| {
                                            ui.label(
                                                RichText::new("Auto-Mix")
                                                    .size(11.0)
                                                    .color(theme.on_surface_variant),
                                            );
                                        },
                                    );
                                    if paint_slim_slider(
                                        ui,
                                        egui::Id::new("bong_bar_xfade_slider"),
                                        &mut xfade_f,
                                        0.0..=8000.0,
                                        92.0,
                                        theme,
                                    )
                                    .changed()
                                    {
                                        actions.set_crossfade_ms =
                                            Some(xfade_f.round() as u32);
                                    }
                                    ui.allocate_ui_with_layout(
                                        vec2(54.0, 22.0),
                                        Layout::right_to_left(Align::Center),
                                        |ui| {
                                            ui.label(
                                                RichText::new(format!(
                                                    "{:>4} ms",
                                                    xfade_f.round() as u32
                                                ))
                                                .monospace()
                                                .size(11.0)
                                                .color(theme.primary),
                                            );
                                        },
                                    );
                                });
                            },
                        );
                    },
                );
            });
        });

    actions
}

fn draw_circle_transport_btn(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    is_next: bool,
    enabled: bool,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(
        vec2(30.0, 30.0),
        if enabled { Sense::click() } else { Sense::hover() },
    );
    if resp.hovered() && enabled {
        ui.painter()
            .circle_filled(rect.center(), 14.0, theme.secondary_container);
    }
    let fg = if resp.hovered() {
        theme.on_surface
    } else {
        theme.on_surface_variant
    };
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

fn draw_status_pill(ui: &mut egui::Ui, theme: &BongTheme, text: &str, color: egui::Color32) {
    Frame::new()
        .fill(theme.secondary_container)
        .corner_radius(CornerRadius::same(10))
        .stroke(Stroke::NONE)
        .inner_margin(Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.label(RichText::new(text).monospace().size(11.0).color(color));
        });
}

#[cfg(test)]
mod tests {
    use super::paint_slim_slider;
    use crate::ui::theme::{BongTheme, ThemePreset};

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
}
