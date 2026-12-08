use std::collections::HashSet;
use std::time::{Duration, Instant};

use bong::audio::AudioState;
use bong::models::{RepeatMode, Track};
use egui::epaint::PathShape;
use egui::{
    Align, Color32, CornerRadius, CursorIcon, Frame, Layout, Margin, Rect, RichText, Sense, Stroke,
    UiBuilder, pos2, vec2,
};

use crate::ui::artwork::{ArtworkCache, paint_artwork_thumb};
use crate::ui::icons::{self, HeartAction};
use crate::ui::theme::BongTheme;
use crate::ui::track_row::clickable_artist_label;
use crate::ui::{MascotSlots, format_duration_ms};

pub const PLAYER_BAR_HEIGHT: f32 = 72.0;
pub const SEEK_LATCH_TIMEOUT: Duration = Duration::from_millis(1500);
const SEEK_IDLE_HEIGHT: f32 = 3.0;
const SEEK_HOVER_HEIGHT: f32 = 5.0;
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

/// Evaluates the zero-jump `pending_seek` latch and renders the `ytm-rs` full-width slim
/// seekbar flush along the very top edge of the Player Bar (`3px` idle -> `5px` on hover with
/// grab knob, interactive scrubbing across 100% viewport width).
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

    let left = bar_rect.left();
    let right = bar_rect.right().max(left + 1.0);
    let hit_rect = Rect::from_min_max(
        pos2(left, bar_rect.top()),
        pos2(right, (bar_rect.top() + SEEK_HIT_HEIGHT).min(bar_rect.bottom())),
    );
    let seek_id = ui.make_persistent_id("bong_top_edge_seekbar");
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

    let hover_t = ui
        .ctx()
        .animate_bool_with_time(seek_id.with("hover_t"), hovered_or_down, 0.12);
    let track_h = SEEK_IDLE_HEIGHT + (SEEK_HOVER_HEIGHT - SEEK_IDLE_HEIGHT) * hover_t;
    let track_rect = Rect::from_min_max(
        pos2(left, bar_rect.top()),
        pos2(right, bar_rect.top() + track_h),
    );

    let painter = ui.painter();
    painter.rect_filled(
        track_rect,
        CornerRadius::ZERO,
        theme.surface_container_highest,
    );

    if has_track && thumb_x > left + 0.5 {
        let active_rect = Rect::from_min_max(
            pos2(left, bar_rect.top()),
            pos2(thumb_x, bar_rect.top() + track_h),
        );
        painter.rect_filled(active_rect, CornerRadius::ZERO, theme.primary);
    }

    if has_track && hover_t > 0.02 {
        let knob_r = 6.2_f32 * hover_t;
        let knob_y = bar_rect.top() + track_h * 0.5;
        let clamped_x = thumb_x.clamp(left + knob_r, (right - knob_r).max(left));
        painter.circle_filled(pos2(clamped_x, knob_y), knob_r, theme.primary);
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
            let tip_y = (bar_rect.top() - pill_size.y * 0.5 - 6.0)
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
    play_morph_t: f32,
) -> PlayerBarActions {
    let mut actions = PlayerBarActions::default();

    let cur_track_id = state.active_track.as_ref().map(|t| t.id);
    if cur_track_id != latch.last_seek_track_id {
        latch.last_seek_track_id = cur_track_id;
        latch.clear();
    }

    // Span 100% of `ctx.screen_rect().width()` edge-to-edge at all window sizes and DPI scales
    // (fixes maximized bottom-right clipping / dead black gap).
    let screen = ui.ctx().screen_rect();
    let panel_top = ui.max_rect().top();
    let bar_h = ui.max_rect().height().max(PLAYER_BAR_HEIGHT);
    let bar_rect = Rect::from_min_max(
        pos2(screen.left(), panel_top),
        pos2(screen.right(), panel_top + bar_h),
    );
    ui.set_min_width(screen.width());
    ui.expand_to_include_rect(bar_rect);
    ui.painter().rect_filled(
        bar_rect,
        CornerRadius::ZERO,
        theme.panel_fill(theme.surface_container_low),
    );

    let has_track = state.active_track.is_some();
    let now = Instant::now();
    let (display_ms, seek_commit, seek_preview, _) =
        step_top_edge_seek_bar(ui, bar_rect, has_track, state, latch, theme, now);
    actions.seek_commit_ms = seek_commit;
    actions.seek_preview_ms = seek_preview;

    // Single clean horizontal row centered on one shared vertical midline (`~72px` tall).
    let row_rect = Rect::from_min_max(
        pos2(bar_rect.left() + 16.0, bar_rect.top() + SEEK_HOVER_HEIGHT),
        pos2(bar_rect.right() - 16.0, bar_rect.bottom()),
    );
    let row_w = row_rect.width().max(320.0);
    let center_w = 196.0_f32.min((row_w * 0.34).max(168.0));
    let center_left = (bar_rect.center().x - center_w * 0.5)
        .clamp(row_rect.left() + 170.0, (row_rect.right() - center_w - 220.0).max(row_rect.left()));
    let center_rect = Rect::from_min_max(
        pos2(center_left, row_rect.top()),
        pos2(center_left + center_w, row_rect.bottom()),
    );
    let left_rect = Rect::from_min_max(
        row_rect.min,
        pos2((center_rect.left() - 16.0).max(row_rect.left() + 80.0), row_rect.bottom()),
    );
    let right_rect = Rect::from_min_max(
        pos2((center_rect.right() + 16.0).min(row_rect.right() - 80.0), row_rect.top()),
        row_rect.max,
    );

    // LEFT ZONE: 44x44 cover (6px radius) + Title + clickable Artist + borderless Heart (600ms hold)
    ui.scope_builder(
        UiBuilder::new()
            .max_rect(left_rect)
            .layout(Layout::left_to_right(Align::Center)),
        |ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            let art_track = state
                .active_track
                .as_ref()
                .or(state.loading_track.as_ref());
            let art_rect = paint_artwork_thumb(
                ui,
                artwork,
                art_track.and_then(|t| t.artwork_url.as_deref()),
                art_track.and_then(|t| t.title.chars().next()),
                vec2(44.0, 44.0),
                CornerRadius::same(6),
                theme,
            );
            if art_track.is_some() {
                let art_resp = ui.interact(
                    art_rect,
                    ui.make_persistent_id("player_bar_cover_toggle"),
                    Sense::click(),
                );
                if art_resp.hovered() {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }
                let tip = if now_playing_open {
                    "Thu gọn Đang phát"
                } else {
                    "Mở Đang phát"
                };
                if art_resp.on_hover_text(tip).clicked() {
                    actions.toggle_now_playing = true;
                }
            }

            let heart_reserve = if state.active_track.is_some() { 38.0 } else { 0.0 };
            let text_w = (left_rect.width() - 44.0 - heart_reserve - 22.0).max(72.0);
            ui.vertical(|ui| {
                ui.set_max_width(text_w);
                ui.spacing_mut().item_spacing.y = 2.0;
                if let Some(ref track) = state.active_track {
                    ui.add(
                        egui::Label::new(
                            RichText::new(&track.title)
                                .strong()
                                .size(13.5)
                                .color(theme.on_surface),
                        )
                        .truncate()
                        .selectable(false),
                    );
                    if clickable_artist_label(ui, theme, &track.artist, 12.0).clicked() {
                        actions.open_artist =
                            Some((track.artist.clone(), track.permalink_url.clone()));
                    }
                } else if let Some(ref loading) = state.loading_track {
                    ui.add(
                        egui::Label::new(
                            RichText::new(&loading.title)
                                .strong()
                                .size(13.5)
                                .color(theme.on_surface),
                        )
                        .truncate()
                        .selectable(false),
                    );
                    if clickable_artist_label(ui, theme, &loading.artist, 12.0).clicked() {
                        actions.open_artist =
                            Some((loading.artist.clone(), loading.permalink_url.clone()));
                    }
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
                let (heart_act, _) = icons::borderless_heart_button(
                    ui,
                    ("player_bar_like", track.id),
                    liked,
                    vec2(28.0, 28.0),
                    15.5,
                    theme,
                );
                if matches!(heart_act, HeartAction::Like | HeartAction::Unlike) {
                    actions.toggle_like_track = Some(track.clone());
                }
            }
        },
    );

    // CENTER ZONE: Shuffle / Prev / Play-Pause / Next / Repeat centered on the shared midline
    ui.scope_builder(
        UiBuilder::new()
            .max_rect(center_rect)
            .layout(Layout::left_to_right(Align::Center)),
        |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let controls_w = 28.0 + 30.0 + 38.0 + 30.0 + 28.0 + 4.0 * 6.0;
            let lead = ((center_rect.width() - controls_w) * 0.5).max(0.0);
            if lead > 0.0 {
                ui.add_space(lead);
            }

            let shuf_bg = if state.shuffle_enabled {
                theme.primary_container
            } else {
                Color32::TRANSPARENT
            };
            let shuf_hover = if state.shuffle_enabled {
                theme.primary_container.linear_multiply(1.12)
            } else {
                theme.secondary_container
            };
            let shuf_tip = if state.shuffle_enabled {
                "Tắt phát ngẫu nhiên"
            } else {
                "Phát ngẫu nhiên"
            };
            if icons::icon_only_button(
                ui,
                vec2(28.0, 28.0),
                CornerRadius::same(14),
                shuf_bg,
                shuf_hover,
                Some(shuf_tip),
                |painter, center, hovered| {
                    let fg = if state.shuffle_enabled {
                        theme.primary
                    } else if hovered {
                        theme.on_surface
                    } else {
                        theme.on_surface_variant
                    };
                    icons::paint_shuffle_icon(painter, center, 15.0, fg);
                },
            )
            .clicked()
            {
                actions.toggle_shuffle = true;
            }

            if draw_circle_transport_btn(ui, theme, false, true)
                .on_hover_text("Bài trước")
                .clicked()
            {
                actions.prev = true;
            }

            let play_size = vec2(38.0, 38.0);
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
            let r = 19.0 + (12.0 - 19.0) * play_morph_t.clamp(0.0, 1.0);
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
                icons::paint_pause_icon(ui.painter(), c, 14.5, fg);
            } else {
                icons::paint_play_icon(ui.painter(), c, 14.5, fg);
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

            if draw_circle_transport_btn(ui, theme, true, true)
                .on_hover_text("Bài tiếp")
                .clicked()
            {
                actions.next = true;
            }

            let repeat_active = state.repeat_mode != RepeatMode::Off;
            let rep_bg = if repeat_active {
                theme.primary_container
            } else {
                Color32::TRANSPARENT
            };
            let rep_hover = if repeat_active {
                theme.primary_container.linear_multiply(1.12)
            } else {
                theme.secondary_container
            };
            let rep_tip = match state.repeat_mode {
                RepeatMode::Off => "Lặp lại: Tắt",
                RepeatMode::All => "Lặp lại: Tất cả",
                RepeatMode::One => "Lặp lại: Một bài",
            };
            if icons::icon_only_button(
                ui,
                vec2(28.0, 28.0),
                CornerRadius::same(14),
                rep_bg,
                rep_hover,
                Some(rep_tip),
                |painter, center, hovered| {
                    let fg = if repeat_active {
                        theme.primary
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
                },
            )
            .clicked()
            {
                actions.cycle_repeat = true;
            }
        },
    );

    // RIGHT ZONE: Time readout + Mute + Volume slim slider + Queue toggle + Now Playing toggle
    ui.scope_builder(
        UiBuilder::new()
            .max_rect(right_rect)
            .layout(Layout::right_to_left(Align::Center)),
        |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;

            let np_bg = if now_playing_open {
                theme.primary_container
            } else {
                theme.surface_container_high
            };
            let np_hover = if now_playing_open {
                theme.primary_container.linear_multiply(1.12)
            } else {
                theme.secondary_container
            };
            let np_tip = if now_playing_open {
                "Đóng Đang phát"
            } else {
                "Mở Đang phát"
            };
            if icons::icon_only_button(
                ui,
                vec2(30.0, 30.0),
                CornerRadius::same(12),
                np_bg,
                np_hover,
                Some(np_tip),
                |painter, center, hovered| {
                    let fg = if now_playing_open {
                        theme.primary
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
            let (q_rect, q_resp) = ui.allocate_exact_size(vec2(52.0, 30.0), Sense::click());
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
                theme.secondary_container,
                Some(mute_tip),
                |painter, center, hovered| {
                    let fg = if is_muted {
                        theme.primary
                    } else if hovered {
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

            if state.is_buffering || state.loading_track.is_some() {
                draw_status_pill(ui, theme, "Đang tải", theme.primary);
            }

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
        },
    );

    mascot_slots.above_player_rect = Some(Rect::from_min_max(
        pos2(
            (bar_rect.left() + rail_width).min(bar_rect.right()),
            bar_rect.top() - 40.0,
        ),
        pos2(bar_rect.right(), bar_rect.top()),
    ));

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
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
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

fn draw_status_pill(ui: &mut egui::Ui, theme: &BongTheme, text: &str, color: Color32) {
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
                            0.0,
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
                            0.0,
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
}
