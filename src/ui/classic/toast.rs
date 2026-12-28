use std::time::Instant;

use egui::{
    Align, Align2, CornerRadius, CursorIcon, Layout, Order, Rect, Sense, Stroke, UiBuilder,
    Vec2, pos2, vec2,
};

use crate::ui::classic::icons;
use crate::ui::classic::theme::BongTheme;
use crate::ui::color::{unorm_black, unorm_ink};
use crate::ui::state::{ToastState, ToastUndoAction};

/// Renders the bottom floating snackbar toast with optional `"Hoàn tác"` undo button.
pub fn render_toast(
    ctx: &egui::Context,
    theme: &BongTheme,
    toast: &mut ToastState,
    player_bar_h: f32,
    now: Instant,
) -> Option<ToastUndoAction> {
    render_toast_with_fill(ctx, theme, toast, player_bar_h, now, None)
}

pub fn render_m3e_toast(
    ctx: &egui::Context,
    theme: &BongTheme,
    toast: &mut ToastState,
    player_bar_h: f32,
    now: Instant,
    tonal_fill: egui::Color32,
) -> Option<ToastUndoAction> {
    render_toast_with_fill(ctx, theme, toast, player_bar_h, now, Some(tonal_fill))
}

fn render_toast_with_fill(
    ctx: &egui::Context,
    theme: &BongTheme,
    toast: &mut ToastState,
    player_bar_h: f32,
    now: Instant,
    tonal_fill: Option<egui::Color32>,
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
    let download = toast.download;
    let mut triggered_undo: Option<ToastUndoAction> = None;
    let mut dismiss = false;

    let screen = ctx.screen_rect();
    let max_toast_w = (screen.width() * 0.55)
        .clamp(280.0, 520.0)
        .min((screen.width() - 24.0).max(160.0));

    let undo_galley = has_undo.then(|| {
        ctx.fonts(|f| {
            f.layout_no_wrap(
                theme.tr("Hoàn tác", "Undo").to_string(),
                theme.semibold(12.5),
                theme.on_primary_container,
            )
        })
    });
    let undo_btn_size = undo_galley.as_ref().map_or(Vec2::ZERO, |g| {
        vec2(
            g.size().x.ceil() + 18.0,
            (g.size().y.ceil() + 10.0).max(24.0),
        )
    });
    let close_btn_w = 28.0_f32;
    let pad_x = 14.0_f32;
    let pad_y = 8.0_f32;
    let gap = 10.0_f32;
    let chrome_w = pad_x * 2.0
        + gap
        + close_btn_w
        + if has_undo { gap + undo_btn_size.x } else { 0.0 };
    let max_msg_w = (max_toast_w - chrome_w).max(48.0);

    let mut msg_job =
        egui::text::LayoutJob::simple_singleline(msg, theme.medium(13.0), theme.on_surface);
    msg_job.wrap = egui::text::TextWrapping {
        max_width: max_msg_w,
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    let msg_galley = ctx.fonts(|f| f.layout_job(msg_job));
    let msg_w = msg_galley.size().x.ceil().min(max_msg_w);
    let inner_h = msg_galley.size().y.ceil().max(28.0).max(undo_btn_size.y);
    let toast_size = vec2(
        (msg_w + chrome_w).min(max_toast_w),
        inner_h + pad_y * 2.0,
    );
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
        .fixed_pos(toast_rect.min)
        .default_size(toast_size)
        .show(ctx, |ui| {
            let (rect, _) = ui.allocate_exact_size(toast_size, Sense::hover());
            let rounding = CornerRadius::same(14);
            if let Some(fill) = tonal_fill {
                toast_painter.rect_filled(rect, rounding, fill);
            } else if theme.is_light {
                toast_painter.add(
                    egui::epaint::Shadow {
                        offset: [0, 4],
                        blur: 14,
                        spread: 0,
                        color: unorm_black(0.12),
                    }
                    .as_shape(rect, rounding),
                );
                toast_painter.rect(
                    rect,
                    rounding,
                    theme.menu_fill(),
                    Stroke::new(1.0_f32, unorm_black(0.08)),
                    egui::StrokeKind::Inside,
                );
            } else {
                toast_painter.rect_filled(rect, rounding, theme.menu_fill());
            }

            if let Some((_, p)) = download {
                let bar = Rect::from_min_size(
                    pos2(rect.left() + 14.0, rect.bottom() - 4.0),
                    vec2(rect.width() - 28.0, 2.5),
                );
                toast_painter.rect_filled(bar, CornerRadius::same(1), unorm_ink(theme.is_light, 0.12));
                toast_painter.rect_filled(
                    Rect::from_min_size(bar.min, vec2(bar.width() * p, bar.height())),
                    CornerRadius::same(1),
                    theme.primary,
                );
            }

            let content_rect = rect.shrink2(vec2(pad_x, pad_y));
            ui.scope_builder(
                UiBuilder::new()
                    .max_rect(content_rect)
                    .layout(Layout::left_to_right(Align::Center)),
                |ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    let text_pos = pos2(
                        content_rect.left(),
                        content_rect.center().y - msg_galley.size().y * 0.5,
                    );
                    let (msg_slot, _) =
                        ui.allocate_exact_size(vec2(msg_w, inner_h), Sense::empty());
                    let _ = msg_slot;
                    toast_painter.galley(text_pos, msg_galley, theme.on_surface);

                    if let Some(galley) = undo_galley {
                        let (btn_rect, btn_resp) =
                            ui.allocate_exact_size(undo_btn_size, Sense::click());
                        let hovered = btn_resp.hovered();
                        if hovered {
                            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                        }
                        let bg = if hovered && tonal_fill.is_some() {
                            crate::ui::color::mix_rgb(theme.primary_container, theme.on_surface, 0.08)
                        } else if hovered {
                            theme.primary_container.linear_multiply(1.12)
                        } else {
                            theme.primary_container
                        };
                        toast_painter.rect_filled(btn_rect, CornerRadius::same(12), bg);
                        toast_painter.galley(
                            btn_rect.center() - galley.size() * 0.5,
                            galley,
                            theme.on_primary_container,
                        );
                        if btn_resp.clicked() {
                            triggered_undo = toast.undo.clone();
                            dismiss = true;
                        }
                    }

                    let (close_rect, close_resp) =
                        ui.allocate_exact_size(vec2(close_btn_w, 28.0), Sense::click());
                    let close_hovered = close_resp.hovered();
                    if close_hovered {
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                        toast_painter.circle_filled(
                            close_rect.center(),
                            14.0,
                            if tonal_fill.is_some() {
                                crate::ui::color::unorm_tint(theme.on_surface, 0.08)
                            } else {
                                unorm_ink(theme.is_light, 0.10)
                            },
                        );
                    }
                    let close_fg = if close_hovered {
                        theme.on_surface
                    } else {
                        theme.on_surface_variant
                    };
                    icons::paint_close_icon(&toast_painter, close_rect.center(), 14.0, close_fg);
                    if close_resp.clicked() {
                        dismiss = true;
                    }
                },
            );
        });

    if dismiss {
        toast.clear();
    }
    triggered_undo
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::ui::classic::theme::ThemePreset;
    use crate::ui::fonts::configure_vietnamese_fonts;
    use crate::ui::state::TOAST_DURATION;

    #[test]
    fn download_toast_stays_visible_until_replaced() {
        let now = Instant::now();
        let later = now + TOAST_DURATION * 3;
        let mut toast = ToastState::default();
        toast.show_download(7, "Song", 0.42, now);
        assert_eq!(toast.message.as_deref(), Some("Đang tải 42% · Song"));
        assert!(toast.is_visible(later));
        toast.show("Đã tải xong: Song", None, now);
        assert!(toast.download.is_none());
        assert!(!toast.is_visible(later));
    }

    #[test]
    fn toast_state_show_remaining_and_center_width_cap() {
        let now = Instant::now();
        let mut toast = ToastState::default();
        toast.show("Đã thêm vào hàng đợi với tên bài hát rất dài để kiểm tra cắt gọn", None, now);
        assert!(toast.is_visible(now));
        assert!(toast.remaining(now).is_some_and(|d| d <= TOAST_DURATION));
        assert!(!toast.is_visible(now + TOAST_DURATION + Duration::from_millis(1)));

        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let theme = BongTheme::from_preset(ThemePreset::BongWarm);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 800.0));
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                assert!(render_toast(ctx, &theme, &mut toast, 86.0, now).is_none());
            },
        );
        let pill = out
            .shapes
            .iter()
            .find_map(|cs| match &cs.shape {
                egui::Shape::Rect(r) if r.corner_radius == CornerRadius::same(14) => Some(r.rect),
                _ => None,
            })
            .expect("toast rect");
        assert!(pill.width() <= 520.0);
        assert!((pill.center().x - screen.center().x).abs() < 1.0);
    }
}
