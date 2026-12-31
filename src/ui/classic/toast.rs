use std::time::{Duration, Instant};

use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, CursorIcon, Layout, Order, Rect, Sense,
    Stroke, UiBuilder, Vec2,
};

use crate::ui::classic::icons;
use crate::ui::classic::theme::BongTheme;
use crate::ui::classic::vector::{self, IconKey};
use crate::ui::color::{unorm_black, unorm_ink, unorm_tint};
use crate::ui::m3e::layers::M3eLayer;
use crate::ui::state::{ToastState, ToastUndoAction};

/// Renders the bottom floating snackbar toast with optional `"Hoàn tác"` undo button.
pub fn render_toast(
    ctx: &egui::Context,
    theme: &BongTheme,
    toast: &mut ToastState,
    player_bar_h: f32,
    now: Instant,
) -> Option<ToastUndoAction> {
    render_toast_with_style(ctx, theme, toast, player_bar_h, now, None)
}

#[derive(Clone, Copy)]
pub struct M3eToastStyle {
    pub inverse_surface: Color32,
    pub inverse_on_surface: Color32,
    pub inverse_primary: Color32,
    pub layer: M3eLayer,
}

pub fn render_m3e_toast(
    ctx: &egui::Context,
    theme: &BongTheme,
    toast: &mut ToastState,
    player_bar_h: f32,
    now: Instant,
    style: M3eToastStyle,
) -> Option<ToastUndoAction> {
    render_toast_with_style(ctx, theme, toast, player_bar_h, now, Some(style))
}

fn render_toast_with_style(
    ctx: &egui::Context,
    theme: &BongTheme,
    toast: &mut ToastState,
    player_bar_h: f32,
    now: Instant,
    style: Option<M3eToastStyle>,
) -> Option<ToastUndoAction> {
    let pause_id = egui::Id::new("m3e_toast_remaining");
    let mut paused = None;
    if toast.message.is_some() {
        paused = ctx
            .data_mut(|data| data.remove_temp::<Duration>(pause_id))
            .filter(|_| toast.expires_at.is_none() && toast.download.is_none());
        if let (None, Some(remaining)) = (style, paused) {
            toast.expires_at = Some(now + remaining);
            paused = None;
        }
    }

    let Some(msg) = toast
        .message
        .clone()
        .filter(|_| paused.is_some() || toast.is_visible(now))
    else {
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

    let msg_fg = style.map_or(theme.on_surface, |s| s.inverse_on_surface);
    let undo_fg = style.map_or(theme.on_primary_container, |s| s.inverse_primary);
    let undo_galley = has_undo.then(|| {
        ctx.fonts(|f| {
            f.layout_no_wrap(
                theme.tr("Hoàn tác", "Undo").to_string(),
                theme.semibold(12.5),
                undo_fg,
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
    let chrome_w =
        pad_x * 2.0 + gap + close_btn_w + if has_undo { gap + undo_btn_size.x } else { 0.0 };
    let max_msg_w = (max_toast_w - chrome_w).max(48.0);

    let mut msg_job = egui::text::LayoutJob::simple_singleline(msg, theme.medium(13.0), msg_fg);
    msg_job.wrap = egui::text::TextWrapping {
        max_width: max_msg_w,
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    let msg_galley = ctx.fonts(|f| f.layout_job(msg_job));
    let msg_w = msg_galley.size().x.ceil().min(max_msg_w);
    let inner_h = if style.is_some() {
        32.0
    } else {
        msg_galley.size().y.ceil().max(28.0).max(undo_btn_size.y)
    };
    let toast_size = vec2((msg_w + chrome_w).min(max_toast_w), inner_h + pad_y * 2.0);
    let anchor_pos = pos2(screen.center().x, screen.bottom() - player_bar_h - 16.0);
    let toast_rect = Align2::CENTER_BOTTOM.anchor_size(anchor_pos, toast_size);

    let (toast_painter, area) = if let Some(style) = style {
        let hovered = ctx
            .input(|i| i.pointer.hover_pos())
            .is_some_and(|p| toast_rect.contains(p));
        if hovered && toast.download.is_none() {
            if let Some(remaining) = paused.or_else(|| toast.remaining(now)) {
                ctx.data_mut(|data| data.insert_temp(pause_id, remaining));
                toast.expires_at = None;
            }
        } else if let Some(remaining) = paused {
            toast.expires_at = Some(now + remaining);
        }
        (
            style.layer.painter(ctx),
            style.layer.fixed_area(ctx, toast_rect),
        )
    } else {
        (
            ctx.layer_painter(egui::LayerId::new(
                Order::Foreground,
                egui::Id::new("bong_toast_snackbar_gfx"),
            )),
            egui::Area::new(egui::Id::new("bong_toast_snackbar"))
                .order(Order::Foreground)
                .movable(false)
                .constrain(false)
                .fixed_pos(toast_rect.min)
                .default_size(toast_size),
        )
    };
    area.show(ctx, |ui| {
        let (rect, _) = ui.allocate_exact_size(toast_size, Sense::hover());
        let rounding = CornerRadius::same(14);
        if let Some(style) = style {
            toast_painter.rect_filled(rect, CornerRadius::same(16), style.inverse_surface);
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
            let track = style.map_or_else(
                || unorm_ink(theme.is_light, 0.12),
                |s| unorm_tint(s.inverse_on_surface, 0.18),
            );
            toast_painter.rect_filled(bar, CornerRadius::same(1), track);
            toast_painter.rect_filled(
                Rect::from_min_size(bar.min, vec2(bar.width() * p, bar.height())),
                CornerRadius::same(1),
                style.map_or(theme.primary, |s| s.inverse_primary),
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
                let (msg_slot, _) = ui.allocate_exact_size(vec2(msg_w, inner_h), Sense::empty());
                let _ = msg_slot;
                toast_painter.galley(text_pos, msg_galley, msg_fg);

                if let Some(galley) = undo_galley {
                    let (btn_rect, btn_resp) =
                        ui.allocate_exact_size(undo_btn_size, Sense::click());
                    let hovered = btn_resp.hovered();
                    if hovered {
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                    }
                    let bg = if style.is_some() {
                        unorm_tint(undo_fg, if hovered { 0.10 } else { 0.0 })
                    } else if hovered {
                        theme.primary_container.linear_multiply(1.12)
                    } else {
                        theme.primary_container
                    };
                    toast_painter.rect_filled(btn_rect, CornerRadius::same(12), bg);
                    toast_painter.galley(btn_rect.center() - galley.size() * 0.5, galley, undo_fg);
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
                }
                if let Some(style) = style {
                    if close_hovered {
                        toast_painter.rect_filled(
                            close_rect,
                            CornerRadius::same(12),
                            unorm_tint(style.inverse_on_surface, 0.10),
                        );
                    }
                    vector::paint_icon(
                        &toast_painter,
                        IconKey::Close,
                        close_rect.center(),
                        16.0,
                        msg_fg,
                    );
                } else {
                    let close_fg = if close_hovered {
                        toast_painter.circle_filled(
                            close_rect.center(),
                            14.0,
                            unorm_ink(theme.is_light, 0.10),
                        );
                        theme.on_surface
                    } else {
                        theme.on_surface_variant
                    };
                    icons::paint_close_icon(&toast_painter, close_rect.center(), 14.0, close_fg);
                }
                if close_resp.clicked() {
                    dismiss = true;
                }
            },
        );
    });

    if dismiss {
        toast.clear();
        if style.is_some() {
            ctx.data_mut(|data| data.remove_temp::<Duration>(pause_id));
        }
    }
    triggered_undo
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::ui::classic::theme::ThemePreset;
    use crate::ui::fonts::configure_vietnamese_fonts;
    use crate::ui::m3e::color::{palette_for_preset, M3eColorScheme, M3eContrast};
    use crate::ui::state::TOAST_DURATION;
    use bong::config::M3eColorPreset;

    fn inverse_style(preset: M3eColorPreset, is_dark: bool) -> M3eToastStyle {
        let palette = palette_for_preset(
            preset,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            is_dark,
        );
        M3eToastStyle {
            inverse_surface: palette.inverse_surface,
            inverse_on_surface: palette.inverse_on_surface,
            inverse_primary: palette.inverse_primary,
            layer: M3eLayer::Toast,
        }
    }

    fn test_undo_action() -> ToastUndoAction {
        ToastUndoAction::RestoreQueueTrack {
            index: 0,
            track: bong::models::Track {
                id: 7,
                title: "Song".into(),
                artist: "Artist".into(),
                duration_ms: 1000,
                artwork_url: None,
                waveform_url: None,
                permalink_url: String::new(),
                transcodings: Vec::new(),
            },
        }
    }

    #[test]
    fn m3e_toast_paints_opaque_inverse_tokens_in_light_and_dark() {
        use crate::ui::color::wcag_contrast;

        for is_dark in [false, true] {
            for preset in M3eColorPreset::ALL {
                let style = inverse_style(preset, is_dark);
                assert_eq!(style.inverse_surface.a(), 255);
                assert!(wcag_contrast(style.inverse_on_surface, style.inverse_surface) >= 4.5);
                assert!(wcag_contrast(style.inverse_primary, style.inverse_surface) >= 4.5);
            }
            let style = inverse_style(M3eColorPreset::Indigo, is_dark);
            let ctx = egui::Context::default();
            configure_vietnamese_fonts(&ctx);
            let theme = BongTheme::from_preset(ThemePreset::BongWarm);
            let now = Instant::now();
            let mut toast = ToastState::default();
            toast.show("Removed from queue", Some(test_undo_action()), now);
            let frame = ctx.run(egui::RawInput::default(), |ctx| {
                render_m3e_toast(ctx, &theme, &mut toast, 86.0, now, style);
            });
            let mut painted_message = false;
            let mut painted_undo = false;
            let mut painted_surface = false;
            for entry in frame.shapes {
                match entry.shape {
                    egui::Shape::Rect(r) => {
                        assert!(r.stroke.is_empty());
                        if r.fill == style.inverse_surface {
                            painted_surface = true;
                            assert_eq!(r.corner_radius, CornerRadius::same(16));
                            assert_eq!(r.rect.height(), 48.0);
                        } else {
                            assert_eq!(r.fill, Color32::TRANSPARENT);
                        }
                    }
                    egui::Shape::Text(text) if text.galley.job.text == "Removed from queue" => {
                        painted_message = true;
                        assert_eq!(text.fallback_color, style.inverse_on_surface);
                    }
                    egui::Shape::Text(text)
                        if matches!(text.galley.job.text.as_str(), "Undo" | "Hoàn tác") =>
                    {
                        painted_undo = true;
                        assert_eq!(text.fallback_color, style.inverse_primary);
                    }
                    _ => {}
                }
            }
            assert!(painted_message && painted_undo && painted_surface);

            toast.show_download(7, "Song", 0.42, now);
            let download = ctx.run(egui::RawInput::default(), |ctx| {
                render_m3e_toast(ctx, &theme, &mut toast, 86.0, now, style);
            });
            for expected in [
                unorm_tint(style.inverse_on_surface, 0.18),
                style.inverse_primary,
            ] {
                assert!(download.shapes.iter().any(|entry| {
                    matches!(&entry.shape, egui::Shape::Rect(r) if r.fill == expected && r.rect.height() == 2.5)
                }));
            }
        }
    }

    #[test]
    fn m3e_toast_hover_preserves_remaining_time_and_undo_stays_clickable() {
        let style = inverse_style(M3eColorPreset::Indigo, false);
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let theme = BongTheme::from_preset(ThemePreset::BongWarm);
        let now = Instant::now();
        let mut toast = ToastState::default();
        let undo = test_undo_action();
        toast.show("Removed from queue", Some(undo.clone()), now);
        let render = |toast: &mut ToastState, at, events| {
            let mut action = None;
            let frame = ctx.run(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| {
                    action = render_m3e_toast(ctx, &theme, toast, 86.0, at, style);
                },
            );
            (frame, action)
        };
        let (frame, _) = render(&mut toast, now, Vec::new());
        let pos = frame
            .shapes
            .iter()
            .find_map(|entry| match &entry.shape {
                egui::Shape::Text(text)
                    if matches!(text.galley.job.text.as_str(), "Undo" | "Hoàn tác") =>
                {
                    Some(text.pos + text.galley.size() * 0.5)
                }
                _ => None,
            })
            .expect("undo label");
        let remaining = Duration::from_millis(200);
        let almost_expired = now + TOAST_DURATION - remaining;
        render(
            &mut toast,
            almost_expired,
            vec![egui::Event::PointerMoved(pos)],
        );
        assert_eq!(toast.expires_at, None);
        let later = now + TOAST_DURATION * 2;
        render(&mut toast, later, Vec::new());
        assert!(toast.message.is_some());
        render(&mut toast, later, vec![egui::Event::PointerGone]);
        assert_eq!(toast.remaining(later), Some(remaining));

        render(&mut toast, later, vec![egui::Event::PointerMoved(pos)]);
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let (_, pressed) = render(&mut toast, later + TOAST_DURATION, vec![button(true)]);
        assert!(pressed.is_none());
        let (_, clicked) = render(&mut toast, later + TOAST_DURATION, vec![button(false)]);
        assert_eq!(clicked, Some(undo));
        assert!(toast.message.is_none());
    }

    #[test]
    fn dismissing_hovered_m3e_toast_clears_temporary_pause_duration() {
        let style = inverse_style(M3eColorPreset::Indigo, false);
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let theme = BongTheme::from_preset(ThemePreset::BongWarm);
        let now = Instant::now();
        let pause_id = egui::Id::new("m3e_toast_remaining");
        let mut toast = ToastState::default();
        let render = |toast: &mut ToastState, at, events| {
            ctx.run(egui::RawInput { events, ..Default::default() }, |ctx| {
                render_m3e_toast(ctx, &theme, toast, 86.0, at, style);
            })
        };
        toast.show("Removed from queue", None, now);
        let frame = render(&mut toast, now, Vec::new());
        let rect = frame.shapes.iter().find_map(|entry| match &entry.shape {
            egui::Shape::Rect(shape) if shape.fill == style.inverse_surface => Some(shape.rect),
            _ => None,
        }).expect("M3E toast surface");
        let pos = pos2(rect.right() - 28.0, rect.center().y);
        let remaining = Duration::from_millis(200);
        let hovered_at = now + TOAST_DURATION - remaining;
        render(&mut toast, hovered_at, vec![egui::Event::PointerMoved(pos)]);
        assert_eq!(ctx.data(|data| data.get_temp::<Duration>(pause_id)), Some(remaining));
        assert_eq!(toast.expires_at, None);

        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        render(&mut toast, hovered_at, vec![button(true)]);
        render(&mut toast, hovered_at, vec![button(false)]);
        assert!(toast.message.is_none());
        assert_eq!(ctx.data(|data| data.get_temp::<Duration>(pause_id)), None);

        toast.show("Removed from queue", None, hovered_at);
        render(&mut toast, hovered_at, Vec::new());
        assert_eq!(ctx.data(|data| data.get_temp::<Duration>(pause_id)), Some(TOAST_DURATION));
        render(&mut toast, hovered_at, vec![egui::Event::PointerGone]);
        assert_eq!(toast.remaining(hovered_at), Some(TOAST_DURATION));
    }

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
        toast.show(
            "Đã thêm vào hàng đợi với tên bài hát rất dài để kiểm tra cắt gọn",
            None,
            now,
        );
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
