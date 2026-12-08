use std::collections::HashSet;
use std::time::{Duration, Instant};

use bong::audio::AudioState;
use bong::models::Track;
use egui::{
    Align, Color32, CornerRadius, CursorIcon, Frame, Layout, Margin, Mesh, Order, Pos2, Rect,
    RichText, Sense, Shape, Stroke, UiBuilder, pos2, vec2,
};

use crate::ui::artwork::{ArtworkCache, paint_artwork_thumb};
use crate::ui::format_duration_ms;
use crate::ui::icons::{self, HeartAction};
use crate::ui::theme::{BongTheme, ThemePreset, anim_bool_timed, display_font_id};
use crate::ui::track_row::{ViewsActions, clickable_artist_label};

const TOAST_DURATION: Duration = Duration::from_millis(4500);
const QUEUE_DRAWER_W: f32 = 340.0;
const QUEUE_DRAWER_ANIM_SECS: f32 = 0.25;
const NOW_PLAYING_ANIM_SECS: f32 = 0.28;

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

    egui::Area::new(egui::Id::new("bong_toast_snackbar"))
        .order(Order::Foreground)
        .movable(false)
        .anchor(
            egui::Align2::CENTER_BOTTOM,
            vec2(0.0, -(player_bar_h + 14.0)),
        )
        .constrain(true)
        .show(ctx, |ui| {
            Frame::new()
                .fill(theme.surface_container_highest)
                .corner_radius(CornerRadius::same(16))
                .stroke(Stroke::NONE)
                .inner_margin(Margin::symmetric(14, 8))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        ui.label(RichText::new(&msg).size(13.0).color(theme.on_surface));

                        if has_undo {
                            let galley = ui.painter().layout_no_wrap(
                                "Hoàn tác".to_string(),
                                egui::FontId::proportional(12.5),
                                theme.on_primary_container,
                            );
                            let btn_size = galley.size() + vec2(18.0, 10.0);
                            let (btn_rect, btn_resp) =
                                ui.allocate_exact_size(btn_size, Sense::click());
                            let hovered = btn_resp.hovered();
                            if hovered {
                                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                            }
                            let bg = if hovered {
                                theme.primary_container.linear_multiply(1.12)
                            } else {
                                theme.primary_container
                            };
                            ui.painter()
                                .rect_filled(btn_rect, CornerRadius::same(12), bg);
                            ui.painter().galley(
                                btn_rect.center() - galley.size() * 0.5,
                                galley,
                                theme.primary,
                            );
                            if btn_resp.clicked() {
                                triggered_undo = toast.undo.take();
                                dismiss = true;
                            }
                        }

                        if icons::icon_only_button(
                            ui,
                            vec2(24.0, 24.0),
                            CornerRadius::same(12),
                            Color32::TRANSPARENT,
                            theme.secondary_container,
                            Some("Đóng"),
                            |p, c, hovered| {
                                let fg = if hovered {
                                    theme.on_surface
                                } else {
                                    theme.on_surface_variant
                                };
                                icons::paint_close_icon(p, c, 10.0, fg);
                            },
                        )
                        .clicked()
                        {
                            dismiss = true;
                        }
                    });
                });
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
    top_bar_h: f32,
    player_bar_h: f32,
) -> (ViewsActions, bool, bool) {
    let t = anim_bool_timed(
        ctx,
        egui::Id::new("now-playing-overlay"),
        open,
        NOW_PLAYING_ANIM_SECS,
    );
    let is_animating = t > 0.001 && t < 0.999;
    if t <= 0.001 {
        return (ViewsActions::default(), false, false);
    }

    let mut actions = ViewsActions::default();
    let mut close_requested = false;

    let screen = ctx.screen_rect();
    let top = screen.top() + top_bar_h;
    let bottom = (screen.bottom() - player_bar_h).max(top + 120.0);
    let avail_h = bottom - top;
    let avail_w = screen.width().max(320.0);
    let y_offset = (1.0 - t) * avail_h;
    let overlay_rect = Rect::from_min_size(pos2(screen.left(), top + y_offset), vec2(avail_w, avail_h));
    let visible_clip = Rect::from_min_max(pos2(screen.left(), top), pos2(screen.right(), bottom));

    let wide = avail_w >= 900.0;
    let accent = state
        .active_track
        .as_ref()
        .and_then(|tr| tr.artwork_url.as_deref())
        .and_then(|u| artwork.accent_color(u))
        .unwrap_or(theme.primary);

    // `visible_clip` ends at `screen.bottom() - player_bar_h`, keeping the slide-up panel
    // visually layered behind the Bottom Player Bar (`Order::Middle`).
    egui::Area::new(egui::Id::new("bong_now_playing_overlay"))
        .order(Order::Middle)
        .movable(false)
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

            let inner_rect = panel_rect.shrink2(vec2(28.0, 18.0));
            ui.scope_builder(
                UiBuilder::new()
                    .max_rect(inner_rect)
                    .layout(Layout::top_down(Align::Min)),
                |ui| {
                    // Header bar with top-right close chevron
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Đang phát")
                                .font(display_font_id(15.0))
                                .color(theme.on_surface_variant),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if icons::icon_only_button(
                                ui,
                                vec2(34.0, 34.0),
                                CornerRadius::same(17),
                                theme.surface_container_high,
                                theme.secondary_container,
                                Some("Thu gọn"),
                                |p, c, hovered| {
                                    let fg = if hovered {
                                        theme.on_secondary_container
                                    } else {
                                        theme.on_surface
                                    };
                                    icons::paint_chevron_up_down_icon(p, c, 15.0, true, fg);
                                },
                            )
                            .clicked()
                            {
                                close_requested = true;
                            }
                        });
                    });

                    ui.add_space(10.0);

                    let content_h = ui.available_height().max(120.0);
                    if wide {
                        let gap = 28.0_f32;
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
                                        artwork,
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
                                        artwork,
                                        inner_rect.width(),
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
    artwork: &mut ArtworkCache,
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
    let art_rect = paint_artwork_thumb(
        ui,
        artwork,
        track_opt.and_then(|t| t.artwork_url.as_deref()),
        track_opt.and_then(|t| t.title.chars().next()),
        vec2(art_dim, art_dim),
        CornerRadius::same(12),
        theme,
    );
    ui.painter().set(
        shadow_idx,
        egui::epaint::Shadow {
            offset: [0, 10],
            blur: 28,
            spread: 0,
            color: Color32::from_black_alpha(110),
        }
        .as_shape(art_rect, CornerRadius::same(12)),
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
                    16.5,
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
        ui.label(
            RichText::new(&loading.artist)
                .size(14.5)
                .color(theme.on_surface_variant),
        );
    } else {
        ui.label(
            RichText::new("Chưa có bài hát đang phát")
                .font(display_font_id(20.0))
                .color(theme.on_surface_variant),
        );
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

    Frame::new()
        .fill(theme.panel_fill(theme.surface_container_low))
        .corner_radius(CornerRadius::same(20))
        .stroke(Stroke::NONE)
        .inner_margin(Margin::same(16))
        .show(ui, |ui| {
            ui.set_width((panel_w - 32.0).max(200.0));
            ui.set_height((panel_h - 32.0).max(120.0));

            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Tiếp theo")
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
                            RichText::new(upcoming.len().to_string())
                                .monospace()
                                .size(11.0)
                                .color(theme.on_surface_variant),
                        );
                    });
            });

            ui.add_space(10.0);

            if upcoming.is_empty() {
                Frame::new()
                    .fill(theme.surface_container)
                    .corner_radius(CornerRadius::same(14))
                    .stroke(Stroke::NONE)
                    .inner_margin(Margin::same(14))
                    .show(ui, |ui| {
                        ui.vertical(|ui| {
                            ui.set_width(ui.available_width());
                            ui.label(
                                RichText::new("Chưa có bài tiếp theo trong hàng đợi.")
                                    .size(13.0)
                                    .color(theme.on_surface_variant),
                            );
                        });
                    });
            } else {
                egui::ScrollArea::vertical()
                    .id_salt("now_playing_up_next_scroll")
                    .auto_shrink([false, false])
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
                                theme.surface_container_high
                            } else {
                                theme.surface_container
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
            }
        });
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
}
