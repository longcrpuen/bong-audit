use std::time::Duration;

use bong::audio::AudioState;
use bong::models::Track;
use egui::{
    Align, Color32, CornerRadius, CursorIcon, Frame, Id, Layout, Margin, Mesh, Order, Rect,
    RichText, Sense, Shape, Stroke, Ui, UiBuilder, pos2, vec2,
};

use crate::ui::artwork::ArtworkCache;
use crate::ui::classic::chrome::{smooth_vgradient, titlebar_buttons_rect};
use crate::ui::classic::icons;
use crate::ui::classic::preset::{QUEUE_DRAWER_MAX_W, QUEUE_DRAWER_MIN_W};
use crate::ui::classic::theme::{BongTheme, ThemePreset};
use crate::ui::classic::widgets::{
    TRACK_ROW_GAP, TRACK_THUMB_PX, paint_artwork_thumb, paint_current_row_left_bar,
    paint_row_thumb_overlay, row_pill_fill_for_theme_with_look,
};
use crate::ui::color::{anim_bool_timed, ease_out_cubic, unorm_ink};
use crate::ui::fonts::{display_font_id, medium};
use crate::ui::state::{ViewsActions, WindowActions, format_duration_ms};
use crate::ui::window_frame::handle_drag_response;

const QUEUE_DRAWER_DOCK_MIN_W: f32 = 1000.0;
const QUEUE_DRAWER_ANIM_SECS: f32 = 0.30;

pub(crate) fn queue_bottom_padding(theme: &BongTheme) -> f32 {
    if theme.classic.player_bar_floating {
        theme.bar_height() + 18.0
    } else {
        0.0
    }
}

pub(crate) fn queue_header_top_offset(
    screen: Rect,
    panel_rect: Rect,
    classic_titlebar: bool,
) -> f32 {
    let btn = titlebar_buttons_rect(screen, classic_titlebar);
    if panel_rect.right() > btn.left() + 1.0 && panel_rect.top() < btn.bottom() {
        (btn.bottom() + 8.0 - panel_rect.top()).max(12.0)
    } else {
        12.0
    }
}

pub(crate) fn apply_queue_row_click(
    idx: usize,
    current: Option<usize>,
    actions: &mut ViewsActions,
) {
    if current == Some(idx) {
        actions.toggle_pause = true;
    } else {
        actions.play_queue_index = Some(idx);
    }
}

pub(crate) fn should_autoscroll_queue(
    ctx: &egui::Context,
    salt: &str,
    state: &AudioState,
) -> bool {
    let cur_id = state
        .active_track
        .as_ref()
        .or(state.loading_track.as_ref())
        .map(|t| t.id);
    let cur_key = (state.queue_index, cur_id);
    let mem_id = Id::new(("queue_autoscroll", salt));
    let prev_key = ctx.data(|d| d.get_temp::<(Option<usize>, Option<u64>)>(mem_id));
    if prev_key != Some(cur_key) {
        ctx.data_mut(|d| d.insert_temp(mem_id, cur_key));
        true
    } else {
        false
    }
}

pub fn clamp_queue_drawer_width(width: f32, screen_w: f32) -> f32 {
    let max_fit = (screen_w - 24.0).max(QUEUE_DRAWER_MIN_W);
    width
        .clamp(QUEUE_DRAWER_MIN_W, QUEUE_DRAWER_MAX_W)
        .min(max_fit)
}

pub fn queue_drawer_ease(raw_t: f32, opening: bool) -> f32 {
    let t = raw_t.clamp(0.0, 1.0);
    if opening {
        ease_out_cubic(t)
    } else {
        1.0 - ease_out_cubic(1.0 - t)
    }
}

pub fn queue_drawer_surface(theme: &BongTheme, is_floating: bool) -> (Color32, Stroke) {
    let base = theme.surface_elevated();
    let alpha = theme.classic.queue_look.surface_alpha.clamp(0.5, 1.0);
    if theme.is_light {
        let fill = if is_floating && theme.glass_on {
            Color32::from_rgba_unmultiplied(base.r(), base.g(), base.b(), 240)
        } else {
            base
        };
        (fill, Stroke::NONE)
    } else {
        let fill = if theme.glass_on {
            let a = if is_floating {
                232
            } else {
                (alpha * 255.0).round() as u8
            };
            Color32::from_rgba_unmultiplied(base.r(), base.g(), base.b(), a)
        } else {
            base
        };
        (fill, Stroke::NONE)
    }
}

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
        Id::new("bong_queue_left_shadow"),
    ))
    .add(Shape::mesh(mesh));
}

fn handle_queue_left_edge_resize(
    ctx: &egui::Context,
    theme: &BongTheme,
    panel_rect: Rect,
    drawer_width: &mut f32,
    screen_w: f32,
) -> bool {
    let mut width_changed = false;
    let handle_rect = Rect::from_min_max(
        pos2(panel_rect.left() - 4.0, panel_rect.top()),
        pos2(panel_rect.left() + 4.0, panel_rect.bottom()),
    );
    egui::Area::new(Id::new("bong_queue_drawer_resize_handle"))
        .order(Order::Foreground)
        .movable(false)
        .constrain(false)
        .fixed_pos(handle_rect.min)
        .default_size(handle_rect.size())
        .show(ctx, |ui| {
            let (_, resp) = ui.allocate_exact_size(handle_rect.size(), Sense::drag());
            let hovered = resp.hovered() || resp.dragged();
            if hovered {
                ctx.set_cursor_icon(CursorIcon::ResizeHorizontal);
                let line_x = panel_rect.left() + 1.0;
                ui.painter().line_segment(
                    [pos2(line_x, panel_rect.top()), pos2(line_x, panel_rect.bottom())],
                    Stroke::new(2.0_f32, unorm_ink(theme.is_light, 0.22)),
                );
            }
            if resp.dragged() {
                let dx = resp.drag_delta().x;
                if dx.abs() > 0.01 {
                    let next = clamp_queue_drawer_width(*drawer_width - dx, screen_w);
                    if (next - *drawer_width).abs() > 0.1 {
                        *drawer_width = next;
                        ctx.request_repaint();
                    }
                }
            }
            if resp.drag_stopped() {
                width_changed = true;
            }
        });
    width_changed
}

/// Renders the drag-resizable `0.30s` ease-out animated right Side Queue Drawer (`260..=520px`).
/// Returns `(actions, close_requested, is_animating, width_changed)`.
#[allow(clippy::too_many_arguments)]
pub fn render_queue_drawer(
    ctx: &egui::Context,
    theme: &BongTheme,
    state: &AudioState,
    artwork: &mut ArtworkCache,
    open: bool,
    player_bar_h: f32,
    drawer_width: &mut f32,
    win_actions: &mut WindowActions,
) -> (ViewsActions, bool, bool, bool) {
    let raw_q = ctx
        .animate_bool_with_time(
            Id::new("queue-drawer"),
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
        return (ViewsActions::default(), false, is_animating, false);
    }

    let mut actions = ViewsActions::default();
    let mut close_requested = false;
    let mut width_changed = false;
    let screen = ctx.screen_rect();
    let drawer_w = clamp_queue_drawer_width(*drawer_width, screen.width());
    let docked = screen.width() >= QUEUE_DRAWER_DOCK_MIN_W;

    if docked {
        let (base_drawer, _) = queue_drawer_surface(theme, false);
        let docked_fill = if theme.preset == ThemePreset::LinuxRice {
            theme.panel_fill(base_drawer)
        } else {
            base_drawer
        };
        let mut side_rect = Rect::NOTHING;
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
                side_rect = clip_rect;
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
                    docked_fill,
                    &mut actions,
                    &mut close_requested,
                    win_actions,
                );
            });
        if open && !is_animating && side_rect != Rect::NOTHING {
            width_changed =
                handle_queue_left_edge_resize(ctx, theme, side_rect, drawer_width, screen.width());
        }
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
            egui::Area::new(Id::new("bong_queue_drawer_backdrop"))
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
        let mut float_panel_rect = drawer_rect;
        egui::Area::new(Id::new("bong_queue_drawer_overlay"))
            .order(Order::Foreground)
            .movable(false)
            .default_size(vec2(drawer_w, drawer_h))
            .fixed_pos(drawer_rect.min)
            .constrain(false)
            .show(ctx, |ui| {
                ui.set_clip_rect(visible_clip);
                let (panel_rect, _) =
                    ui.allocate_exact_size(vec2(drawer_w, drawer_h), Sense::click());
                float_panel_rect = panel_rect;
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
                    floating_fill,
                    &mut actions,
                    &mut close_requested,
                    win_actions,
                );
            });
        if open && !is_animating {
            width_changed = handle_queue_left_edge_resize(
                ctx,
                theme,
                float_panel_rect,
                drawer_width,
                screen.width(),
            );
        }
    }

    if theme.classic.player_bar_floating {
        ctx.move_to_top(egui::LayerId::new(
            Order::Foreground,
            Id::new("bong_player_bar_layer"),
        ));
    }

    (actions, close_requested, is_animating, width_changed)
}

#[allow(clippy::too_many_arguments)]
fn render_queue_drawer_contents(
    ui: &mut Ui,
    theme: &BongTheme,
    state: &AudioState,
    artwork: &mut ArtworkCache,
    screen: Rect,
    panel_rect: Rect,
    drawer_fill: Color32,
    actions: &mut ViewsActions,
    close_requested: &mut bool,
    win_actions: &mut WindowActions,
) {
    let btn_rect = titlebar_buttons_rect(screen, theme.classic_titlebar);
    let overlaps_btns =
        panel_rect.right() > btn_rect.left() + 1.0 && panel_rect.top() < btn_rect.bottom();

    let drag_h = (btn_rect.bottom() + 8.0 - panel_rect.top()).max(36.0);
    let drag_right = if overlaps_btns {
        (btn_rect.left() - 4.0).min(panel_rect.right())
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

    let side_pad = theme.classic.queue_look.side_pad;
    let inner_rect = panel_rect.shrink2(vec2(side_pad, 0.0));
    let top_offset = queue_header_top_offset(screen, panel_rect, theme.classic_titlebar);

    let pill_rest = unorm_ink(theme.is_light, 0.07);
    let pill_hover = unorm_ink(theme.is_light, 0.12);

    ui.scope_builder(
        UiBuilder::new()
            .max_rect(inner_rect)
            .layout(Layout::top_down(Align::Min)),
        |ui| {
            ui.add_space(top_offset);

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(
                    RichText::new("Hàng đợi")
                        .font(display_font_id(17.0))
                        .color(theme.on_surface),
                );
                Frame::new()
                    .fill(pill_rest)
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
                        vec2(32.0, 32.0),
                        CornerRadius::same(16),
                        Color32::TRANSPARENT,
                        pill_hover,
                        Some("Đóng hàng đợi"),
                        |p, c, hovered| {
                            let fg = if hovered {
                                theme.on_surface
                            } else {
                                theme.on_surface_variant
                            };
                            icons::paint_close_icon(p, c, 16.0, fg);
                        },
                    )
                    .clicked()
                    {
                        *close_requested = true;
                    }

                    let clear_btn = egui::Button::new(
                        RichText::new("Xóa")
                            .font(medium(12.0))
                            .color(if state.queue.is_empty() {
                                theme.text_faint
                            } else {
                                theme.on_surface
                            }),
                    )
                    .fill(pill_rest)
                    .stroke(Stroke::NONE)
                    .corner_radius(CornerRadius::same(12));
                    if ui.add_enabled(!state.queue.is_empty(), clear_btn).clicked() {
                        actions.clear_queue = true;
                    }

                    let vibe_on = state.auto_radio_enabled;
                    let vibe_bg = if vibe_on {
                        theme.primary_container
                    } else {
                        pill_rest
                    };
                    let vibe_hover = if vibe_on {
                        theme.primary_container.linear_multiply(1.1)
                    } else {
                        pill_hover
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
                        14.0,
                        |p, c, fg| icons::paint_sparkle_radio_icon(p, c, 14.0, fg),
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
                    .fill(unorm_ink(theme.is_light, 0.04))
                    .corner_radius(CornerRadius::same(theme.classic.queue_look.radius))
                    .stroke(Stroke::NONE)
                    .inner_margin(Margin::same(14))
                    .show(ui, |ui| {
                        ui.vertical(|ui| {
                            ui.set_width(ui.available_width());
                            ui.label(
                                RichText::new("Hàng đợi đang trống.")
                                    .font(theme.ui_font(13.0))
                                    .color(theme.on_surface),
                            );
                            ui.add_space(2.0);
                            ui.label(
                                RichText::new("Nhấn vào bài hát để phát hoặc nhấn + để thêm.")
                                    .font(theme.body_font(12.0))
                                    .color(theme.on_surface_variant),
                            );
                        });
                    });
            } else {
                let autoscroll =
                    should_autoscroll_queue(ui.ctx(), "global_queue_scroll", state);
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
                            if autoscroll && is_cur {
                                ui.scroll_to_rect(row_outcome.rect, Some(Align::Center));
                            }
                            if row_outcome.remove_clicked {
                                actions.remove_queue_index = Some(idx);
                            } else if row_outcome.row_clicked {
                                apply_queue_row_click(idx, state.queue_index, actions);
                            }
                        }
                        let bottom_pad = queue_bottom_padding(theme);
                        if bottom_pad > 0.0 {
                            ui.add_space(bottom_pad);
                        }
                    });
            }
        },
    );

    if theme.classic.player_bar_floating {
        let fade_h = (theme.bar_height() + 20.0).min(panel_rect.height());
        let fade_rect = Rect::from_min_max(
            pos2(panel_rect.left(), panel_rect.bottom() - fade_h),
            panel_rect.max,
        );
        ui.painter().add(Shape::mesh(smooth_vgradient(
            fade_rect,
            Color32::TRANSPARENT,
            drawer_fill,
        )));
    }
}

fn child_no_advance(ui: &mut Ui, builder: UiBuilder, f: impl FnOnce(&mut Ui)) {
    let mut child = ui.new_child(builder);
    f(&mut child);
}

pub(crate) struct QueueRowOutcome {
    pub row_clicked: bool,
    pub remove_clicked: bool,
    pub rect: Rect,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_queue_track_row(
    ui: &mut Ui,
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
    let look = theme.classic.row_look;
    let q_look = theme.classic.queue_look;
    let (row_rect, row_resp) =
        ui.allocate_exact_size(vec2(row_w, look.height), Sense::click());
    let pointer_in = row_resp.hovered() || ui.rect_contains_pointer(row_rect);
    if pointer_in {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let opacity = ui.opacity();
    let hover_t = anim_bool_timed(ui.ctx(), row_id.with("hov"), pointer_in, 0.15);
    let rounding = CornerRadius::same(q_look.radius);
    if let Some(fill) = row_pill_fill_for_theme_with_look(theme, look, is_current, hover_t) {
        ui.painter()
            .rect_filled(row_rect, rounding, fill.gamma_multiply(opacity));
    }
    if look.hover_border_alpha > 0.0 && hover_t > 0.01 {
        ui.painter().rect_stroke(
            row_rect,
            rounding,
            Stroke::new(
                1.0_f32,
                unorm_ink(theme.is_light, look.hover_border_alpha * hover_t)
                    .gamma_multiply(opacity),
            ),
            egui::StrokeKind::Inside,
        );
    }
    if is_current && look.current_bar_px > 0.0 {
        paint_current_row_left_bar(
            ui.painter(),
            row_rect,
            look.current_bar_px,
            theme.primary,
            opacity,
        );
    }

    let cy = row_rect.center().y;
    let pad_x = 12.0_f32;
    let thumb_rounding = CornerRadius::same(q_look.thumb_radius);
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
        pos2(
            (row_rect.right() - pad_x - slot_w).max(art_rect.right() + 14.0),
            cy - 13.0,
        ),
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
        theme.ui_font(14.5),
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
        theme.body_font(13.0),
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
                    vec2(30.0, 30.0),
                    CornerRadius::same(15),
                    Color32::TRANSPARENT,
                    theme.error_container,
                    Some("Xóa khỏi hàng đợi"),
                    |p, c, hovered| {
                        let fg = if hovered {
                            theme.error
                        } else {
                            theme.on_surface_variant
                        };
                        icons::paint_close_icon(p, c, 14.0, fg);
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
        rect: row_rect,
    }
}

#[cfg(test)]
mod tests {
    use bong::models::{CrossfadeStyle, RepeatMode};

    use super::*;
    use crate::ui::classic::preset::{AppearanceConfig, PresetId, ThemeMode};
    use crate::ui::color::{blend_over, wcag_contrast};
    use crate::ui::fonts::configure_vietnamese_fonts;

    fn sample_state(tracks: Vec<Track>) -> AudioState {
        AudioState {
            is_playing: false,
            is_buffering: false,
            is_crossfading: false,
            next_ready: false,
            position_ms: 0,
            duration_ms: 180_000,
            active_track: tracks.first().cloned(),
            loading_track: None,
            queue: tracks,
            queue_index: Some(0),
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
    fn queue_drawer_clamps_width_and_uses_light_dark_unorm_row_fills() {
        assert_eq!(clamp_queue_drawer_width(100.0, 1280.0), 260.0);
        assert_eq!(clamp_queue_drawer_width(700.0, 1280.0), 520.0);
        assert_eq!(clamp_queue_drawer_width(410.0, 1280.0), 410.0);

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let tracks = vec![Track {
            id: 7,
            title: "Light Queue Track".into(),
            artist: "Artist".into(),
            duration_ms: 215_000,
            artwork_url: None,
            waveform_url: None,
            permalink_url: "https://soundcloud.com/test/7".into(),
            transcodings: Vec::new(),
        }];
        let state = sample_state(tracks);

        let cfg = AppearanceConfig {
            preset: PresetId::YtmRs,
            theme_mode: ThemeMode::Light,
            ..Default::default()
        };
        let theme = BongTheme::from_appearance(&cfg, None, Color32::WHITE, true);
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let mut width = 340.0;
        let mut win_actions = WindowActions::default();

        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1200.0, 720.0))),
                ..Default::default()
            },
            |ctx| {
                let _ = render_queue_drawer(
                    ctx,
                    &theme,
                    &state,
                    &mut artwork,
                    true,
                    72.0,
                    &mut width,
                    &mut win_actions,
                );
            },
        );
        let row_fill = out.shapes.iter().find_map(|cs| match &cs.shape {
            egui::Shape::Rect(r)
                if r.corner_radius == CornerRadius::same(theme.classic.queue_look.radius)
                    && r.rect.height() >= 54.0 =>
            {
                Some(r.fill)
            }
            _ => None,
        });
        let expected_fill = crate::ui::color::unorm_black(theme.classic.row_look.current_alpha);
        assert_eq!(row_fill, Some(expected_fill));
        let row_bg = blend_over(expected_fill, theme.surface_elevated());
        assert!(wcag_contrast(theme.text_faint, row_bg) >= 4.5);
    }

    fn six_tracks() -> Vec<Track> {
        (0..6_u64)
            .map(|i| Track {
                id: 100 + i,
                title: format!("Queue Track {i}"),
                artist: format!("Artist {i}"),
                duration_ms: 180_000 + i * 1000,
                artwork_url: None,
                waveform_url: None,
                permalink_url: format!("https://soundcloud.com/test/{i}"),
                transcodings: Vec::new(),
            })
            .collect()
    }

    #[test]
    fn queue_jump_preserves_full_history_toggles_active_row_and_renders_preset_indicators() {
        let mut actions = ViewsActions::default();
        apply_queue_row_click(3, Some(1), &mut actions);
        assert_eq!(actions.play_queue_index, Some(3));
        assert!(!actions.toggle_pause);

        let mut same_actions = ViewsActions::default();
        apply_queue_row_click(3, Some(3), &mut same_actions);
        assert_eq!(same_actions.play_queue_index, None);
        assert!(same_actions.toggle_pause);

        let mut jump_back = ViewsActions::default();
        apply_queue_row_click(0, Some(3), &mut jump_back);
        assert_eq!(jump_back.play_queue_index, Some(0));

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let tracks = six_tracks();
        let mut state = sample_state(tracks.clone());
        state.queue_index = Some(3);
        state.active_track = Some(tracks[3].clone());

        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        assert!(should_autoscroll_queue(&ctx, "test_q", &state));
        assert!(!should_autoscroll_queue(&ctx, "test_q", &state));
        state.queue_index = Some(0);
        assert!(should_autoscroll_queue(&ctx, "test_q", &state));
        state.queue_index = Some(3);

        for preset in [PresetId::BetterYtm, PresetId::AppleMusicRefine] {
            let cfg = AppearanceConfig {
                preset,
                ..Default::default()
            };
            let theme = BongTheme::from_appearance(&cfg, None, Color32::WHITE, false);
            let mut width = 340.0;
            let mut win_actions = WindowActions::default();
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 900.0))),
                    ..Default::default()
                },
                |ctx| {
                    let _ = render_queue_drawer(
                        ctx,
                        &theme,
                        &state,
                        &mut artwork,
                        true,
                        theme.bar_height(),
                        &mut width,
                        &mut win_actions,
                    );
                },
            );
            for i in 0..6 {
                let needle = format!("Queue Track {i}");
                assert!(
                    out.shapes.iter().any(|cs| match &cs.shape {
                        egui::Shape::Text(t) => t.galley.job.text.contains(&needle),
                        _ => false,
                    }),
                    "{preset:?} must keep all queue history rows visible including {needle}"
                );
            }
            if preset == PresetId::BetterYtm {
                assert!(
                    out.shapes.iter().any(|cs| match &cs.shape {
                        egui::Shape::Rect(r) => (r.rect.width() - 4.0).abs() < 0.1 && r.fill == theme.primary,
                        _ => false,
                    }),
                    "Better-YTM active queue row must draw 4px left indicator bar"
                );
            }
        }
    }

    #[test]
    fn floating_queue_drawer_adds_scroll_padding_fade_mesh_and_clears_titlebar() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let state = sample_state(six_tracks());
        let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 720.0));

        for preset in [PresetId::AppleMusicRefine, PresetId::BetterYtm, PresetId::Clarity] {
            let theme = BongTheme::from_appearance(
                &AppearanceConfig {
                    preset,
                    ..Default::default()
                },
                None,
                Color32::WHITE,
                false,
            );
            assert!(
                (queue_bottom_padding(&theme) - (theme.bar_height() + 18.0)).abs() < 0.01,
                "{preset:?} floating bar must add bar_height() + 18px scroll padding"
            );
            let ctx = egui::Context::default();
            configure_vietnamese_fonts(&ctx);
            let mut width = 340.0;
            let mut win_actions = WindowActions::default();
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ctx| {
                    let _ = render_queue_drawer(
                        ctx,
                        &theme,
                        &state,
                        &mut artwork,
                        true,
                        0.0,
                        &mut width,
                        &mut win_actions,
                    );
                },
            );
            assert!(
                out.shapes
                    .iter()
                    .any(|cs| matches!(&cs.shape, egui::Shape::Mesh(m) if m.vertices.len() >= 18)),
                "{preset:?} floating queue drawer must paint smooth bottom fade mesh"
            );
            let bar_rect = crate::ui::classic::player_bar::compute_floating_bar_rect(screen, &theme.classic);
            assert!((bar_rect.center().x - screen.center().x).abs() < 1.0);
        }

        let docked = BongTheme::from_appearance(
            &AppearanceConfig {
                preset: PresetId::YtmRs,
                ..Default::default()
            },
            None,
            Color32::WHITE,
            false,
        );
        assert_eq!(queue_bottom_padding(&docked), 0.0);

        let btn = titlebar_buttons_rect(screen, false);
        let top_off = queue_header_top_offset(screen, screen, false);
        assert!(top_off >= btn.bottom() + 7.5);
        assert!(queue_drawer_ease(0.25, true) > 0.25);
        assert!(queue_drawer_ease(0.75, false) < 0.75);
    }
}
