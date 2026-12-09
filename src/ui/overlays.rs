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
use crate::ui::preset::{CoverShape, TitleAlign};
use crate::ui::shell::{
    CLASSIC_BTN_W, NOTCH_HEIGHT, NOTCH_TOTAL_W, TOP_BAR_HEIGHT, handle_drag_response, lerp_color,
    paint_start_notch,
};
use crate::ui::theme::{
    BongTheme, ThemePreset, anim_bool_timed, attenuate_wash_color, bold, display_font_id,
    ease_out_cubic, regular, semibold, semibold_font_id,
};
use crate::ui::track_row::{
    ROW_PILL_RADIUS, TRACK_ROW_GAP, TRACK_ROW_HEIGHT, TRACK_THUMB_PX, TRACK_THUMB_RADIUS,
    ViewsActions, paint_row_thumb_overlay, row_pill_fill,
};

const TOAST_DURATION: Duration = Duration::from_millis(4500);
const QUEUE_DRAWER_W: f32 = 340.0;
const QUEUE_DRAWER_DOCK_MIN_W: f32 = 1000.0;
const QUEUE_DRAWER_ANIM_SECS: f32 = 0.30;
const NOW_PLAYING_ANIM_SECS: f32 = 0.28;
pub const NOW_PLAYING_PANEL_ANIM_SECS: f32 = 0.6;
pub const NOW_PLAYING_CROSSFADE_SECS: f32 = 0.55;
const NOW_PLAYING_TOP_STRIP_H: f32 = 44.0;

/// Computes `ytm-rs` Now Playing right `"Tiếp theo"` column visibility (`0.0..=1.0`) from linear `p`.
pub(crate) const NP_CONTENT_INSET_X: f32 = 36.0;
pub(crate) const NP_COL_GAP: f32 = 28.0;

/// Left cover column width: 42% of the content width.
pub(crate) fn np_col_width(content_w: f32) -> f32 {
    content_w * 0.42
}

/// Hero cover side, `ytm-rs` 1:1.
pub(crate) fn np_art_side(col_w: f32, col_h: f32) -> f32 {
    (col_w * 0.82).min(col_h - 120.0).clamp(180.0, 440.0)
}

pub fn np_panel_visibility(p: f32, np_queue_open: bool) -> f32 {
    let p = p.clamp(0.0, 1.0);
    if np_queue_open {
        ease_out_cubic(((p - 0.3) / 0.7).clamp(0.0, 1.0))
    } else {
        1.0 - ease_out_cubic(((1.0 - p) / 0.45).clamp(0.0, 1.0))
    }
}

/// Tracks previous track accent & cover art so Now Playing crossfades smoothly over `0.55s`
/// (including first track start from neutral background) and settles to `0 Hz` once `blend >= 1.0`.
#[derive(Debug, Clone, Default)]
pub struct NowPlayingTransition {
    pub current_track_id: Option<u64>,
    pub current_cover_url: Option<String>,
    pub last_accent: Option<Color32>,
    pub target_accent: Option<Color32>,
    pub prev_track_id: Option<u64>,
    pub prev_accent: Option<Color32>,
    pub prev_cover_url: Option<String>,
    pub art_changed_time: Option<f64>,
}

impl NowPlayingTransition {
    pub fn step_with_bg(
        &mut self,
        cur_id: Option<u64>,
        cur_url: Option<&str>,
        target_accent: Color32,
        neutral_bg: Color32,
        now_secs: f64,
        crossfade_secs: f32,
    ) -> (Color32, f32) {
        if cur_id != self.current_track_id {
            if cur_id.is_some() {
                let from_col = self.last_accent.unwrap_or(neutral_bg);
                self.prev_track_id = self.current_track_id;
                self.prev_accent = Some(from_col);
                self.prev_cover_url = self.current_cover_url.take();
                self.art_changed_time = Some(now_secs);
            } else {
                self.prev_track_id = None;
                self.prev_accent = None;
                self.prev_cover_url = None;
                self.art_changed_time = None;
            }
            self.current_track_id = cur_id;
            self.current_cover_url = cur_url.map(str::to_owned);
            self.target_accent = Some(target_accent);
        } else {
            if self.current_cover_url.as_deref() != cur_url {
                self.current_cover_url = cur_url.map(str::to_owned);
            }
            if cur_id.is_some() && self.target_accent != Some(target_accent) {
                self.prev_accent = Some(self.last_accent.unwrap_or(neutral_bg));
                self.target_accent = Some(target_accent);
                self.art_changed_time = Some(now_secs);
            }
        }

        let blend = if crossfade_secs <= 0.001 {
            self.art_changed_time = None;
            self.prev_track_id = None;
            self.prev_accent = None;
            self.prev_cover_url = None;
            1.0
        } else if let Some(changed_at) = self.art_changed_time {
            let raw_t = ((now_secs - changed_at) as f32 / crossfade_secs).clamp(0.0, 1.0);
            if raw_t >= 1.0 {
                self.art_changed_time = None;
                self.prev_track_id = None;
                self.prev_accent = None;
                self.prev_cover_url = None;
                1.0
            } else {
                ease_out_cubic(raw_t)
            }
        } else {
            1.0
        };

        let blended = if cur_id.is_none() {
            neutral_bg
        } else if blend < 1.0 {
            let from = self.prev_accent.unwrap_or(neutral_bg);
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

/// Decelerating ease-out curve for the `0.30s` Queue Drawer open/close transition.
pub fn queue_drawer_ease(raw_t: f32, opening: bool) -> f32 {
    let t = raw_t.clamp(0.0, 1.0);
    if opening {
        ease_out_cubic(t)
    } else {
        1.0 - ease_out_cubic(1.0 - t)
    }
}

/// Theme-derived `(fill, border)` for the Queue Drawer. The border is always `Stroke::NONE`:
/// the drawer is separated by tonal contrast and a soft left drop shadow only.
pub fn queue_drawer_surface(theme: &BongTheme, is_floating: bool) -> (Color32, Stroke) {
    let base = theme.surface_elevated();
    if theme.is_light {
        let fill = if is_floating && theme.glass_on {
            Color32::from_rgba_unmultiplied(base.r(), base.g(), base.b(), 240)
        } else {
            base
        };
        (fill, Stroke::NONE)
    } else {
        let fill = if theme.glass_on {
            let a = if is_floating { 232 } else { 219 }; // ~0.86 in docked Dark + glass
            Color32::from_rgba_unmultiplied(base.r(), base.g(), base.b(), a)
        } else {
            base
        };
        (fill, Stroke::NONE)
    }
}

/// Soft multi-stop drop shadow cast to the left of the drawer (`rect.left()`), no hard edge.
fn paint_queue_left_shadow(ctx: &egui::Context, theme: &BongTheme, rect: Rect) {
    const W: f32 = 28.0;
    let peak = if theme.is_light { 0.10 } else { 0.38 };
    let stops = [(0.0_f32, 0.0_f32), (0.45, 0.16), (0.78, 0.50), (1.0, 1.0)];
    let mut mesh = Mesh::default();
    for (t, k) in stops {
        let x = rect.left() - W + W * t;
        let c = Color32::from_black_alpha((peak * k * 255.0).round() as u8);
        mesh.colored_vertex(pos2(x, rect.top()), c);
        mesh.colored_vertex(pos2(x, rect.bottom()), c);
    }
    for i in 0..(stops.len() as u32 - 1) {
        let b = i * 2;
        mesh.add_triangle(b, b + 1, b + 2);
        mesh.add_triangle(b + 1, b + 3, b + 2);
    }
    ctx.layer_painter(egui::LayerId::new(
        Order::Foreground,
        egui::Id::new("bong_queue_left_shadow"),
    ))
    .add(Shape::mesh(mesh));
}

/// Renders the `0.30s` ease-out animated full-height (`y = 0.0`) right Side Queue Drawer (`ytm-rs` parity):
/// - `screen.width() >= 1000.0`: docks as `SidePanel::right("queue_drawer")` (`exact_width(drawer_w * q)`).
/// - `screen.width() < 1000.0`: floats as an `Area` sliding from `screen.right() - drawer_w * q`.
pub fn render_queue_drawer(
    ctx: &egui::Context,
    theme: &BongTheme,
    state: &AudioState,
    artwork: &mut ArtworkCache,
    open: bool,
    player_bar_h: f32,
    win_actions: &mut WindowActions,
) -> (ViewsActions, bool, bool) {
    let raw_q = ctx
        .animate_bool_with_time(
            egui::Id::new("queue-drawer"),
            open,
            theme.scaled_anim_secs(QUEUE_DRAWER_ANIM_SECS),
        )
        .clamp(0.0, 1.0);
    let q = queue_drawer_ease(raw_q, open).clamp(0.0, 1.0);
    let is_animating = raw_q > 0.0 && raw_q < 1.0;
    if is_animating {
        ctx.request_repaint_after(Duration::from_millis(16));
    }
    if q <= 0.01 {
        return (ViewsActions::default(), false, is_animating);
    }

    let mut actions = ViewsActions::default();
    let mut close_requested = false;
    let screen = ctx.screen_rect();
    let drawer_w = QUEUE_DRAWER_W.min((screen.width() - 24.0).max(220.0));
    let docked = screen.width() >= QUEUE_DRAWER_DOCK_MIN_W;

    if docked {
        let (base_drawer, _) = queue_drawer_surface(theme, false);
        let docked_fill = if theme.preset == ThemePreset::LinuxRice {
            theme.panel_fill(base_drawer)
        } else {
            base_drawer
        };
        egui::SidePanel::right("queue_drawer")
            .resizable(false)
            .exact_width((drawer_w * q).max(1.0))
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(docked_fill)
                    .stroke(Stroke::NONE)
                    .inner_margin(Margin::ZERO),
            )
            .show(ctx, |ui| {
                let clip_rect = ui.max_rect();
                ui.set_clip_rect(clip_rect);
                paint_queue_left_shadow(ctx, theme, clip_rect);
                let full_rect =
                    Rect::from_min_size(clip_rect.min, vec2(drawer_w, clip_rect.height()));
                render_queue_drawer_contents(
                    ui,
                    theme,
                    state,
                    artwork,
                    screen,
                    full_rect,
                    false,
                    &mut actions,
                    &mut close_requested,
                    win_actions,
                );
            });
    } else {
        let top = screen.top();
        let bottom = (screen.bottom() - player_bar_h).max(top + 80.0);
        let drawer_h = bottom - top;
        let x = screen.right() - drawer_w * q;
        let drawer_rect = Rect::from_min_size(pos2(x, top), vec2(drawer_w, drawer_h));
        let visible_clip =
            Rect::from_min_max(pos2(screen.left(), top), pos2(screen.right(), bottom));

        if open && drawer_rect.left() > screen.left() + 1.0 {
            let outside_rect =
                Rect::from_min_max(pos2(screen.left(), top), pos2(drawer_rect.left(), bottom));
            egui::Area::new(egui::Id::new("bong_queue_drawer_backdrop"))
                .order(Order::Foreground)
                .movable(false)
                .default_size(outside_rect.size())
                .fixed_pos(outside_rect.min)
                .constrain(false)
                .show(ctx, |ui| {
                    let (_, resp) = ui.allocate_exact_size(outside_rect.size(), Sense::click());
                    if resp.clicked() {
                        close_requested = true;
                    }
                });
        }

        let (floating_fill, _) = queue_drawer_surface(theme, true);
        egui::Area::new(egui::Id::new("bong_queue_drawer_overlay"))
            .order(Order::Foreground)
            .movable(false)
            .default_size(vec2(drawer_w, drawer_h))
            .fixed_pos(drawer_rect.min)
            .constrain(false)
            .show(ctx, |ui| {
                ui.set_clip_rect(visible_clip);
                let (panel_rect, _) =
                    ui.allocate_exact_size(vec2(drawer_w, drawer_h), Sense::click());
                ui.painter()
                    .rect_filled(panel_rect, CornerRadius::ZERO, floating_fill);
                paint_queue_left_shadow(ctx, theme, panel_rect);
                render_queue_drawer_contents(
                    ui,
                    theme,
                    state,
                    artwork,
                    screen,
                    panel_rect,
                    true,
                    &mut actions,
                    &mut close_requested,
                    win_actions,
                );
            });
    }

    (actions, close_requested, is_animating)
}

#[allow(clippy::too_many_arguments)]
fn render_queue_drawer_contents(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    state: &AudioState,
    artwork: &mut ArtworkCache,
    screen: Rect,
    panel_rect: Rect,
    is_floating: bool,
    actions: &mut ViewsActions,
    close_requested: &mut bool,
    win_actions: &mut WindowActions,
) {
    let notch_left = screen.right() - NOTCH_TOTAL_W;
    let notch_bottom = screen.top() + NOTCH_HEIGHT;
    let overlaps_notch = panel_rect.right() > notch_left + 1.0;

    // Top window-drag strip across the empty area above the drawer header (and left of `— □ ×`).
    let drag_h = if is_floating {
        TOP_BAR_HEIGHT.min(notch_bottom + 8.0)
    } else {
        notch_bottom + 8.0
    };
    let drag_right = if overlaps_notch {
        (notch_left - 4.0).min(panel_rect.right())
    } else {
        panel_rect.right()
    };
    if drag_right > panel_rect.left() + 8.0 {
        let drag_rect = Rect::from_min_max(
            panel_rect.min,
            pos2(drag_right, (panel_rect.top() + drag_h).min(panel_rect.bottom())),
        );
        let drag_resp = ui.interact(
            drag_rect,
            ui.make_persistent_id("bong_queue_drawer_top_drag"),
            Sense::click_and_drag(),
        );
        handle_drag_response(&drag_resp, win_actions);
    }

    let inner_rect = panel_rect.shrink2(vec2(14.0, 16.0));
    let notch_clearance = if overlaps_notch {
        ((notch_bottom + 8.0) - inner_rect.top()).max(0.0)
    } else {
        0.0
    };

    ui.scope_builder(
        UiBuilder::new()
            .max_rect(inner_rect)
            .layout(Layout::top_down(Align::Min)),
        |ui| {
            if notch_clearance > 0.0 {
                ui.add_space(notch_clearance);
            }

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(
                    RichText::new("Hàng đợi")
                        .font(display_font_id(17.0))
                        .color(theme.on_surface),
                );
                Frame::new()
                    .fill(if theme.is_light {
                        Color32::from_black_alpha(15)
                    } else {
                        Color32::from_white_alpha(18)
                    })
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
                        *close_requested = true;
                    }

                    let clear_btn = egui::Button::new(
                        RichText::new("Xóa").size(12.0).color(
                            if state.queue.is_empty() {
                                theme.text_faint
                            } else {
                                theme.on_surface
                            },
                        ),
                    )
                    .fill(Color32::from_white_alpha(18))
                    .corner_radius(CornerRadius::same(12));
                    if ui.add_enabled(!state.queue.is_empty(), clear_btn).clicked() {
                        actions.clear_queue = true;
                    }

                    let vibe_on = state.auto_radio_enabled;
                    let vibe_bg = if vibe_on {
                        theme.primary_container
                    } else {
                        Color32::from_white_alpha(18)
                    };
                    let vibe_hover = if vibe_on {
                        theme.primary_container.linear_multiply(1.1)
                    } else {
                        Color32::from_white_alpha(30)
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
                    .fill(Color32::from_white_alpha(10))
                    .corner_radius(CornerRadius::same(14))
                    .stroke(Stroke::NONE)
                    .inner_margin(Margin::same(14))
                    .show(ui, |ui| {
                        ui.vertical(|ui| {
                            ui.set_width(ui.available_width());
                            ui.label(
                                RichText::new("Hàng đợi đang trống.")
                                    .size(13.0)
                                    .color(theme.on_surface),
                            );
                            ui.add_space(2.0);
                            ui.label(
                                RichText::new(
                                    "Nhấn vào bài hát để phát hoặc nhấn + để thêm.",
                                )
                                .size(12.0)
                                .color(theme.on_surface_variant),
                            );
                        });
                    });
            } else {
                egui::ScrollArea::vertical()
                    .id_salt("global_queue_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = TRACK_ROW_GAP;
                        let row_w = ui.available_width();
                        for (idx, track) in state.queue.iter().enumerate() {
                            let is_cur = state.queue_index == Some(idx);
                            let row_outcome = render_queue_track_row(
                                ui,
                                theme,
                                artwork,
                                ("queue_drawer_row", idx, track.id),
                                track,
                                row_w,
                                is_cur,
                                state.is_playing,
                                true,
                            );
                            if row_outcome.remove_clicked {
                                actions.remove_queue_index = Some(idx);
                            } else if row_outcome.row_clicked {
                                actions.play_queue_index = Some(idx);
                            }
                        }
                    });
            }
        },
    );
}

/// Child `Ui` that never advances the parent cursor (`scope_builder` would pull it back up to the
/// thumbnail's bottom and shrink the row stride to ~45px).
fn child_no_advance(ui: &mut egui::Ui, builder: UiBuilder, f: impl FnOnce(&mut egui::Ui)) {
    let mut child = ui.new_child(builder);
    f(&mut child);
}

#[derive(Default)]
struct QueueRowOutcome {
    row_clicked: bool,
    remove_clicked: bool,
}

/// Shared 1:1 `ytm-rs` row renderer for both the Side Queue Drawer and Now Playing `"Tiếp theo"`.
#[allow(clippy::too_many_arguments)]
fn render_queue_track_row(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    artwork: &mut ArtworkCache,
    id_salt: impl std::hash::Hash,
    track: &Track,
    row_w: f32,
    is_current: bool,
    is_playing: bool,
    allow_remove: bool,
) -> QueueRowOutcome {
    let row_id = ui.make_persistent_id(id_salt);
    let (row_rect, row_resp) =
        ui.allocate_exact_size(vec2(row_w, TRACK_ROW_HEIGHT), Sense::click());
    let pointer_in = row_resp.hovered() || ui.rect_contains_pointer(row_rect);
    if pointer_in {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let opacity = ui.opacity();
    let hover_t = anim_bool_timed(ui.ctx(), row_id.with("hov"), pointer_in, 0.15);
    if let Some(fill) = row_pill_fill(is_current, hover_t) {
        ui.painter().rect_filled(
            row_rect,
            CornerRadius::same(ROW_PILL_RADIUS),
            fill.gamma_multiply(opacity),
        );
    }

    let cy = row_rect.center().y;
    let pad_x = 10.0_f32;
    let thumb_rounding = CornerRadius::same(TRACK_THUMB_RADIUS);
    let art_slot = Rect::from_min_size(
        pos2(row_rect.left() + pad_x, cy - TRACK_THUMB_PX * 0.5),
        vec2(TRACK_THUMB_PX, TRACK_THUMB_PX),
    );
    let mut art_rect = art_slot;
    child_no_advance(
        ui,
        UiBuilder::new()
            .max_rect(art_slot)
            .layout(Layout::left_to_right(Align::Center)),
        |ui| {
            art_rect = paint_artwork_thumb(
                ui,
                artwork,
                track.artwork_url.as_deref(),
                track.title.chars().next(),
                vec2(TRACK_THUMB_PX, TRACK_THUMB_PX),
                thumb_rounding,
                theme,
            );
        },
    );
    paint_row_thumb_overlay(
        ui,
        row_id.with("eq"),
        art_rect,
        thumb_rounding,
        is_current,
        is_playing,
        pointer_in,
    );

    let slot_w = 48.0_f32;
    let slot_rect = Rect::from_min_max(
        pos2((row_rect.right() - pad_x - slot_w).max(art_rect.right() + 14.0), cy - 13.0),
        pos2(row_rect.right() - pad_x, cy + 13.0),
    );
    let text_x = art_rect.right() + 14.0;
    let text_w = (slot_rect.left() - text_x - 8.0).max(48.0);

    let title_color = if is_current {
        let cover_acc = track
            .artwork_url
            .as_deref()
            .and_then(|u| artwork.accent_color(u));
        theme.active_row_title_color(cover_acc)
    } else {
        theme.on_surface
    }
    .gamma_multiply(opacity);

    let mut title_job = egui::text::LayoutJob::simple_singleline(
        track.title.clone(),
        semibold_font_id(14.5),
        title_color,
    );
    title_job.wrap = egui::text::TextWrapping {
        max_width: text_w,
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    let title_galley = ui.painter().layout_job(title_job);
    ui.painter()
        .galley(pos2(text_x, cy - 18.0), title_galley, title_color);

    let artist_color = theme.on_surface_variant.gamma_multiply(opacity);
    let mut artist_job = egui::text::LayoutJob::simple_singleline(
        track.artist.clone(),
        egui::FontId::proportional(13.0),
        artist_color,
    );
    artist_job.wrap = egui::text::TextWrapping {
        max_width: text_w,
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    let artist_galley = ui.painter().layout_job(artist_job);
    ui.painter()
        .galley(pos2(text_x, cy + 2.0), artist_galley, artist_color);

    let mut remove_clicked = false;
    child_no_advance(
        ui,
        UiBuilder::new()
            .max_rect(slot_rect)
            .layout(Layout::right_to_left(Align::Center)),
        |ui| {
            if allow_remove && pointer_in {
                let rm_resp = icons::icon_only_button(
                    ui,
                    vec2(24.0, 24.0),
                    CornerRadius::same(12),
                    Color32::TRANSPARENT,
                    theme.error_container,
                    Some("Xóa khỏi hàng đợi"),
                    |p, c, hovered| {
                        let fg = if hovered {
                            theme.error
                        } else {
                            theme.on_surface_variant
                        };
                        icons::paint_close_icon(p, c, 9.5, fg);
                    },
                );
                if rm_resp.clicked() {
                    remove_clicked = true;
                }
            } else {
                ui.add(
                    egui::Label::new(
                        RichText::new(format_duration_ms(track.duration_ms))
                            .monospace()
                            .size(12.0)
                            .color(theme.text_faint),
                    )
                    .selectable(false),
                );
            }
        },
    );

    QueueRowOutcome {
        row_clicked: !remove_clicked && row_resp.clicked(),
        remove_clicked,
    }
}

/// Renders the slide-up Now Playing overlay with a smooth dark gradient wash behind the artwork.
#[cfg_attr(not(test), allow(dead_code))]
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
    render_now_playing_overlay_with_vinyl(
        ctx,
        theme,
        state,
        liked_ids,
        artwork,
        open,
        np_queue_open,
        player_bar_h,
        transition,
        win_actions,
        0.0,
        0.0,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn render_now_playing_overlay_with_vinyl(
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
    vinyl_angle_rad: f32,
    bg_phase: f32,
) -> (ViewsActions, bool, bool) {
    let display_track = state
        .active_track
        .as_ref()
        .or(state.loading_track.as_ref());
    let cur_id = display_track.map(|tr| tr.id);
    let cur_url = display_track.and_then(|tr| tr.artwork_url.as_deref());

    let raw_t = ctx
        .animate_bool_with_time(
            egui::Id::new("now-playing-overlay"),
            open,
            theme.scaled_anim_secs(NOW_PLAYING_ANIM_SECS),
        )
        .clamp(0.0, 1.0);
    let t = ease_out_cubic(raw_t);
    let slide_animating = raw_t > 0.0 && raw_t < 1.0;
    if slide_animating {
        ctx.request_repaint_after(Duration::from_millis(16));
    }
    let crossfade_secs = theme.scaled_anim_secs(NOW_PLAYING_CROSSFADE_SECS);
    if t <= 0.001 {
        let idle_accent = cur_url
            .and_then(|u| artwork.accent_color(u))
            .unwrap_or(theme.primary);
        // Keep stepping while closed so the app-wide ambient wash crossfades smoothly from neutral.
        let (_, blend) = transition.step_with_bg(
            cur_id,
            cur_url,
            idle_accent,
            theme.surface,
            ctx.input(|i| i.time),
            crossfade_secs,
        );
        if blend < 1.0 {
            ctx.request_repaint_after(Duration::from_millis(16));
        }
        return (ViewsActions::default(), false, slide_animating || blend < 1.0);
    }

    let p = ctx
        .animate_bool_with_time(
            egui::Id::new("np-panel"),
            np_queue_open,
            theme.scaled_anim_secs(NOW_PLAYING_PANEL_ANIM_SECS),
        )
        .clamp(0.0, 1.0);
    let np_panel_animating = p > 0.0 && p < 1.0;
    if np_panel_animating {
        ctx.request_repaint_after(Duration::from_millis(16));
    }

    let now_secs = ctx.input(|i| i.time);
    let cur_tex = cur_url.and_then(|u| artwork.get_or_request(ctx, u));
    let backdrop_tex = if theme.flat_bg {
        None
    } else {
        artwork.backdrop_texture(ctx, cur_url, theme.classic.bg_saturation)
    };
    let target_accent = cur_url
        .and_then(|u| artwork.accent_color(u))
        .unwrap_or(theme.primary);
    let (accent, blend) = transition.step_with_bg(
        cur_id,
        cur_url,
        target_accent,
        theme.surface,
        now_secs,
        crossfade_secs,
    );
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
    let is_animating = slide_animating || blend < 1.0 || np_panel_animating;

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
    // Backdrop sheet runs behind the translucent Player Bar down to `screen.bottom()`.
    let visible_clip = Rect::from_min_max(pos2(screen.left(), top), pos2(screen.right(), screen.bottom()));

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

            let base_fill = if theme.flat_bg {
                theme.flat_color.unwrap_or(theme.surface)
            } else if theme.preset == ThemePreset::LinuxRice {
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
            let backdrop = np_backdrop_rect(panel_rect, player_bar_h);
            painter.rect_filled(backdrop, CornerRadius::ZERO, base_fill);
            if let (false, Some(tex)) = (theme.flat_bg, backdrop_tex) {
                let drifting = theme.anim_bg && theme.bg_speed > 0.0;
                let uv = crate::ui::backdrop::drift_uv(bg_phase, theme.bg_speed, drifting);
                let scrim = crate::ui::shell::backdrop_scrim(theme, theme.classic.np_dim);
                crate::ui::backdrop::paint_cover_backdrop(painter, backdrop, tex, uv, scrim);
                if drifting {
                    let wash = attenuate_wash_color(
                        accent,
                        theme.dim_bright,
                        theme.bg_brightness,
                        theme.is_light,
                    );
                    let glows = painter.with_clip_rect(backdrop);
                    crate::ui::shell::paint_drift_glows(&glows, backdrop, theme, wash, bg_phase);
                }
            } else if !theme.flat_bg && theme.classic.ambient_cover_sync {
                let wash = attenuate_wash_color(
                    accent,
                    theme.dim_bright,
                    theme.bg_brightness,
                    theme.is_light,
                );
                painter.add(Shape::mesh(now_playing_wash_mesh(backdrop, wash)));
            }

            let drag_left = if theme.classic_titlebar {
                let close_center = pos2(panel_rect.left() + 34.0, panel_rect.top() + 28.0);
                let close_rect = Rect::from_center_size(close_center, vec2(34.0, 34.0));
                let close_id = ui.make_persistent_id("bong_np_classic_close");
                let close_resp = ui.interact(close_rect, close_id, Sense::click());
                let close_hovered = close_resp.hovered();
                if close_hovered {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }
                let h = anim_bool_timed(
                    ctx,
                    close_id.with("hov"),
                    close_hovered,
                    theme.scaled_anim_secs(0.15),
                );
                let circle_fill = if theme.is_light {
                    Color32::from_black_alpha((14.0 + 20.0 * h).round() as u8)
                } else {
                    Color32::from_white_alpha((16.0 + 24.0 * h).round() as u8)
                };
                painter.circle_filled(close_center, 17.0, circle_fill);
                icons::paint_chevron_up_down_icon(
                    painter,
                    close_center,
                    16.0,
                    true,
                    lerp_color(theme.on_surface_variant, theme.on_surface, h),
                );
                if close_resp.on_hover_text("Thu gọn (Esc)").clicked() {
                    close_requested = true;
                }
                close_rect.right() + 10.0
            } else {
                // Top-left compact `v` close pill (`ytm-rs` parity) + empty top window-drag strip.
                let notch_painter = ctx.layer_painter(egui::LayerId::new(
                    Order::Foreground,
                    egui::Id::new("bong_np_start_notch_gfx"),
                ));
                let notch_body = paint_start_notch(
                    &notch_painter,
                    pos2(screen.left(), screen.top()),
                    1.0 / ctx.pixels_per_point(),
                );
                let close_pill_rect = Rect::from_min_size(
                    pos2(screen.left() + 3.0, screen.top() + 3.0),
                    vec2(30.0, 24.0),
                );
                let close_id = ui.make_persistent_id("bong_np_top_left_close");
                let close_resp = ui.interact(close_pill_rect, close_id, Sense::click());
                let close_hovered = close_resp.hovered();
                if close_hovered {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }
                let h = anim_bool_timed(
                    ctx,
                    close_id.with("hov"),
                    close_hovered,
                    theme.scaled_anim_secs(0.15),
                );
                notch_painter.rect_filled(
                    close_pill_rect,
                    CornerRadius::same(7),
                    Color32::from_white_alpha((0.14 * h * 255.0).round() as u8),
                );
                icons::paint_chevron_up_down_icon(
                    &notch_painter,
                    close_pill_rect.center(),
                    16.0,
                    true,
                    lerp_color(theme.on_surface_variant, Color32::WHITE, h),
                );
                if close_resp.on_hover_text("Thu gọn (Esc)").clicked() {
                    close_requested = true;
                }
                notch_body.right() + 8.0
            };

            let right_reserve = if theme.classic_titlebar {
                CLASSIC_BTN_W * 3.0 + 8.0
            } else {
                NOTCH_TOTAL_W + 8.0
            };
            let drag_right = (panel_rect.right() - right_reserve).max(drag_left);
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
                pos2(panel_rect.left() + NP_CONTENT_INSET_X, (panel_rect.top() + 48.0).min(panel_rect.bottom())),
                pos2((panel_rect.right() - NP_CONTENT_INSET_X).max(panel_rect.left() + NP_CONTENT_INSET_X), (panel_rect.bottom() - 16.0).max(panel_rect.top() + 48.0)),
            );
            ui.scope_builder(
                UiBuilder::new()
                    .max_rect(inner_rect)
                    .layout(Layout::top_down(Align::Min)),
                |ui| {
                    let content_h = ui.available_height().max(120.0);
                    if wide {
                        let gap = NP_COL_GAP;
                        let left_w = np_col_width(inner_rect.width());
                        let right_w = (inner_rect.width() - left_w - gap).max(0.0);
                        let glide = ease_out_cubic(p);
                        let panel_vis = np_panel_visibility(p, np_queue_open);

                        let col_panel =
                            Rect::from_min_size(inner_rect.min, vec2(left_w, content_h));
                        let col_art = Rect::from_center_size(
                            pos2(inner_rect.center().x, inner_rect.top() + content_h * 0.5),
                            vec2(left_w, content_h),
                        );
                        let stage_rect = Rect::from_min_max(
                            col_art.min.lerp(col_panel.min, glide),
                            col_art.max.lerp(col_panel.max, glide),
                        );

                        ui.scope_builder(
                            UiBuilder::new()
                                .max_rect(stage_rect)
                                .layout(Layout::top_down(Align::Center)),
                            |lui| {
                                render_now_playing_stage(
                                    lui,
                                    theme,
                                    state,
                                    liked_ids,
                                    cur_tex,
                                    prev_tex,
                                    blend,
                                    vinyl_angle_rad,
                                    stage_rect.width(),
                                    content_h,
                                    &mut actions,
                                    &mut close_requested,
                                );
                            },
                        );

                        if panel_vis > 0.001 {
                            let right_base = Rect::from_min_size(
                                pos2(col_panel.right() + gap, inner_rect.top()),
                                vec2(right_w, content_h),
                            );
                            let right_rect =
                                right_base.translate(vec2(28.0 * (1.0 - panel_vis), 0.0));
                            ui.scope_builder(
                                UiBuilder::new()
                                    .max_rect(right_rect)
                                    .layout(Layout::top_down(Align::Min)),
                                |rui| {
                                    rui.multiply_opacity(panel_vis);
                                    render_up_next_panel(
                                        rui,
                                        theme,
                                        state,
                                        artwork,
                                        right_w,
                                        content_h,
                                        &mut actions,
                                    );
                                },
                            );
                        }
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
                                        vinyl_angle_rad,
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
    vinyl_angle_rad: f32,
    stage_w: f32,
    stage_h: f32,
    actions: &mut ViewsActions,
    close_requested: &mut bool,
) {
    let art_dim = np_art_side(stage_w, stage_h);
    let top_pad = ((stage_h - (art_dim + 150.0)) * 0.35).max(8.0);
    ui.add_space(top_pad);

    let track_opt = state
        .active_track
        .as_ref()
        .or(state.loading_track.as_ref());

    let shadow_idx = ui.painter().add(Shape::Noop);
    let art_size = vec2(art_dim, art_dim);
    let is_vinyl = theme.classic.cover_shape == CoverShape::SpinningRecord;
    let art_rounding = if is_vinyl {
        CornerRadius::same((art_dim * 0.5).round().min(255.0) as u8)
    } else {
        CornerRadius::same(theme.classic.cover_radius)
    };
    let (art_rect, _) = ui.allocate_exact_size(art_size, Sense::empty());
    let brightness = theme.classic.cover_brightness.clamp(0.4, 1.0);
    let base_tint = Color32::from_gray((brightness * 255.0).round() as u8);

    if is_vinyl {
        if blend < 1.0 {
            if let Some(prev_id) = prev_tex {
                paint_vinyl_disc(ui.painter(), art_rect, Some(prev_id), vinyl_angle_rad, base_tint, theme);
            }
            let cur_tint = base_tint.gamma_multiply(blend);
            paint_vinyl_disc(ui.painter(), art_rect, cur_tex, vinyl_angle_rad, cur_tint, theme);
        } else {
            paint_vinyl_disc(ui.painter(), art_rect, cur_tex, vinyl_angle_rad, base_tint, theme);
        }
    } else if blend < 1.0 {
        if let Some(prev_id) = prev_tex {
            egui::Image::from_texture(egui::load::SizedTexture::new(prev_id, art_size))
                .corner_radius(art_rounding)
                .tint(base_tint)
                .paint_at(ui, art_rect);
        } else {
            ui.painter()
                .rect_filled(art_rect, art_rounding, theme.surface_container_high);
        }
        let tint = base_tint.gamma_multiply(blend);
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
            .tint(base_tint)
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
            color: Color32::from_black_alpha(if theme.is_light { 54 } else { 110 }),
        }
        .as_shape(art_rect, art_rounding),
    );

    ui.add_space(18.0);

    if let Some(track) = state.active_track.as_ref() {
        let left_title = theme.classic.title_align == TitleAlign::Left;
        let max_text_w = if left_title {
            art_dim
        } else {
            (art_dim + 48.0).min((stage_w - 24.0).max(200.0))
        };
        if theme.classic.show_title {
            render_now_playing_title_and_artist(
                ui,
                theme,
                &track.title,
                &track.artist,
                &track.permalink_url,
                max_text_w,
                actions,
                close_requested,
            );
        }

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
        let max_text_w = if theme.classic.title_align == TitleAlign::Left {
            art_dim
        } else {
            (art_dim + 48.0).min((stage_w - 24.0).max(200.0))
        };
        if theme.classic.show_title {
            render_now_playing_title_and_artist(
                ui,
                theme,
                &loading.title,
                &loading.artist,
                &loading.permalink_url,
                max_text_w,
                actions,
                close_requested,
            );
        }
    } else {
        ui.label(
            RichText::new("Chưa có bài hát đang phát")
                .font(semibold_font_id(20.0))
                .color(theme.on_surface_variant),
        );
    }
}

/// Renders 1:1 `ytm-rs` Now Playing cover-column typography:
/// crisp `Color32::WHITE` title (`22.0px` semibold, centered to cover width) + `TEXT_DIM`
/// (`rgb(178, 172, 186)`) artist at `14.5px` regular spaced `title_px * 1.4` below title top.
#[allow(clippy::too_many_arguments)]
fn render_now_playing_title_and_artist(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    title: &str,
    artist: &str,
    permalink_url: &str,
    max_text_w: f32,
    actions: &mut ViewsActions,
    close_requested: &mut bool,
) {
    let center = theme.classic.title_align == TitleAlign::Center;
    let title_px = theme.classic.title_px;
    let artist_px = theme.classic.artist_px;
    let title_font = if theme.classic.title_bold {
        bold(title_px)
    } else {
        semibold(title_px)
    };
    let mut title_job = egui::text::LayoutJob {
        halign: if center { Align::Center } else { Align::LEFT },
        wrap: egui::text::TextWrapping {
            max_width: max_text_w,
            max_rows: 2,
            break_anywhere: false,
            overflow_character: Some('…'),
        },
        ..Default::default()
    };
    title_job.append(
        title,
        0.0,
        egui::text::TextFormat {
            font_id: title_font,
            color: theme.on_surface,
            ..Default::default()
        },
    );
    let title_galley = ui.painter().layout_job(title_job);

    let artist_base = theme
        .classic
        .artist_alpha
        .map_or(theme.on_surface_variant, |a| theme.on_surface.gamma_multiply(a));
    let mut artist_job = egui::text::LayoutJob::simple_singleline(
        artist.to_owned(),
        regular(artist_px),
        artist_base,
    );
    artist_job.wrap = egui::text::TextWrapping {
        max_width: max_text_w,
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    let artist_galley = ui.painter().layout_job(artist_job);

    let artist_offset_y = if title_galley.rows.len() <= 1 {
        title_px * 1.4
    } else {
        (title_galley.size().y + 6.0).max(title_px * 1.4)
    };
    let artist_h = artist_galley.size().y.max(artist_px + 2.5);
    let block_h = artist_offset_y + artist_h;
    let (block_rect, _) = ui.allocate_exact_size(vec2(max_text_w, block_h), Sense::empty());

    // `halign = Center` anchors rows around `pos.x`; `Left` anchors at the block's left edge.
    let title_x = if center { block_rect.center().x } else { block_rect.left() };
    ui.painter()
        .galley(pos2(title_x, block_rect.top()), title_galley, theme.on_surface);

    let artist_w = artist_galley.size().x.min(max_text_w).max(1.0);
    let artist_left = if center {
        block_rect.center().x - artist_w * 0.5
    } else {
        block_rect.left()
    };
    let artist_rect = Rect::from_min_size(
        pos2(artist_left, block_rect.top() + artist_offset_y),
        vec2(artist_w, artist_h),
    );
    let artist_resp = ui.interact(
        artist_rect,
        ui.make_persistent_id(("np_stage_artist", artist)),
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
        pos2(
            artist_rect.left(),
            artist_rect.center().y - artist_galley.size().y * 0.5,
        ),
        artist_galley,
        artist_fg,
    );
    if artist_hovered {
        let ul_y = (artist_rect.bottom() - 1.0).min(artist_rect.center().y + 8.5);
        ui.painter().line_segment(
            [pos2(artist_rect.left(), ul_y), pos2(artist_rect.right(), ul_y)],
            Stroke::new(1.0_f32, theme.on_surface.gamma_multiply(0.75)),
        );
    }
    if artist_resp.clicked() {
        actions.open_artist_by_name = Some((artist.to_owned(), permalink_url.to_owned()));
        *close_requested = true;
    }
}

fn paint_vinyl_disc(
    painter: &egui::Painter,
    rect: Rect,
    tex_id: Option<egui::TextureId>,
    angle_rad: f32,
    tint: Color32,
    theme: &BongTheme,
) {
    const SEGS: usize = 48;
    let c = rect.center();
    let r = rect.width().min(rect.height()) * 0.5;
    if let Some(tid) = tex_id {
        let mut mesh = Mesh::with_texture(tid);
        mesh.vertices.push(egui::epaint::Vertex {
            pos: c,
            uv: pos2(0.5, 0.5),
            color: tint,
        });
        for i in 0..=SEGS {
            let theta = (i as f32 / SEGS as f32) * std::f32::consts::TAU;
            let rot = theta - angle_rad;
            mesh.vertices.push(egui::epaint::Vertex {
                pos: pos2(c.x + theta.cos() * r, c.y + theta.sin() * r),
                uv: pos2(0.5 + 0.5 * rot.cos(), 0.5 + 0.5 * rot.sin()),
                color: tint,
            });
        }
        for i in 0..SEGS {
            mesh.add_triangle(0, 1 + i as u32, 2 + i as u32);
        }
        painter.add(Shape::mesh(mesh));
    } else {
        painter.circle_filled(c, r, theme.surface_container_high);
    }

    // Vinyl outer rim + subtle concentric grooves + center spindle hole.
    painter.circle_stroke(c, r - 1.0, Stroke::new(2.0_f32, Color32::from_black_alpha(150)));
    for frac in [0.84_f32, 0.66_f32, 0.48_f32] {
        painter.circle_stroke(
            c,
            r * frac,
            Stroke::new(0.8_f32, Color32::from_white_alpha(22)),
        );
    }
    painter.circle_filled(c, (r * 0.14).max(12.0), Color32::from_rgb(18, 18, 22));
    painter.circle_stroke(
        c,
        (r * 0.14).max(12.0),
        Stroke::new(1.5_f32, Color32::from_white_alpha(48)),
    );
    painter.circle_filled(c, (r * 0.055).max(4.5), theme.surface);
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
                    .fill(if theme.is_light {
                        Color32::from_black_alpha(15)
                    } else {
                        Color32::from_white_alpha(18)
                    })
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
                        ui.spacing_mut().item_spacing.y = TRACK_ROW_GAP;
                        let row_w = ui.available_width();
                        for (idx, track) in upcoming {
                            let row_outcome = render_queue_track_row(
                                ui,
                                theme,
                                artwork,
                                ("np_up_next_row", idx, track.id),
                                track,
                                row_w,
                                false,
                                state.is_playing,
                                false,
                            );
                            if row_outcome.row_clicked {
                                actions.play_queue_index = Some(idx);
                            }
                        }
                    });
            });
    }
}

/// Now Playing backdrop: the content panel extended down behind the Player Bar.
pub(crate) fn np_backdrop_rect(panel_rect: Rect, player_bar_h: f32) -> Rect {
    Rect::from_min_size(
        panel_rect.min,
        vec2(panel_rect.width(), panel_rect.height() + player_bar_h),
    )
}

pub(crate) fn now_playing_wash_mesh(rect: Rect, accent: Color32) -> Mesh {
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
    fn now_playing_split_is_42_28_58_and_art_side_formula() {
        let content_w = 1000.0_f32;
        let col_w = np_col_width(content_w);
        assert_eq!(col_w, 420.0);
        assert_eq!(NP_COL_GAP, 28.0);
        assert_eq!(content_w - col_w - NP_COL_GAP, 552.0);
        assert_eq!(np_art_side(420.0, 700.0), 420.0 * 0.82);
        assert_eq!(np_art_side(420.0, 250.0), 180.0);
        assert_eq!(np_art_side(900.0, 900.0), 440.0);
    }

    #[test]
    fn np_backdrop_reaches_screen_bottom() {
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 700.0));
        let panel = Rect::from_min_max(screen.min, pos2(1000.0, 700.0 - 84.0));
        assert_eq!(np_backdrop_rect(panel, 84.0).bottom(), screen.bottom());
    }

    #[test]
    fn queue_row_pills_are_disjoint_and_subtle() {
        let a = Rect::from_min_size(pos2(0.0, 0.0), vec2(300.0, TRACK_ROW_HEIGHT));
        let b = a.translate(vec2(0.0, TRACK_ROW_HEIGHT + TRACK_ROW_GAP));
        assert!(a.bottom() < b.top());
        assert!(row_pill_fill(false, 0.0).is_none());
        let max = row_pill_fill(false, 1.0).unwrap().a();
        assert!(max <= 19);
    }

    #[test]
    fn up_next_rows_render_disjoint_pills_and_start_notch_matches_end_notch() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let theme = BongTheme::from_preset(ThemePreset::BongWarm);
        let ctx = egui::Context::default();
        crate::ui::theme::configure_vietnamese_fonts(&ctx);
        theme.apply(&ctx);
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0))),
            ..Default::default()
        };
        let (mut rects, mut body) = (Vec::new(), Rect::NOTHING);
        let _ = ctx.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = TRACK_ROW_GAP;
                for i in 0..2u64 {
                    let t = sample_track(i);
                    let before = ui.cursor().top();
                    render_queue_track_row(ui, &theme, &mut artwork, ("t", i), &t, 300.0, false, false, false);
                    rects.push((before, ui.min_rect().bottom()));
                }
            });
            let p = ctx.layer_painter(egui::LayerId::new(Order::Foreground, egui::Id::new("t_notch")));
            body = paint_start_notch(&p, Pos2::ZERO, 1.0);
        });
        let row0_bottom = rects[0].0 + TRACK_ROW_HEIGHT;
        assert!(row0_bottom + 4.0 <= rects[1].0 + 0.01, "{rects:?}");
        assert!(row_pill_fill(false, 1.0).unwrap().a() <= 18);
        assert_eq!(crate::ui::shell::NOTCH_FILL, Color32::from_black_alpha(107));
        assert_eq!(body.min, Pos2::ZERO);
        assert_eq!(body.size(), vec2(41.0, 32.0));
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
        // Floating viewport (< 1000px) uses overlay Area + outside-click dismiss backdrop.
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(920.0, 720.0));

        // Warm animation to fully open.
        for step in [0.0, 0.4] {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(step),
                    ..Default::default()
                },
                |ctx| {
                    let mut win = WindowActions::default();
                    let _ = render_queue_drawer(ctx, &theme, &state, &mut artwork, true, 72.0, &mut win);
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
                let mut win = WindowActions::default();
                let _ = render_queue_drawer(ctx, &theme, &state, &mut artwork, true, 72.0, &mut win);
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
                let mut win = WindowActions::default();
                let (_, req_close, _) =
                    render_queue_drawer(ctx, &theme, &state, &mut artwork, true, 72.0, &mut win);
                closed = req_close;
            },
        );
        assert!(closed, "clicking outside floating Queue Drawer on main content must dismiss it");
    }

    #[test]
    fn docked_queue_drawer_spans_full_height_from_y0_animates_0_to_1_to_0_and_settles_to_zero_hz() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let ctx = egui::Context::default();
        crate::ui::theme::configure_vietnamese_fonts(&ctx);
        let theme = BongTheme::from_preset(ThemePreset::BongWarm);
        theme.apply(&ctx);
        let state = AudioState {
            is_playing: false,
            is_buffering: false,
            is_crossfading: false,
            next_ready: false,
            position_ms: 0,
            duration_ms: 180_000,
            active_track: Some(sample_track(1)),
            loading_track: None,
            queue: vec![sample_track(1), sample_track(2), sample_track(3)],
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
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 720.0));

        // Warm pass 0 (clears one-time `set_fonts` repaint) -> closed at t = 0.0 emits 0 Hz idle.
        for _ in 0..2 {
            let closed_out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(0.0),
                    ..Default::default()
                },
                |ctx| {
                    let mut win = WindowActions::default();
                    let (_, _, anim) = render_queue_drawer(
                        ctx,
                        &theme,
                        &state,
                        &mut artwork,
                        false,
                        72.0,
                        &mut win,
                    );
                    assert!(!anim);
                },
            );
            if closed_out.viewport_output[&egui::ViewportId::ROOT].repaint_delay == Duration::MAX {
                break;
            }
        }
        let closed_out = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.0),
                ..Default::default()
            },
            |ctx| {
                let mut win = WindowActions::default();
                let (_, _, anim) =
                    render_queue_drawer(ctx, &theme, &state, &mut artwork, false, 72.0, &mut win);
                assert!(!anim);
            },
        );
        assert_eq!(
            closed_out.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
            Duration::MAX
        );

        // 2) Opening mid-flight at t = 0.10 (< 0.25s) -> animating == true, partial docked width.
        let mid_open = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.10),
                ..Default::default()
            },
            |ctx| {
                egui::TopBottomPanel::bottom("test_pbar")
                    .exact_height(72.0)
                    .show(ctx, |_| {});
                let mut win = WindowActions::default();
                let (_, _, anim) =
                    render_queue_drawer(ctx, &theme, &state, &mut artwork, true, 72.0, &mut win);
                assert!(anim, "Queue Drawer must animate smoothly during 0.25s open");
                let rem = ctx.available_rect();
                assert!(
                    rem.width() < 1280.0 && rem.width() > 1280.0 - QUEUE_DRAWER_W,
                    "docked SidePanel::right must partially shrink available width mid-slide, got {}",
                    rem.width()
                );
            },
        );
        assert!(
            mid_open.viewport_output[&egui::ViewportId::ROOT].repaint_delay
                <= Duration::from_millis(20)
        );

        // 3) Settled open at t = 0.40 -> 0.42 (>= 0.25s): 1st pass lands at final 340px width,
        // 2nd pass confirms unchanged SidePanel/ScrollArea rect -> 0 Hz idle (Duration::MAX).
        let mut open_out = egui::FullOutput::default();
        for step in [0.40, 0.42] {
            open_out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(step),
                    ..Default::default()
                },
                |ctx| {
                    egui::TopBottomPanel::bottom("test_pbar")
                        .exact_height(72.0)
                        .show(ctx, |_| {});
                    let mut win = WindowActions::default();
                    let (_, _, anim) =
                        render_queue_drawer(ctx, &theme, &state, &mut artwork, true, 72.0, &mut win);
                    assert!(!anim, "settled open Queue Drawer must report 0 active animation");
                    assert!(
                        (ctx.available_rect().width() - (1280.0 - QUEUE_DRAWER_W)).abs() < 1.0,
                        "settled docked Queue Drawer must claim full 340px width"
                    );
                },
            );
        }
        assert_eq!(
            open_out.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
            Duration::MAX,
            "settled open Queue Drawer must stop repainting (0 Hz idle)"
        );
        let drawer_bg = open_out
            .shapes
            .iter()
            .find_map(|cs| match &cs.shape {
                Shape::Rect(r) if r.fill == queue_drawer_surface(&theme, false).0 => Some(r.rect),
                _ => None,
            })
            .expect("docked unified drawer surface rect");
        assert!(
            (drawer_bg.top() - 0.0).abs() < 0.5 && (drawer_bg.bottom() - (720.0 - 72.0)).abs() < 0.5,
            "docked Queue Drawer must span continuously from y = 0.0 to player bar top, got {drawer_bg:?}"
        );
        let row_pills: Vec<&egui::epaint::RectShape> = open_out
            .shapes
            .iter()
            .filter_map(|cs| match &cs.shape {
                Shape::Rect(r)
                    if r.corner_radius == CornerRadius::same(ROW_PILL_RADIUS)
                        && r.rect.width() > 200.0 =>
                {
                    Some(r)
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            row_pills.len(),
            1,
            "2 inactive queue rows must stay 100% transparent at rest; only active row gets 14px pill"
        );

        // 4) Closing mid-flight at t = 0.50 -> animates 1 -> 0, then settles at t = 0.80 to 0 Hz idle.
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.50),
                ..Default::default()
            },
            |ctx| {
                let mut win = WindowActions::default();
                let (_, _, anim) =
                    render_queue_drawer(ctx, &theme, &state, &mut artwork, false, 72.0, &mut win);
                assert!(anim, "Queue Drawer must animate smoothly during 0.25s close");
            },
        );
        let mut settled_closed = egui::FullOutput::default();
        for step in [0.85, 0.87] {
            settled_closed = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(step),
                    ..Default::default()
                },
                |ctx| {
                    let mut win = WindowActions::default();
                    let (_, _, anim) = render_queue_drawer(
                        ctx,
                        &theme,
                        &state,
                        &mut artwork,
                        false,
                        72.0,
                        &mut win,
                    );
                    assert!(!anim);
                },
            );
        }
        assert_eq!(
            settled_closed.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
            Duration::MAX,
            "closed Queue Drawer must settle back to 0 Hz idle"
        );
    }

    #[test]
    fn now_playing_np_panel_glide_and_panel_vis_animate_and_settle_cleanly() {
        assert!((np_panel_visibility(0.0, true) - 0.0).abs() < 1e-5);
        assert!((np_panel_visibility(0.3, true) - 0.0).abs() < 1e-5);
        assert!(np_panel_visibility(0.65, true) > 0.5 && np_panel_visibility(0.65, true) < 1.0);
        assert!((np_panel_visibility(1.0, true) - 1.0).abs() < 1e-5);

        assert!((np_panel_visibility(1.0, false) - 1.0).abs() < 1e-5);
        assert!(np_panel_visibility(0.8, false) > 0.0 && np_panel_visibility(0.8, false) < 1.0);
        assert!((np_panel_visibility(0.55, false) - 0.0).abs() < 1e-5);
        assert!((np_panel_visibility(0.0, false) - 0.0).abs() < 1e-5);

        // Verify headless `egui::Context` cover x-center glides smoothly between centered (`p=0`)
        // and left column (`p=1`) and settles to `0 Hz` idle.
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let ctx = egui::Context::default();
        crate::ui::theme::configure_vietnamese_fonts(&ctx);
        let theme = BongTheme::from_preset(ThemePreset::BongWarm);
        theme.apply(&ctx);
        let url = "https://i1.sndcdn.com/artworks-glide-test-large.jpg";
        artwork.insert_image(
            &ctx,
            url.to_string(),
            egui::ColorImage::new([8, 8], Color32::from_rgb(180, 90, 60)),
        );
        let mut track = sample_track(10);
        track.artwork_url = Some(url.to_string());
        let state = AudioState {
            is_playing: false,
            is_buffering: false,
            is_crossfading: false,
            next_ready: false,
            position_ms: 0,
            duration_ms: 180_000,
            active_track: Some(track),
            loading_track: None,
            queue: vec![sample_track(10), sample_track(11)],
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

        let find_cover_cx = |out: &egui::FullOutput| -> f32 {
            out.shapes
                .iter()
                .find_map(|cs| match &cs.shape {
                    Shape::Rect(r)
                        if r.corner_radius == CornerRadius::same(12)
                            && (r.rect.width() - r.rect.height()).abs() < 0.5
                            && r.rect.width() >= 199.0 =>
                    {
                        Some(r.rect.center().x)
                    }
                    _ => None,
                })
                .expect("cover rect")
        };

        // Settle open with `np_queue_open = false` (centered at 640.0).
        let mut centered_out = egui::FullOutput::default();
        for step in [0.0, 0.60, 0.65] {
            centered_out = ctx.run(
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
        let cx_centered = find_cover_cx(&centered_out);
        assert!((cx_centered - 640.0).abs() <= 1.0);

        // Toggle `np_queue_open = true` at t = 1.00, then sample mid-glide at t = 1.20 (0.20s / 0.60s).
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(1.00),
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
                    true,
                    72.0,
                    &mut transition,
                    &mut win,
                );
            },
        );
        let mid_glide = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(1.20),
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
                assert!(anim);
            },
        );
        let cx_mid = find_cover_cx(&mid_glide);

        // Settle at t = 1.70..1.72 -> left-column position + 0 Hz idle.
        let mut left_out = egui::FullOutput::default();
        for step in [1.70, 1.72] {
            left_out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(step),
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
                    assert!(!anim);
                },
            );
        }
        let cx_left = find_cover_cx(&left_out);
        assert!(
            cx_left < cx_mid && cx_mid < cx_centered,
            "cover must glide monotonically left -> mid -> center: left={cx_left}, mid={cx_mid}, center={cx_centered}"
        );
        assert_eq!(
            left_out.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
            Duration::MAX
        );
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

        // Settle slide-up animation + 0.55s first-play crossfade at y = 0.0 on Track A.
        for step in [0.0, 0.60] {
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
                time: Some(0.65),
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

        // Advance past 0.55s (t = 1.57s) -> crossfade completes while 0.60s `np-panel` glide finishes at t = 1.65s.
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(1.57),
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
                assert_eq!(
                    transition.art_changed_time, None,
                    "0.55s cover/wash crossfade must complete by +0.57s"
                );
                assert!(
                    anim,
                    "0.60s np-panel glide opened at t=1.00s must still be finishing at t=1.57s"
                );
            },
        );

        let mut done_out = egui::FullOutput::default();
        for step in [1.65, 1.67] {
            done_out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(step),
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
                    assert!(!anim, "both 0.45s crossfade and 0.60s np-panel glide must settle");
                    assert_eq!(transition.art_changed_time, None);
                },
            );
        }
        assert_eq!(
            done_out.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
            Duration::MAX,
            "settled Now Playing after crossfade + np-panel glide must emit 0 Hz idle repaints"
        );
    }

    #[test]
    fn first_play_now_playing_transition_crossfades_from_neutral_bg_and_settles() {
        let mut transition = NowPlayingTransition::default();
        let neutral = Color32::from_rgb(0x0C, 0x0A, 0x0E);
        let target = Color32::from_rgb(0xFA, 0x24, 0x3C);
        let (col0, blend0) =
            transition.step_with_bg(Some(1), None, target, neutral, 10.0, 0.55);
        assert_eq!(blend0, 0.0);
        assert_eq!(col0, neutral);

        let (col_mid, blend_mid) =
            transition.step_with_bg(Some(1), None, target, neutral, 10.15, 0.55);
        assert!(blend_mid > 0.0 && blend_mid < 1.0);
        assert_ne!(col_mid, neutral);
        assert_ne!(col_mid, target);

        let (col_end, blend_end) =
            transition.step_with_bg(Some(1), None, target, neutral, 10.55, 0.55);
        assert_eq!(blend_end, 1.0);
        assert_eq!(col_end, target);
    }

    #[test]
    fn queue_drawer_ease_decelerates_monotonically_and_adapts_to_dark_and_light() {
        let vel_early = (queue_drawer_ease(0.15, true) - queue_drawer_ease(0.05, true)) / 0.10;
        let vel_late = (queue_drawer_ease(0.85, true) - queue_drawer_ease(0.75, true)) / 0.10;
        assert!(
            vel_early > vel_late,
            "ease_out_cubic must decelerate monotonically (early={vel_early}, late={vel_late})"
        );
        assert_eq!(queue_drawer_ease(0.0, true), 0.0);
        assert_eq!(queue_drawer_ease(1.0, true), 1.0);

        use crate::ui::preset::{AppearanceConfig, PresetId, ThemeMode};
        let dark = BongTheme::from_appearance(
            &AppearanceConfig {
                preset: PresetId::YtmRs,
                theme_mode: ThemeMode::Dark,
                ..Default::default()
            },
            None,
            Color32::WHITE,
            false,
        );
        let (dark_fill, dark_border) = queue_drawer_surface(&dark, false);
        assert_eq!(dark_fill.a(), 219);
        assert_eq!(dark_border, Stroke::NONE);

        let light = BongTheme::from_appearance(
            &AppearanceConfig {
                preset: PresetId::YtmRs,
                theme_mode: ThemeMode::Light,
                ..Default::default()
            },
            None,
            Color32::WHITE,
            false,
        );
        let (light_fill, light_border) = queue_drawer_surface(&light, false);
        assert_eq!(light_fill, light.surface_elevated());
        assert_eq!(light_border, Stroke::NONE);
    }

    #[test]
    fn np_titles_follow_preset_spec_without_card_or_cover_controls() {
        use crate::ui::preset::{AppearanceConfig, PresetId};
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        for preset in PresetId::ALL {
            let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
            let ctx = egui::Context::default();
            crate::ui::theme::configure_vietnamese_fonts(&ctx);
            let theme = BongTheme::from_appearance(
                &AppearanceConfig { preset, ..Default::default() },
                None,
                Color32::WHITE,
                false,
            );
            theme.apply(&ctx);
            let url = "https://i1.sndcdn.com/artworks-np-title-test-large.jpg";
            artwork.insert_image(&ctx, url.into(), egui::ColorImage::new([8, 8], Color32::from_rgb(180, 90, 60)));
            let mut track = sample_track(77);
            track.artwork_url = Some(url.into());
            let state = AudioState {
                is_playing: false,
                is_buffering: false,
                is_crossfading: false,
                next_ready: false,
                position_ms: 0,
                duration_ms: 180_000,
                active_track: Some(track),
                loading_track: None,
                queue: vec![sample_track(77)],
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
            let liked = HashSet::new();
            let mut transition = NowPlayingTransition::default();
            let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 720.0));
            let mut out = egui::FullOutput::default();
            for step in [0.0, 0.60, 0.65] {
                out = ctx.run(
                    egui::RawInput { screen_rect: Some(screen), time: Some(step), ..Default::default() },
                    |ctx| {
                        let mut win = WindowActions::default();
                        let _ = render_now_playing_overlay(
                            ctx, &theme, &state, &liked, &mut artwork, true, false, 72.0,
                            &mut transition, &mut win,
                        );
                    },
                );
            }
            let has_title = out.shapes.iter().any(|cs| {
                matches!(&cs.shape, Shape::Text(t) if t.galley.job.text == "Track 77")
            });
            assert_eq!(has_title, theme.classic.show_title, "{preset:?} title visibility");
            for cs in &out.shapes {
                if let Shape::Rect(r) = &cs.shape {
                    let card = r.corner_radius == CornerRadius::same(20)
                        && r.fill == Color32::from_white_alpha(13);
                    assert!(!card, "{preset:?} gray title card");
                    let inline_bar = r.rect.height() == 4.0 && r.rect.width() > 100.0;
                    assert!(!inline_bar, "{preset:?} inline cover progress bar");
                }
            }
        }
    }
}