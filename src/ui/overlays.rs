use std::collections::HashSet;
use std::time::{Duration, Instant};

use bong::audio::AudioState;
use bong::models::Track;
use egui::{
    Align, Align2, Color32, CornerRadius, CursorIcon, Frame, Layout, Margin, Mesh, Order, Pos2,
    Rect, RichText, Sense, Shape, Stroke, UiBuilder, Vec2, pos2, vec2,
};

use crate::ui::WindowActions;
use crate::ui::artwork::{ArtworkCache, paint_artwork_thumb};
use crate::ui::format_duration_ms;
use crate::ui::icons::{self, HeartAction};
use crate::ui::shell::{NOTCH_FILL, NOTCH_TOTAL_W, handle_drag_response, lerp_color};
use crate::ui::theme::{BongTheme, ThemePreset, anim_bool_timed, display_font_id};
use crate::ui::track_row::{ViewsActions, clickable_artist_label};

const TOAST_DURATION: Duration = Duration::from_millis(4500);
const QUEUE_DRAWER_W: f32 = 340.0;
const QUEUE_DRAWER_ANIM_SECS: f32 = 0.25;
const NOW_PLAYING_ANIM_SECS: f32 = 0.28;
pub const NOW_PLAYING_CROSSFADE_SECS: f32 = 0.45;
const NOW_PLAYING_TOP_STRIP_H: f32 = 44.0;

pub fn ease_in_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Tracks previous track accent & cover art so Now Playing crossfades smoothly over `0.45s`
/// whenever the active track ID changes, settling to `0 Hz` once `blend >= 1.0`.
#[derive(Debug, Clone, Default)]
pub struct NowPlayingTransition {
    pub current_track_id: Option<u64>,
    pub current_cover_url: Option<String>,
    pub last_accent: Option<Color32>,
    pub prev_track_id: Option<u64>,
    pub prev_accent: Option<Color32>,
    pub prev_cover_url: Option<String>,
    pub art_changed_time: Option<f64>,
}

impl NowPlayingTransition {
    pub fn sync_idle(&mut self, cur_id: Option<u64>, cur_url: Option<&str>, accent: Color32) {
        self.current_track_id = cur_id;
        self.current_cover_url = cur_url.map(str::to_owned);
        self.last_accent = Some(accent);
        self.prev_track_id = None;
        self.prev_accent = None;
        self.prev_cover_url = None;
        self.art_changed_time = None;
    }

    pub fn step(
        &mut self,
        cur_id: Option<u64>,
        cur_url: Option<&str>,
        target_accent: Color32,
        now_secs: f64,
    ) -> (Color32, f32) {
        if cur_id != self.current_track_id {
            if self.current_track_id.is_some() && cur_id.is_some() {
                self.prev_track_id = self.current_track_id;
                self.prev_accent = Some(self.last_accent.unwrap_or(target_accent));
                self.prev_cover_url = self.current_cover_url.take();
                self.art_changed_time = Some(now_secs);
            }
            self.current_track_id = cur_id;
            self.current_cover_url = cur_url.map(str::to_owned);
        } else if self.current_cover_url.as_deref() != cur_url {
            self.current_cover_url = cur_url.map(str::to_owned);
        }

        let blend = if let Some(changed_at) = self.art_changed_time {
            let raw_t =
                ((now_secs - changed_at) as f32 / NOW_PLAYING_CROSSFADE_SECS).clamp(0.0, 1.0);
            if raw_t >= 1.0 {
                self.art_changed_time = None;
                self.prev_track_id = None;
                self.prev_accent = None;
                self.prev_cover_url = None;
                1.0
            } else {
                ease_in_out(raw_t)
            }
        } else {
            1.0
        };

        let blended = if blend < 1.0 {
            let from = self.prev_accent.unwrap_or(target_accent);
            lerp_color(from, target_accent, blend)
        } else {
            target_accent
        };
        self.last_accent = Some(blended);
        (blended, blend)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToastUndoAction {
    RestoreLike { track: Track, was_liked: bool },
}

#[derive(Debug, Default)]
pub struct ToastState {
    message: Option<String>,
    undo: Option<ToastUndoAction>,
    expires_at: Option<Instant>,
}

impl ToastState {
    pub fn show(
        &mut self,
        message: impl Into<String>,
        undo: Option<ToastUndoAction>,
        now: Instant,
    ) {
        self.message = Some(message.into());
        self.undo = undo;
        self.expires_at = Some(now + TOAST_DURATION);
    }

    pub fn clear(&mut self) {
        self.message = None;
        self.undo = None;
        self.expires_at = None;
    }

    pub fn is_visible(&self, now: Instant) -> bool {
        self.message.is_some() && self.expires_at.is_some_and(|exp| exp > now)
    }

    pub fn remaining(&self, now: Instant) -> Option<Duration> {
        self.message.as_ref()?;
        self.expires_at
            .and_then(|exp| (exp > now).then(|| exp.duration_since(now)))
    }
}

/// Renders the bottom floating snackbar toast with optional `"Hoàn tác"` undo button.
pub fn render_toast(
    ctx: &egui::Context,
    theme: &BongTheme,
    toast: &mut ToastState,
    player_bar_h: f32,
    now: Instant,
) -> Option<ToastUndoAction> {
    if !toast.is_visible(now) {
        toast.clear();
        return None;
    }

    let Some(msg) = toast.message.clone() else {
        toast.clear();
        return None;
    };
    let has_undo = toast.undo.is_some();
    let mut triggered_undo: Option<ToastUndoAction> = None;
    let mut dismiss = false;

    let screen = ctx.screen_rect();
    let max_toast_w = (screen.width() * 0.55)
        .clamp(280.0, 520.0)
        .min((screen.width() - 24.0).max(160.0));

    let undo_galley = has_undo.then(|| {
        ctx.fonts(|f| {
            f.layout_no_wrap(
                "Hoàn tác".to_string(),
                egui::FontId::proportional(12.5),
                theme.on_primary_container,
            )
        })
    });
    let undo_btn_size = undo_galley
        .as_ref()
        .map_or(Vec2::ZERO, |g| vec2(g.size().x.ceil() + 18.0, (g.size().y.ceil() + 10.0).max(24.0)));
    let close_btn_w = 24.0_f32;
    let pad_x = 14.0_f32;
    let pad_y = 8.0_f32;
    let gap = 10.0_f32;
    let chrome_w = pad_x * 2.0
        + gap
        + close_btn_w
        + if has_undo { gap + undo_btn_size.x } else { 0.0 };
    let max_msg_w = (max_toast_w - chrome_w).max(48.0);

    let mut msg_job = egui::text::LayoutJob::simple_singleline(
        msg,
        egui::FontId::proportional(13.0),
        theme.on_surface,
    );
    msg_job.wrap = egui::text::TextWrapping {
        max_width: max_msg_w,
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    let msg_galley = ctx.fonts(|f| f.layout_job(msg_job));
    let msg_w = msg_galley.size().x.ceil().min(max_msg_w);
    let inner_h = msg_galley.size().y.ceil().max(24.0).max(undo_btn_size.y);
    let toast_size = vec2((msg_w + chrome_w).min(max_toast_w), inner_h + pad_y * 2.0);
    let anchor_pos = pos2(screen.center().x, screen.bottom() - player_bar_h - 16.0);
    let toast_rect = Align2::CENTER_BOTTOM.anchor_size(anchor_pos, toast_size);

    let toast_painter = ctx.layer_painter(egui::LayerId::new(
        Order::Foreground,
        egui::Id::new("bong_toast_snackbar_gfx"),
    ));
    egui::Area::new(egui::Id::new("bong_toast_snackbar"))
        .order(Order::Foreground)
        .movable(false)
        .constrain(false)
        .default_size(toast_size)
        .fixed_pos(toast_rect.min)
        .show(ctx, |ui| {
            let (pill_rect, _) = ui.allocate_exact_size(toast_size, Sense::click());
            toast_painter.rect_filled(
                pill_rect,
                CornerRadius::same(16),
                theme.surface_container_highest,
            );
            let inner_rect = pill_rect.shrink2(vec2(pad_x, pad_y));
            ui.scope_builder(
                UiBuilder::new()
                    .max_rect(inner_rect)
                    .layout(Layout::left_to_right(Align::Center)),
                |ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    let (msg_rect, _) =
                        ui.allocate_exact_size(vec2(msg_w, msg_galley.size().y), Sense::empty());
                    toast_painter.galley(msg_rect.min, msg_galley, theme.on_surface);

                    if let Some(galley) = undo_galley {
                        let (btn_rect, btn_resp) =
                            ui.allocate_exact_size(undo_btn_size, Sense::click());
                        let hovered = btn_resp.hovered();
                        if hovered {
                            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                        }
                        let bg = if hovered {
                            theme.primary_container.linear_multiply(1.12)
                        } else {
                            theme.primary_container
                        };
                        toast_painter.rect_filled(btn_rect, CornerRadius::same(12), bg);
                        toast_painter.galley(
                            btn_rect.center() - galley.size() * 0.5,
                            galley,
                            theme.primary,
                        );
                        if btn_resp.clicked() {
                            triggered_undo = toast.undo.take();
                            dismiss = true;
                        }
                    }

                    let (close_rect, close_resp) =
                        ui.allocate_exact_size(vec2(close_btn_w, 24.0), Sense::click());
                    let close_hovered = close_resp.hovered();
                    if close_hovered {
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                        toast_painter.circle_filled(
                            close_rect.center(),
                            12.0,
                            theme.secondary_container,
                        );
                    }
                    let close_fg = if close_hovered {
                        theme.on_surface
                    } else {
                        theme.on_surface_variant
                    };
                    icons::paint_close_icon(&toast_painter, close_rect.center(), 10.0, close_fg);
                    if close_resp.on_hover_text("Đóng").clicked() {
                        dismiss = true;
                    }
                },
            );
        });

    if dismiss || triggered_undo.is_some() {
        toast.clear();
    }

    triggered_undo
}

/// Renders the `250ms` animated slide-in/out right Queue Drawer overlay.
pub fn render_queue_drawer(
    ctx: &egui::Context,
    theme: &BongTheme,
    state: &AudioState,
    artwork: &mut ArtworkCache,
    open: bool,
    top_bar_h: f32,
    player_bar_h: f32,
) -> (ViewsActions, bool, bool) {
    let t = anim_bool_timed(
        ctx,
        egui::Id::new("queue-drawer"),
        open,
        QUEUE_DRAWER_ANIM_SECS,
    );
    let is_animating = t > 0.001 && t < 0.999;
    if t <= 0.001 {
        return (ViewsActions::default(), false, false);
    }

    let mut actions = ViewsActions::default();
    let mut close_requested = false;
    let screen = ctx.screen_rect();
    let drawer_w = QUEUE_DRAWER_W.min((screen.width() - 24.0).max(220.0));
    let top = screen.top() + top_bar_h;
    let bottom = (screen.bottom() - player_bar_h).max(top + 80.0);
    let drawer_h = bottom - top;
    let x = screen.right() - drawer_w * t;
    let drawer_rect = Rect::from_min_size(pos2(x, top), vec2(drawer_w, drawer_h));
    let visible_clip = Rect::from_min_max(pos2(screen.left(), top), pos2(screen.right(), bottom));

    if open && drawer_rect.left() > screen.left() + 1.0 {
        let outside_rect =
            Rect::from_min_max(pos2(screen.left(), top), pos2(drawer_rect.left(), bottom));
        egui::Area::new(egui::Id::new("bong_queue_drawer_backdrop"))
            .order(Order::Foreground)
            .movable(false)
            .fixed_pos(outside_rect.min)
            .constrain(false)
            .show(ctx, |ui| {
                let (_, resp) = ui.allocate_exact_size(outside_rect.size(), Sense::click());
                if resp.clicked() {
                    close_requested = true;
                }
            });
    }

    egui::Area::new(egui::Id::new("bong_queue_drawer_overlay"))
        .order(Order::Foreground)
        .movable(false)
        .fixed_pos(drawer_rect.min)
        .constrain(false)
        .show(ctx, |ui| {
            ui.set_clip_rect(visible_clip);
            let (panel_rect, _) =
                ui.allocate_exact_size(vec2(drawer_w, drawer_h), Sense::click());
            ui.painter().rect_filled(
                panel_rect,
                CornerRadius::ZERO,
                theme.panel_fill(theme.surface_container_low),
            );
            ui.painter().line_segment(
                [panel_rect.left_top(), panel_rect.left_bottom()],
                Stroke::new(1.0_f32, theme.surface_container_highest),
            );

            let inner_rect = panel_rect.shrink(12.0);
            ui.scope_builder(
                UiBuilder::new()
                    .max_rect(inner_rect)
                    .layout(Layout::top_down(Align::Min)),
                |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        ui.label(
                            RichText::new("Hàng đợi")
                                .font(display_font_id(17.0))
                                .color(theme.on_surface),
                        );
                        Frame::new()
                            .fill(theme.surface_container_high)
                            .corner_radius(CornerRadius::same(10))
                            .stroke(Stroke::NONE)
                            .inner_margin(Margin::symmetric(7, 2))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(state.queue.len().to_string())
                                        .monospace()
                                        .size(11.0)
                                        .color(theme.on_surface_variant),
                                );
                            });

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if icons::icon_only_button(
                                ui,
                                vec2(28.0, 28.0),
                                CornerRadius::same(14),
                                Color32::TRANSPARENT,
                                Color32::from_white_alpha(24),
                                Some("Đóng hàng đợi"),
                                |p, c, hovered| {
                                    let fg = if hovered {
                                        Color32::WHITE
                                    } else {
                                        theme.on_surface_variant
                                    };
                                    icons::paint_close_icon(p, c, 11.0, fg);
                                },
                            )
                            .clicked()
                            {
                                close_requested = true;
                            }

                            let clear_btn = egui::Button::new(
                                RichText::new("Xóa").size(12.0).color(
                                    if state.queue.is_empty() {
                                        theme.on_surface_variant
                                    } else {
                                        theme.on_surface
                                    },
                                ),
                            )
                            .fill(theme.surface_container_high)
                            .corner_radius(CornerRadius::same(12));
                            if ui.add_enabled(!state.queue.is_empty(), clear_btn).clicked() {
                                actions.clear_queue = true;
                            }

                            let vibe_on = state.auto_radio_enabled;
                            let vibe_bg = if vibe_on {
                                theme.primary_container
                            } else {
                                theme.surface_container_high
                            };
                            let vibe_hover = if vibe_on {
                                theme.primary_container.linear_multiply(1.1)
                            } else {
                                theme.secondary_container
                            };
                            let vibe_fg = if vibe_on {
                                theme.on_primary_container
                            } else {
                                theme.on_surface_variant
                            };
                            if icons::pill_icon_button(
                                ui,
                                "Auto-Vibe",
                                11.5,
                                vibe_bg,
                                vibe_hover,
                                vibe_fg,
                                12.0,
                                |p, c, fg| icons::paint_sparkle_radio_icon(p, c, 12.0, fg),
                            )
                            .on_hover_text("Tự động thêm nhạc cùng vibe khi sắp hết hàng đợi")
                            .clicked()
                            {
                                actions.set_auto_radio_enabled = Some(!vibe_on);
                            }
                        });
                    });

                    ui.add_space(10.0);

                    if state.queue.is_empty() {
                        Frame::new()
                            .fill(theme.surface_container)
                            .corner_radius(CornerRadius::same(14))
                            .stroke(Stroke::NONE)
                            .inner_margin(Margin::same(14))
                            .show(ui, |ui| {
                                ui.vertical(|ui| {
                                    ui.set_width(ui.available_width());
                                    ui.label(
                                        RichText::new("Hàng đợi đang trống.")
                                            .size(13.0)
                                            .color(theme.on_surface_variant),
                                    );
                                    ui.add_space(2.0);
                                    ui.label(
                                        RichText::new(
                                            "Nhấn vào bài hát để phát hoặc nhấn + để thêm.",
                                        )
                                        .size(11.5)
                                        .color(theme.on_surface_variant),
                                    );
                                });
                            });
                    } else {
                        egui::ScrollArea::vertical()
                            .id_salt("global_queue_scroll")
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                let row_w = ui.available_width();
                                for (idx, track) in state.queue.iter().enumerate() {
                                    let is_cur = state.queue_index == Some(idx);
                                    let (row_rect, row_resp) =
                                        ui.allocate_exact_size(vec2(row_w, 54.0), Sense::click());
                                    let pointer_in_row =
                                        row_resp.hovered() || ui.rect_contains_pointer(row_rect);
                                    if pointer_in_row {
                                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                    }
                                    let fill = if is_cur {
                                        theme.primary_container
                                    } else if pointer_in_row {
                                        theme.surface_container_high
                                    } else {
                                        theme.surface_container
                                    };
                                    ui.painter().rect_filled(
                                        row_rect,
                                        CornerRadius::same(12),
                                        fill,
                                    );

                                    let mut remove_clicked = false;
                                    let row_inner = row_rect.shrink2(vec2(8.0, 6.0));
                                    ui.scope_builder(
                                        UiBuilder::new()
                                            .max_rect(row_inner)
                                            .layout(Layout::left_to_right(Align::Center)),
                                        |ui| {
                                            paint_artwork_thumb(
                                                ui,
                                                artwork,
                                                track.artwork_url.as_deref(),
                                                track.title.chars().next(),
                                                vec2(40.0, 40.0),
                                                CornerRadius::same(8),
                                                theme,
                                            );

                                            let text_w =
                                                (row_inner.width() - 40.0 - 66.0).max(64.0);
                                            ui.vertical(|ui| {
                                                ui.set_max_width(text_w);
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(&track.title)
                                                            .strong()
                                                            .size(12.5)
                                                            .color(if is_cur {
                                                                theme.on_primary_container
                                                            } else {
                                                                theme.on_surface
                                                            }),
                                                    )
                                                    .truncate()
                                                    .selectable(false),
                                                );
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(&track.artist)
                                                            .size(11.5)
                                                            .color(if is_cur {
                                                                theme.on_primary_container
                                                            } else {
                                                                theme.on_surface_variant
                                                            }),
                                                    )
                                                    .truncate()
                                                    .selectable(false),
                                                );
                                            });

                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    let (slot_rect, _) = ui.allocate_exact_size(
                                                        vec2(48.0, 26.0),
                                                        Sense::empty(),
                                                    );
                                                    ui.scope_builder(
                                                        UiBuilder::new()
                                                            .max_rect(slot_rect)
                                                            .layout(Layout::right_to_left(
                                                                Align::Center,
                                                            )),
                                                        |ui| {
                                                            if pointer_in_row {
                                                                let rm_resp =
                                                                    icons::icon_only_button(
                                                                        ui,
                                                                        vec2(24.0, 24.0),
                                                                        CornerRadius::same(12),
                                                                        Color32::TRANSPARENT,
                                                                        theme.error_container,
                                                                        Some("Xóa khỏi hàng đợi"),
                                                                        |p, c, hovered| {
                                                                            let fg = if hovered {
                                                                                theme.error
                                                                            } else if is_cur {
                                                                                theme
                                                                                    .on_primary_container
                                                                            } else {
                                                                                theme
                                                                                    .on_surface_variant
                                                                            };
                                                                            icons::paint_close_icon(
                                                                                p, c, 9.5, fg,
                                                                            );
                                                                        },
                                                                    );
                                                                if rm_resp.clicked() {
                                                                    remove_clicked = true;
                                                                    actions.remove_queue_index =
                                                                        Some(idx);
                                                                }
                                                            } else {
                                                                ui.add(
                                                                    egui::Label::new(
                                                                        RichText::new(
                                                                            format_duration_ms(
                                                                                track.duration_ms,
                                                                            ),
                                                                        )
                                                                        .monospace()
                                                                        .size(11.0)
                                                                        .color(if is_cur {
                                                                            theme
                                                                                .on_primary_container
                                                                        } else {
                                                                            theme.on_surface_variant
                                                                        }),
                                                                    )
                                                                    .selectable(false),
                                                                );
                                                            }
                                                        },
                                                    );
                                                },
                                            );
                                        },
                                    );

                                    if !remove_clicked && row_resp.clicked() {
                                        actions.play_queue_index = Some(idx);
                                    }
                                    ui.add_space(4.0);
                                }
                            });
                    }
                },
            );
        });

    (actions, close_requested, is_animating)
}

/// Renders the slide-up Now Playing overlay with a smooth dark gradient wash behind the artwork.
#[allow(clippy::too_many_arguments)]
pub fn render_now_playing_overlay(
    ctx: &egui::Context,
    theme: &BongTheme,
    state: &AudioState,
    liked_ids: &HashSet<u64>,
    artwork: &mut ArtworkCache,
    open: bool,
    np_queue_open: bool,
    player_bar_h: f32,
    transition: &mut NowPlayingTransition,
    win_actions: &mut WindowActions,
) -> (ViewsActions, bool, bool) {
    let display_track = state
        .active_track
        .as_ref()
        .or(state.loading_track.as_ref());
    let cur_id = display_track.map(|tr| tr.id);
    let cur_url = display_track.and_then(|tr| tr.artwork_url.as_deref());

    let t = anim_bool_timed(
        ctx,
        egui::Id::new("now-playing-overlay"),
        open,
        NOW_PLAYING_ANIM_SECS,
    );
    let slide_animating = t > 0.001 && t < 0.999;
    if t <= 0.001 {
        let idle_accent = cur_url
            .and_then(|u| artwork.accent_color(u))
            .unwrap_or(theme.primary);
        transition.sync_idle(cur_id, cur_url, idle_accent);
        return (ViewsActions::default(), false, false);
    }

    let now_secs = ctx.input(|i| i.time);
    let cur_tex = cur_url.and_then(|u| artwork.get_or_request(ctx, u));
    let target_accent = cur_url
        .and_then(|u| artwork.accent_color(u))
        .unwrap_or(theme.primary);
    let (accent, blend) = transition.step(cur_id, cur_url, target_accent, now_secs);
    let prev_tex = if blend < 1.0 {
        transition
            .prev_cover_url
            .as_deref()
            .and_then(|u| artwork.get_or_request(ctx, u))
    } else {
        None
    };
    if blend < 1.0 {
        ctx.request_repaint_after(Duration::from_millis(16));
    }
    let is_animating = slide_animating || blend < 1.0;

    let mut actions = ViewsActions::default();
    let mut close_requested = false;

    // Full-bleed up to `screen.top()` (`y = 0.0`), covering the Top Bar completely while leaving
    // the Bottom Player Bar visible at the bottom and `bong_window_control_notch` on `Order::Foreground`.
    let screen = ctx.screen_rect();
    let top = screen.top();
    let bottom = (screen.bottom() - player_bar_h).max(top + 120.0);
    let avail_h = bottom - top;
    let avail_w = screen.width().max(320.0);
    let y_offset = (1.0 - t) * avail_h;
    let overlay_rect = Rect::from_min_size(pos2(screen.left(), top + y_offset), vec2(avail_w, avail_h));
    let visible_clip = Rect::from_min_max(pos2(screen.left(), top), pos2(screen.right(), bottom));

    let wide = avail_w >= 900.0;

    egui::Area::new(egui::Id::new("bong_now_playing_overlay"))
        .order(Order::Middle)
        .movable(false)
        .default_size(vec2(avail_w, avail_h))
        .fixed_pos(overlay_rect.min)
        .constrain(false)
        .show(ctx, |ui| {
            ui.set_clip_rect(visible_clip);
            let (panel_rect, _) =
                ui.allocate_exact_size(vec2(avail_w, avail_h), Sense::click());

            let base_fill = if theme.preset == ThemePreset::LinuxRice {
                Color32::from_rgba_unmultiplied(
                    theme.surface.r(),
                    theme.surface.g(),
                    theme.surface.b(),
                    242,
                )
            } else {
                theme.surface
            };
            let painter = ui.painter();
            painter.rect_filled(panel_rect, CornerRadius::ZERO, base_fill);
            painter.add(Shape::mesh(now_playing_wash_mesh(panel_rect, accent)));

            // Top-left compact `v` close pill (`ytm-rs` parity) + empty top window-drag strip.
            let close_pill_rect = Rect::from_min_size(
                pos2(panel_rect.left() + 14.0, panel_rect.top() + 8.0),
                vec2(36.0, 28.0),
            );
            let close_id = ui.make_persistent_id("bong_np_top_left_close");
            let close_resp = ui.interact(close_pill_rect, close_id, Sense::click());
            let close_hovered = close_resp.hovered();
            if close_hovered {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            let close_bg = if close_hovered {
                Color32::from_black_alpha(150)
            } else {
                NOTCH_FILL
            };
            let close_fg = if close_hovered {
                Color32::WHITE
            } else {
                theme.on_surface_variant
            };
            ui.painter()
                .rect_filled(close_pill_rect, CornerRadius::same(14), close_bg);
            icons::paint_chevron_up_down_icon(
                ui.painter(),
                close_pill_rect.center(),
                15.0,
                true,
                close_fg,
            );
            if close_resp.on_hover_text("Thu gọn (Esc)").clicked() {
                close_requested = true;
            }

            let drag_left = close_pill_rect.right() + 8.0;
            let drag_right = (panel_rect.right() - NOTCH_TOTAL_W - 8.0).max(drag_left);
            if drag_right > drag_left + 8.0 {
                let drag_strip = Rect::from_min_max(
                    pos2(drag_left, panel_rect.top()),
                    pos2(
                        drag_right,
                        (panel_rect.top() + NOW_PLAYING_TOP_STRIP_H).min(panel_rect.bottom()),
                    ),
                );
                let drag_resp = ui.interact(
                    drag_strip,
                    ui.make_persistent_id("bong_np_top_drag_strip"),
                    Sense::click_and_drag(),
                );
                handle_drag_response(&drag_resp, win_actions);
            }

            let inner_rect = Rect::from_min_max(
                pos2(panel_rect.left() + 28.0, (panel_rect.top() + 48.0).min(panel_rect.bottom())),
                pos2((panel_rect.right() - 28.0).max(panel_rect.left() + 28.0), (panel_rect.bottom() - 18.0).max(panel_rect.top() + 48.0)),
            );
            ui.scope_builder(
                UiBuilder::new()
                    .max_rect(inner_rect)
                    .layout(Layout::top_down(Align::Min)),
                |ui| {
                    let content_h = ui.available_height().max(120.0);
                    if wide && np_queue_open {
                        let gap = 32.0_f32;
                        let right_w = (inner_rect.width() * 0.40).clamp(300.0, 420.0);
                        let left_w = (inner_rect.width() - right_w - gap).max(320.0);
                        ui.horizontal_top(|ui| {
                            ui.allocate_ui_with_layout(
                                vec2(left_w, content_h),
                                Layout::top_down(Align::Center),
                                |ui| {
                                    render_now_playing_stage(
                                        ui,
                                        theme,
                                        state,
                                        liked_ids,
                                        cur_tex,
                                        prev_tex,
                                        blend,
                                        left_w,
                                        content_h,
                                        &mut actions,
                                        &mut close_requested,
                                    );
                                },
                            );
                            ui.add_space(gap);
                            ui.allocate_ui_with_layout(
                                vec2(right_w, content_h),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    render_up_next_panel(
                                        ui,
                                        theme,
                                        state,
                                        artwork,
                                        right_w,
                                        content_h,
                                        &mut actions,
                                    );
                                },
                            );
                        });
                    } else if wide {
                        ui.allocate_ui_with_layout(
                            vec2(inner_rect.width(), content_h),
                            Layout::top_down(Align::Center),
                            |ui| {
                                render_now_playing_stage(
                                    ui,
                                    theme,
                                    state,
                                    liked_ids,
                                    cur_tex,
                                    prev_tex,
                                    blend,
                                    inner_rect.width().min(560.0),
                                    content_h,
                                    &mut actions,
                                    &mut close_requested,
                                );
                            },
                        );
                    } else {
                        egui::ScrollArea::vertical()
                            .id_salt("now_playing_compact_scroll")
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.vertical_centered(|ui| {
                                    render_now_playing_stage(
                                        ui,
                                        theme,
                                        state,
                                        liked_ids,
                                        cur_tex,
                                        prev_tex,
                                        blend,
                                        inner_rect.width().min(560.0),
                                        content_h,
                                        &mut actions,
                                        &mut close_requested,
                                    );
                                });
                            });
                    }
                },
            );
        });

    (actions, close_requested, is_animating)
}

#[allow(clippy::too_many_arguments)]
fn render_now_playing_stage(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    state: &AudioState,
    liked_ids: &HashSet<u64>,
    cur_tex: Option<egui::TextureId>,
    prev_tex: Option<egui::TextureId>,
    blend: f32,
    stage_w: f32,
    stage_h: f32,
    actions: &mut ViewsActions,
    close_requested: &mut bool,
) {
    let art_dim = (stage_h - 190.0)
        .clamp(200.0, 300.0)
        .min((stage_w * 0.72).max(200.0));
    let top_pad = ((stage_h - (art_dim + 150.0)) * 0.35).max(8.0);
    ui.add_space(top_pad);

    let track_opt = state
        .active_track
        .as_ref()
        .or(state.loading_track.as_ref());

    let shadow_idx = ui.painter().add(Shape::Noop);
    let art_size = vec2(art_dim, art_dim);
    let art_rounding = CornerRadius::same(12);
    let (art_rect, _) = ui.allocate_exact_size(art_size, Sense::empty());

    if blend < 1.0 {
        if let Some(prev_id) = prev_tex {
            egui::Image::from_texture(egui::load::SizedTexture::new(prev_id, art_size))
                .corner_radius(art_rounding)
                .paint_at(ui, art_rect);
        } else {
            ui.painter()
                .rect_filled(art_rect, art_rounding, theme.surface_container_high);
        }
        let tint = Color32::WHITE.gamma_multiply(blend);
        if let Some(cur_id) = cur_tex {
            egui::Image::from_texture(egui::load::SizedTexture::new(cur_id, art_size))
                .corner_radius(art_rounding)
                .tint(tint)
                .paint_at(ui, art_rect);
        } else {
            paint_cover_fallback(
                ui.painter(),
                art_rect,
                art_rounding,
                track_opt.and_then(|t| t.title.chars().next()),
                theme,
                blend,
            );
        }
    } else if let Some(cur_id) = cur_tex {
        egui::Image::from_texture(egui::load::SizedTexture::new(cur_id, art_size))
            .corner_radius(art_rounding)
            .paint_at(ui, art_rect);
    } else {
        paint_cover_fallback(
            ui.painter(),
            art_rect,
            art_rounding,
            track_opt.and_then(|t| t.title.chars().next()),
            theme,
            1.0,
        );
    }

    ui.painter().set(
        shadow_idx,
        egui::epaint::Shadow {
            offset: [0, 10],
            blur: 28,
            spread: 0,
            color: Color32::from_black_alpha(110),
        }
        .as_shape(art_rect, art_rounding),
    );

    ui.add_space(18.0);

    if let Some(track) = state.active_track.as_ref() {
        let max_text_w = (stage_w - 32.0).max(220.0);
        ui.allocate_ui_with_layout(
            vec2(max_text_w, 0.0),
            Layout::top_down(Align::Center),
            |ui| {
                ui.add(
                    egui::Label::new(
                        RichText::new(&track.title)
                            .font(display_font_id(24.0))
                            .color(theme.on_surface),
                    )
                    .wrap(),
                );
                ui.add_space(4.0);
                if clickable_artist_label(ui, theme, &track.artist, 15.0).clicked() {
                    actions.open_artist_by_name =
                        Some((track.artist.clone(), track.permalink_url.clone()));
                    *close_requested = true;
                }
            },
        );

        ui.add_space(16.0);

        let liked = liked_ids.contains(&track.id);
        let btn_dim = 36.0_f32;
        let btn_gap = 12.0_f32;
        let row_w = btn_dim * 3.0 + btn_gap * 2.0;
        let (actions_rect, _) = ui.allocate_exact_size(vec2(row_w, btn_dim), Sense::empty());
        ui.scope_builder(
            UiBuilder::new()
                .max_rect(actions_rect)
                .layout(Layout::left_to_right(Align::Center)),
            |ui| {
                ui.spacing_mut().item_spacing.x = btn_gap;

                let heart_bg_idx = ui.painter().add(Shape::Noop);
                let (heart_act, heart_resp) = icons::borderless_heart_button(
                    ui,
                    ("now_playing_like", track.id),
                    liked,
                    vec2(btn_dim, btn_dim),
                    18.0,
                    theme,
                );
                let heart_fill = if heart_resp.hovered() {
                    Color32::from_white_alpha(34)
                } else {
                    Color32::from_white_alpha(18)
                };
                ui.painter().set(
                    heart_bg_idx,
                    egui::epaint::CircleShape::filled(
                        heart_resp.rect.center(),
                        btn_dim * 0.5,
                        heart_fill,
                    ),
                );
                let heart_tip = if liked {
                    "Giữ để bỏ thích"
                } else {
                    "Yêu thích"
                };
                heart_resp.on_hover_text(heart_tip);
                if matches!(heart_act, HeartAction::Like | HeartAction::Unlike) {
                    actions.toggle_like = Some(track.clone());
                }

                if icons::icon_only_button(
                    ui,
                    vec2(btn_dim, btn_dim),
                    CornerRadius::same(18),
                    Color32::from_white_alpha(18),
                    Color32::from_white_alpha(34),
                    Some("Thêm vào hàng đợi"),
                    |p, c, hovered| {
                        let fg = if hovered {
                            Color32::WHITE
                        } else {
                            theme.on_surface
                        };
                        icons::paint_plus_icon(p, c, 15.0, fg);
                    },
                )
                .clicked()
                {
                    actions.enqueue = Some(track.clone());
                }

                if icons::icon_only_button(
                    ui,
                    vec2(btn_dim, btn_dim),
                    CornerRadius::same(18),
                    Color32::from_white_alpha(18),
                    Color32::from_white_alpha(34),
                    Some("Sao chép liên kết"),
                    |p, c, hovered| {
                        let fg = if hovered {
                            Color32::WHITE
                        } else {
                            theme.on_surface
                        };
                        paint_copy_link_icon(p, c, 15.0, fg);
                    },
                )
                .clicked()
                {
                    actions.copy_url = Some(track.permalink_url.clone());
                }
            },
        );
    } else if let Some(loading) = state.loading_track.as_ref() {
        ui.label(
            RichText::new(&loading.title)
                .font(display_font_id(22.0))
                .color(theme.on_surface),
        );
        if clickable_artist_label(ui, theme, &loading.artist, 14.5).clicked() {
            actions.open_artist_by_name =
                Some((loading.artist.clone(), loading.permalink_url.clone()));
            *close_requested = true;
        }
    } else {
        ui.label(
            RichText::new("Chưa có bài hát đang phát")
                .font(display_font_id(20.0))
                .color(theme.on_surface_variant),
        );
    }
}

fn paint_cover_fallback(
    painter: &egui::Painter,
    rect: Rect,
    rounding: CornerRadius,
    fallback_char: Option<char>,
    theme: &BongTheme,
    alpha: f32,
) {
    painter.rect_filled(
        rect,
        rounding,
        theme.surface_container_high.gamma_multiply(alpha),
    );
    let fg = theme.on_surface_variant.gamma_multiply(alpha);
    if let Some(ch) = fallback_char.filter(|c| !c.is_whitespace()) {
        let glyph: String = ch.to_uppercase().collect();
        let font_sz = (rect.height() * 0.40).clamp(13.0, 26.0);
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            glyph,
            display_font_id(font_sz),
            fg,
        );
    } else {
        icons::paint_music_note_icon(painter, rect.center(), rect.height() * 0.44, fg);
    }
}

fn render_up_next_panel(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    state: &AudioState,
    artwork: &mut ArtworkCache,
    panel_w: f32,
    panel_h: f32,
    actions: &mut ViewsActions,
) {
    let start_idx = state.queue_index.map_or(0, |i| i.saturating_add(1));
    let upcoming: Vec<(usize, &Track)> = state
        .queue
        .iter()
        .enumerate()
        .skip(start_idx)
        .collect();

    ui.set_width(panel_w.max(200.0));
    ui.set_height(panel_h.max(120.0));

    Frame::NONE
        .inner_margin(Margin {
            left: 0,
            right: 14,
            top: 0,
            bottom: 0,
        })
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(
                    RichText::new("Tiếp theo")
                        .font(display_font_id(17.0))
                        .color(theme.on_surface),
                );
                Frame::new()
                    .fill(Color32::from_white_alpha(18))
                    .corner_radius(CornerRadius::same(10))
                    .stroke(Stroke::NONE)
                    .inner_margin(Margin::symmetric(7, 2))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(upcoming.len().to_string())
                                .monospace()
                                .size(11.0)
                                .color(theme.on_surface_variant),
                        );
                    });

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let vibe_on = state.auto_radio_enabled;
                    let vibe_bg = if vibe_on {
                        theme.primary_container
                    } else {
                        Color32::from_white_alpha(18)
                    };
                    let vibe_hover = if vibe_on {
                        theme.primary_container.linear_multiply(1.1)
                    } else {
                        Color32::from_white_alpha(32)
                    };
                    let vibe_fg = if vibe_on {
                        theme.on_primary_container
                    } else {
                        theme.on_surface_variant
                    };
                    if icons::pill_icon_button(
                        ui,
                        "Auto-Vibe",
                        11.5,
                        vibe_bg,
                        vibe_hover,
                        vibe_fg,
                        12.0,
                        |p, c, fg| icons::paint_sparkle_radio_icon(p, c, 12.0, fg),
                    )
                    .on_hover_text("Tự động thêm nhạc cùng vibe khi sắp hết hàng đợi")
                    .clicked()
                    {
                        actions.set_auto_radio_enabled = Some(!vibe_on);
                    }
                });
            });
        });

    ui.add_space(10.0);

    if upcoming.is_empty() {
        Frame::new()
            .fill(Color32::from_white_alpha(10))
            .corner_radius(CornerRadius::same(12))
            .stroke(Stroke::NONE)
            .inner_margin(Margin::same(14))
            .show(ui, |ui| {
                ui.set_width((ui.available_width() - 14.0).max(120.0));
                ui.label(
                    RichText::new("Chưa có bài tiếp theo trong hàng đợi.")
                        .size(13.0)
                        .color(theme.on_surface_variant),
                );
            });
    } else {
        egui::ScrollArea::vertical()
            .id_salt("now_playing_up_next_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                Frame::NONE
                    .inner_margin(Margin {
                        left: 0,
                        right: 14,
                        top: 0,
                        bottom: 0,
                    })
                    .show(ui, |ui| {
                        let row_w = ui.available_width();
                        for (idx, track) in upcoming {
                            let (row_rect, row_resp) =
                                ui.allocate_exact_size(vec2(row_w, 54.0), Sense::click());
                            let hovered = row_resp.hovered();
                            if hovered {
                                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                            }
                            let fill = if hovered {
                                Color32::from_white_alpha(20)
                            } else {
                                Color32::from_white_alpha(8)
                            };
                            ui.painter()
                                .rect_filled(row_rect, CornerRadius::same(12), fill);

                            let inner = row_rect.shrink2(vec2(8.0, 6.0));
                            ui.scope_builder(
                                UiBuilder::new()
                                    .max_rect(inner)
                                    .layout(Layout::left_to_right(Align::Center)),
                                |ui| {
                                    paint_artwork_thumb(
                                        ui,
                                        artwork,
                                        track.artwork_url.as_deref(),
                                        track.title.chars().next(),
                                        vec2(40.0, 40.0),
                                        CornerRadius::same(8),
                                        theme,
                                    );
                                    let text_w = (inner.width() - 40.0 - 66.0).max(60.0);
                                    ui.vertical(|ui| {
                                        ui.set_max_width(text_w);
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&track.title)
                                                    .strong()
                                                    .size(12.5)
                                                    .color(theme.on_surface),
                                            )
                                            .truncate()
                                            .selectable(false),
                                        );
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&track.artist)
                                                    .size(11.5)
                                                    .color(theme.on_surface_variant),
                                            )
                                            .truncate()
                                            .selectable(false),
                                        );
                                    });
                                    ui.with_layout(
                                        Layout::right_to_left(Align::Center),
                                        |ui| {
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(format_duration_ms(
                                                        track.duration_ms,
                                                    ))
                                                    .monospace()
                                                    .size(11.0)
                                                    .color(theme.on_surface_variant),
                                                )
                                                .selectable(false),
                                            );
                                        },
                                    );
                                },
                            );

                            if row_resp.clicked() {
                                actions.play_queue_index = Some(idx);
                            }
                            ui.add_space(4.0);
                        }
                    });
            });
    }
}

fn now_playing_wash_mesh(rect: Rect, accent: Color32) -> Mesh {
    let mut mesh = Mesh::default();
    let lt = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 44);
    let rt = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 26);
    let rb = Color32::TRANSPARENT;
    let lb = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 8);
    mesh.colored_vertex(rect.left_top(), lt);
    mesh.colored_vertex(rect.right_top(), rt);
    mesh.colored_vertex(rect.right_bottom(), rb);
    mesh.colored_vertex(rect.left_bottom(), lb);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    mesh
}

fn paint_copy_link_icon(painter: &egui::Painter, center: Pos2, size: f32, color: Color32) {
    let stroke = Stroke::new((size * 0.11).clamp(1.2, 1.6), color);
    let back = Rect::from_center_size(center + vec2(-size * 0.14, -size * 0.14), vec2(size * 0.48, size * 0.56));
    let front = Rect::from_center_size(center + vec2(size * 0.14, size * 0.14), vec2(size * 0.48, size * 0.56));
    painter.rect_stroke(back, CornerRadius::same(2), stroke, egui::StrokeKind::Inside);
    painter.rect_stroke(front, CornerRadius::same(2), stroke, egui::StrokeKind::Inside);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_track(id: u64) -> Track {
        Track {
            id,
            title: format!("Track {id}"),
            artist: "Artist".to_string(),
            duration_ms: 180_000,
            artwork_url: None,
            waveform_url: None,
            permalink_url: format!("https://soundcloud.com/test/{id}"),
            transcodings: Vec::new(),
        }
    }

    #[test]
    fn toast_state_show_remaining_and_expiry() {
        let mut toast = ToastState::default();
        let t0 = Instant::now();
        assert!(!toast.is_visible(t0));
        assert_eq!(toast.remaining(t0), None);

        toast.show(
            "Đã bỏ yêu thích",
            Some(ToastUndoAction::RestoreLike {
                track: sample_track(42),
                was_liked: true,
            }),
            t0,
        );

        assert!(toast.is_visible(t0));
        assert_eq!(toast.remaining(t0), Some(TOAST_DURATION));

        let mid = t0 + Duration::from_millis(2000);
        assert!(toast.is_visible(mid));
        assert_eq!(toast.remaining(mid), Some(Duration::from_millis(2500)));

        let exact_end = t0 + TOAST_DURATION;
        assert!(!toast.is_visible(exact_end));
        assert_eq!(toast.remaining(exact_end), None);

        let after = t0 + Duration::from_secs(6);
        assert!(!toast.is_visible(after));
        assert_eq!(toast.remaining(after), None);

        toast.show("Đã yêu thích", None, after);
        assert!(toast.is_visible(after));
        toast.clear();
        assert!(!toast.is_visible(after));
        assert_eq!(toast.remaining(after), None);
    }

    #[test]
    fn now_playing_wash_tint_stays_under_18_percent() {
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 720.0));
        let mesh = now_playing_wash_mesh(rect, Color32::from_rgb(0xF2, 0x8B, 0x50));
        assert_eq!(mesh.vertices.len(), 4);
        assert!(mesh.vertices.iter().any(|v| v.color.a() > 0));
        for v in &mesh.vertices {
            assert!(
                v.color.a() <= 46,
                "wash tint alpha must stay <= 18% (46), got {}",
                v.color.a()
            );
        }
    }

    #[test]
    fn queue_drawer_dismisses_on_outside_main_area_click() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let ctx = egui::Context::default();
        crate::ui::theme::configure_vietnamese_fonts(&ctx);
        let theme = BongTheme::from_preset(ThemePreset::BongWarm);
        let state = AudioState {
            is_playing: false,
            is_buffering: false,
            is_crossfading: false,
            next_ready: false,
            position_ms: 0,
            duration_ms: 180_000,
            active_track: Some(sample_track(1)),
            loading_track: None,
            queue: vec![sample_track(1)],
            queue_index: Some(0),
            crossfade_ms: 0,
            crossfade_style: bong::models::CrossfadeStyle::Smooth,
            repeat_mode: bong::models::RepeatMode::Off,
            shuffle_enabled: false,
            volume: 1.0,
            auto_radio_enabled: true,
            generation_id: 1,
            confirmed_generation_id: 1,
            active_voices: 0,
            last_error: None,
        };
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 720.0));

        // Warm animation to fully open.
        for step in [0.0, 0.4] {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(step),
                    ..Default::default()
                },
                |ctx| {
                    let _ = render_queue_drawer(ctx, &theme, &state, &mut artwork, true, 58.0, 72.0);
                },
            );
        }

        // Click outside the drawer inside the main content area (x = 300, y = 300).
        let click_pos = pos2(300.0, 300.0);
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.5),
                events: vec![
                    egui::Event::PointerMoved(click_pos),
                    egui::Event::PointerButton {
                        pos: click_pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            },
            |ctx| {
                let _ = render_queue_drawer(ctx, &theme, &state, &mut artwork, true, 58.0, 72.0);
            },
        );
        let mut closed = false;
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.52),
                events: vec![egui::Event::PointerButton {
                    pos: click_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ctx| {
                let (_, req_close, _) =
                    render_queue_drawer(ctx, &theme, &state, &mut artwork, true, 58.0, 72.0);
                closed = req_close;
            },
        );
        assert!(closed, "clicking outside Queue Drawer on main content must dismiss it");
    }

    #[test]
    fn toast_stays_dead_center_and_truncates_within_520px_cap() {
        let ctx = egui::Context::default();
        crate::ui::theme::configure_vietnamese_fonts(&ctx);
        let theme = BongTheme::from_preset(ThemePreset::BongWarm);
        theme.apply(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 720.0));
        let now = Instant::now();
        let mut toast = ToastState::default();
        let long_title = "A".repeat(220);
        toast.show(
            format!("Đã thêm vào hàng đợi: \"{long_title}\""),
            Some(ToastUndoAction::RestoreLike {
                track: sample_track(7),
                was_liked: false,
            }),
            now,
        );

        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                // Even with an asymmetric 200px left SidePanel + 72px BottomPanel, Toast must stay dead-center.
                egui::TopBottomPanel::bottom("test_player_bar")
                    .exact_height(72.0)
                    .show(ctx, |_| {});
                egui::SidePanel::left("test_rail")
                    .exact_width(200.0)
                    .show(ctx, |_| {});
                egui::CentralPanel::default().show(ctx, |_| {});
                let _ = render_toast(ctx, &theme, &mut toast, 72.0, now);
            },
        );

        let pill_rect = out
            .shapes
            .iter()
            .find_map(|cs| match &cs.shape {
                Shape::Rect(r)
                    if r.corner_radius == CornerRadius::same(16)
                        && r.fill == theme.surface_container_highest =>
                {
                    Some(r.rect)
                }
                _ => None,
            })
            .expect("toast pill rect must be emitted");

        assert!(
            (pill_rect.center().x - screen.center().x).abs() <= 0.5,
            "toast must be strictly centered horizontally on screen ({}), got {}",
            screen.center().x,
            pill_rect.center().x
        );
        assert!(
            (pill_rect.bottom() - (screen.bottom() - 72.0 - 16.0)).abs() <= 0.5,
            "toast bottom must anchor at screen.bottom() - player_bar_h - 16.0, got {}",
            pill_rect.bottom()
        );
        assert!(
            pill_rect.width() <= 520.0 + 0.5 && pill_rect.width() >= 280.0 - 0.5,
            "toast width must respect (screen.width() * 0.55).clamp(280, 520) cap, got {}",
            pill_rect.width()
        );
    }

    #[test]
    fn now_playing_full_bleed_crossfades_over_450ms_and_centers_when_queue_hidden() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let ctx = egui::Context::default();
        crate::ui::theme::configure_vietnamese_fonts(&ctx);
        let theme = BongTheme::from_preset(ThemePreset::BongWarm);
        theme.apply(&ctx);

        let url_a = "https://i1.sndcdn.com/artworks-test-a-large.jpg";
        let url_b = "https://i1.sndcdn.com/artworks-test-b-large.jpg";
        artwork.insert_image(
            &ctx,
            url_a.to_string(),
            egui::ColorImage::new([8, 8], Color32::from_rgb(220, 60, 40)),
        );
        artwork.insert_image(
            &ctx,
            url_b.to_string(),
            egui::ColorImage::new([8, 8], Color32::from_rgb(40, 140, 230)),
        );

        let mut track_a = sample_track(1);
        track_a.artwork_url = Some(url_a.to_string());
        let mut track_b = sample_track(2);
        track_b.artwork_url = Some(url_b.to_string());

        let mut state = AudioState {
            is_playing: false,
            is_buffering: false,
            is_crossfading: false,
            next_ready: false,
            position_ms: 0,
            duration_ms: 180_000,
            active_track: Some(track_a),
            loading_track: None,
            queue: vec![sample_track(1), sample_track(2)],
            queue_index: Some(0),
            crossfade_ms: 0,
            crossfade_style: bong::models::CrossfadeStyle::Smooth,
            repeat_mode: bong::models::RepeatMode::Off,
            shuffle_enabled: false,
            volume: 1.0,
            auto_radio_enabled: true,
            generation_id: 1,
            confirmed_generation_id: 1,
            active_voices: 0,
            last_error: None,
        };
        let liked_ids = HashSet::new();
        let mut transition = NowPlayingTransition::default();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 720.0));

        // Settle slide-up animation open at y = 0.0 on Track A.
        for step in [0.0, 0.35] {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(step),
                    ..Default::default()
                },
                |ctx| {
                    let mut win = WindowActions::default();
                    let _ = render_now_playing_overlay(
                        ctx,
                        &theme,
                        &state,
                        &liked_ids,
                        &mut artwork,
                        true,
                        false,
                        72.0,
                        &mut transition,
                        &mut win,
                    );
                },
            );
        }

        // Verify full-bleed top == 0.0 and centered 12px-rounded cover shadow when `np_queue_open == false`.
        let settled_out = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.40),
                ..Default::default()
            },
            |ctx| {
                let mut win = WindowActions::default();
                let (_, _, anim) = render_now_playing_overlay(
                    ctx,
                    &theme,
                    &state,
                    &liked_ids,
                    &mut artwork,
                    true,
                    false,
                    72.0,
                    &mut transition,
                    &mut win,
                );
                assert!(!anim, "settled Now Playing must report 0 active animation");
            },
        );
        let backdrop_rect = settled_out
            .shapes
            .iter()
            .find_map(|cs| match &cs.shape {
                Shape::Rect(r) if r.fill == theme.surface && r.rect.height() > 500.0 => Some(r.rect),
                _ => None,
            })
            .expect("full-bleed Now Playing backdrop rect");
        assert!(
            (backdrop_rect.top() - 0.0).abs() < 0.5,
            "Now Playing must extend all the way to y = 0.0, got {}",
            backdrop_rect.top()
        );
        let cover_rect = settled_out
            .shapes
            .iter()
            .find_map(|cs| match &cs.shape {
                Shape::Rect(r)
                    if r.corner_radius == CornerRadius::same(12)
                        && (r.rect.width() - r.rect.height()).abs() < 0.5
                        && r.rect.width() >= 199.0 =>
                {
                    Some(r.rect)
                }
                Shape::Mesh(m) if !matches!(m.texture_id, egui::TextureId::Managed(0)) => {
                    Some(m.calc_bounds())
                }
                _ => None,
            })
            .expect("album cover shape");
        assert!(
            (cover_rect.center().x - screen.center().x).abs() <= 1.0,
            "album cover must center horizontally when np_queue_open == false, got {}",
            cover_rect.center().x
        );

        // Switch to Track B at t = 1.00s -> triggers 0.45s crossfade.
        state.active_track = Some(track_b);
        let mid_out = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(1.00),
                ..Default::default()
            },
            |ctx| {
                let mut win = WindowActions::default();
                let (_, _, anim) = render_now_playing_overlay(
                    ctx,
                    &theme,
                    &state,
                    &liked_ids,
                    &mut artwork,
                    true,
                    true,
                    72.0,
                    &mut transition,
                    &mut win,
                );
                assert!(anim, "track switch must activate 0.45s crossfade");
                assert_eq!(transition.prev_track_id, Some(1));
            },
        );
        assert!(
            mid_out.viewport_output[&egui::ViewportId::ROOT].repaint_delay
                <= Duration::from_millis(20),
            "active crossfade must request 16ms repaints"
        );

        // Advance past 0.45s (t = 1.50s) -> crossfade completes and settles back to 0 Hz idle.
        let done_out = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(1.50),
                ..Default::default()
            },
            |ctx| {
                let mut win = WindowActions::default();
                let (_, _, anim) = render_now_playing_overlay(
                    ctx,
                    &theme,
                    &state,
                    &liked_ids,
                    &mut artwork,
                    true,
                    true,
                    72.0,
                    &mut transition,
                    &mut win,
                );
                assert!(!anim, "completed crossfade must stop animating");
                assert_eq!(transition.art_changed_time, None);
            },
        );
        assert_eq!(
            done_out.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
            Duration::MAX,
            "settled Now Playing after 0.45s crossfade must emit 0 Hz idle repaints"
        );
    }
}
