use std::f32::consts::{FRAC_PI_2, TAU};
use std::hash::Hash;
use std::time::{Duration, Instant};

use egui::epaint::PathShape;
use egui::{
    Color32, CornerRadius, CursorIcon, Painter, Pos2, Rect, Response, Sense, Shape, Stroke, Ui,
    Vec2, pos2, vec2,
};

use crate::ui::theme::BongTheme;

pub const HOLD_TO_UNLIKE_DURATION: Duration = Duration::from_millis(550);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct LikeHoldState {
    hold_start: Option<Instant>,
    suppress_next_click: bool,
    show_hold_hint: bool,
}

pub struct LikeButtonOutcome {
    pub response: Response,
    pub toggled: bool,
}

/// Draws a filled play triangle optically centered around `center`.
pub fn paint_play_icon(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let r = size * 0.44;
    let pts = vec![
        center + vec2(-r * 0.72, -r),
        center + vec2(r * 0.96, 0.0),
        center + vec2(-r * 0.72, r),
    ];
    painter.add(PathShape::convex_polygon(pts, color, Stroke::NONE));
}

/// Draws dual rounded pause bars centered around `center`.
pub fn paint_pause_icon(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let bar_w = (size * 0.24).max(2.4);
    let bar_h = size * 0.84;
    let offset = size * 0.22;
    painter.rect_filled(
        Rect::from_center_size(center + vec2(-offset, 0.0), vec2(bar_w, bar_h)),
        CornerRadius::same(1),
        color,
    );
    painter.rect_filled(
        Rect::from_center_size(center + vec2(offset, 0.0), vec2(bar_w, bar_h)),
        CornerRadius::same(1),
        color,
    );
}

/// Draws a crisp heart icon (`filled` solid or stroked outline).
pub fn paint_heart_icon(
    painter: &Painter,
    center: Pos2,
    size: f32,
    filled: bool,
    color: Color32,
) {
    let s = size * 0.44;
    if filled {
        let lobe_r = s * 0.50;
        painter.circle_filled(center + vec2(-s * 0.46, -s * 0.26), lobe_r, color);
        painter.circle_filled(center + vec2(s * 0.46, -s * 0.26), lobe_r, color);
        let lower = vec![
            center + vec2(-s * 0.94, -s * 0.14),
            center + vec2(0.0, -s * 0.34),
            center + vec2(s * 0.94, -s * 0.14),
            center + vec2(0.0, s * 0.94),
        ];
        painter.add(PathShape::convex_polygon(lower, color, Stroke::NONE));
    } else {
        let pts = vec![
            center + vec2(0.0, s * 0.92),
            center + vec2(-s * 0.88, s * 0.08),
            center + vec2(-s * 0.94, -s * 0.38),
            center + vec2(-s * 0.56, -s * 0.76),
            center + vec2(-s * 0.16, -s * 0.68),
            center + vec2(0.0, -s * 0.40),
            center + vec2(s * 0.16, -s * 0.68),
            center + vec2(s * 0.56, -s * 0.76),
            center + vec2(s * 0.94, -s * 0.38),
            center + vec2(s * 0.88, s * 0.08),
        ];
        let stroke = Stroke::new((size * 0.105).clamp(1.3, 1.8), color);
        painter.add(PathShape::closed_line(pts, stroke));
    }
}

/// Draws a clean beamed eighth-note vector icon for artwork placeholders.
pub fn paint_music_note_icon(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let head_c = center + vec2(-size * 0.14, size * 0.24);
    let head_r = (size * 0.18).max(2.2);
    painter.circle_filled(head_c, head_r, color);

    let stem_w = (size * 0.11).clamp(1.5, 2.4);
    let stem_x = head_c.x + head_r * 0.72;
    let stem_top = center + vec2(stem_x - center.x, -size * 0.34);
    let stem_bot = pos2(stem_x, head_c.y);
    painter.line_segment([stem_bot, stem_top], Stroke::new(stem_w, color));
    painter.line_segment(
        [stem_top, stem_top + vec2(size * 0.30, size * 0.16)],
        Stroke::new((stem_w * 1.15).clamp(1.8, 2.8), color),
    );
}

/// Draws 3 stacked queue lines with a compact play indicator on the lower right.
pub fn paint_queue_icon(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let stroke = Stroke::new((size * 0.105).clamp(1.4, 1.8), color);
    let left_x = center.x - size * 0.42;
    let right_top_x = center.x + size * 0.40;
    let right_bot_x = center.x + size * 0.02;

    painter.line_segment(
        [
            pos2(left_x, center.y - size * 0.28),
            pos2(right_top_x, center.y - size * 0.28),
        ],
        stroke,
    );
    painter.line_segment([pos2(left_x, center.y), pos2(right_top_x, center.y)], stroke);
    painter.line_segment(
        [
            pos2(left_x, center.y + size * 0.28),
            pos2(right_bot_x, center.y + size * 0.28),
        ],
        stroke,
    );

    let tri_c = center + vec2(size * 0.28, size * 0.26);
    let r = size * 0.18;
    let pts = vec![
        tri_c + vec2(-r * 0.7, -r),
        tri_c + vec2(r * 1.0, 0.0),
        tri_c + vec2(-r * 0.7, r),
    ];
    painter.add(PathShape::convex_polygon(pts, color, Stroke::NONE));
}

/// Draws a crisp `+` icon (`1.6px` stroke).
pub fn paint_plus_icon(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let half = size * 0.36;
    let stroke = Stroke::new(1.6_f32, color);
    painter.line_segment([center + vec2(-half, 0.0), center + vec2(half, 0.0)], stroke);
    painter.line_segment([center + vec2(0.0, -half), center + vec2(0.0, half)], stroke);
}

/// Draws a left-pointing back arrow icon.
pub fn paint_back_arrow_icon(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let stroke = Stroke::new(1.6_f32, color);
    let tip = center + vec2(-size * 0.36, 0.0);
    let tail = center + vec2(size * 0.38, 0.0);
    let head = size * 0.28;
    painter.line_segment([tip, tail], stroke);
    painter.line_segment([tip, tip + vec2(head, -head)], stroke);
    painter.line_segment([tip, tip + vec2(head, head)], stroke);
}

/// Draws a 4-point sparkle + accent dot icon for `Auto-Vibe`.
pub fn paint_sparkle_radio_icon(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let sc = center + vec2(-size * 0.06, size * 0.04);
    let outer = size * 0.42;
    let inner = size * 0.13;
    let horiz = vec![
        sc + vec2(-outer, 0.0),
        sc + vec2(0.0, -inner),
        sc + vec2(outer, 0.0),
        sc + vec2(0.0, inner),
    ];
    let vert = vec![
        sc + vec2(0.0, -outer),
        sc + vec2(inner, 0.0),
        sc + vec2(0.0, outer),
        sc + vec2(-inner, 0.0),
    ];
    painter.add(PathShape::convex_polygon(horiz, color, Stroke::NONE));
    painter.add(PathShape::convex_polygon(vert, color, Stroke::NONE));
    painter.circle_filled(
        center + vec2(size * 0.34, -size * 0.32),
        (size * 0.095).max(1.3),
        color,
    );
}

/// Draws a diagonal `X` close icon (`1.5px` stroke).
pub fn paint_close_icon(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let half = size * 0.34;
    let stroke = Stroke::new(1.5_f32, color);
    painter.line_segment(
        [center + vec2(-half, -half), center + vec2(half, half)],
        stroke,
    );
    painter.line_segment(
        [center + vec2(half, -half), center + vec2(-half, half)],
        stroke,
    );
}

/// Draws a crisp speaker + sound waves (or muted `X`) vector icon centered around `center`.
pub fn paint_volume_icon(
    painter: &Painter,
    center: Pos2,
    size: f32,
    muted: bool,
    color: Color32,
) {
    let s = size * 0.5;
    let body = vec![
        center + vec2(-s * 0.85, -s * 0.28),
        center + vec2(-s * 0.38, -s * 0.28),
        center + vec2(s * 0.05, -s * 0.68),
        center + vec2(s * 0.05, s * 0.68),
        center + vec2(-s * 0.38, s * 0.28),
        center + vec2(-s * 0.85, s * 0.28),
    ];
    painter.add(PathShape::convex_polygon(body, color, Stroke::NONE));

    let stroke = Stroke::new(1.3_f32, color);
    if muted {
        let xc = center + vec2(s * 0.54, 0.0);
        let d = s * 0.26;
        painter.line_segment([xc + vec2(-d, -d), xc + vec2(d, d)], stroke);
        painter.line_segment([xc + vec2(d, -d), xc + vec2(-d, d)], stroke);
    } else {
        painter.line_segment(
            [center + vec2(s * 0.28, -s * 0.28), center + vec2(s * 0.42, 0.0)],
            stroke,
        );
        painter.line_segment(
            [center + vec2(s * 0.42, 0.0), center + vec2(s * 0.28, s * 0.28)],
            stroke,
        );
        painter.line_segment(
            [center + vec2(s * 0.54, -s * 0.52), center + vec2(s * 0.78, 0.0)],
            stroke,
        );
        painter.line_segment(
            [center + vec2(s * 0.78, 0.0), center + vec2(s * 0.54, s * 0.52)],
            stroke,
        );
    }
}

/// Allocates and renders an icon-only clickable button with pointer cursor and optional tooltip.
pub fn icon_only_button(
    ui: &mut Ui,
    size: Vec2,
    rounding: CornerRadius,
    bg: Color32,
    hover_bg: Color32,
    tooltip: Option<&str>,
    paint_icon: impl FnOnce(&Painter, Pos2, bool),
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let hovered = resp.hovered();
    if hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let fill = if hovered { hover_bg } else { bg };
    if fill != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, rounding, fill);
    }
    paint_icon(ui.painter(), rect.center(), hovered);
    if let Some(tip) = tooltip {
        resp.on_hover_text(tip)
    } else {
        resp
    }
}

/// Renders a rounded pill button containing a vector icon on the left and text label on the right.
#[allow(clippy::too_many_arguments)]
pub fn pill_icon_button(
    ui: &mut Ui,
    label: &str,
    font_size: f32,
    bg: Color32,
    hover_bg: Color32,
    fg: Color32,
    icon_size: f32,
    paint_icon: impl FnOnce(&Painter, Pos2, Color32),
) -> Response {
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), egui::FontId::proportional(font_size), fg);
    let pad_x = 13.0_f32;
    let gap = 7.0_f32;
    let total_w = pad_x * 2.0 + icon_size + gap + galley.size().x;
    let total_h = (font_size + 15.0).max(28.0);

    let (rect, resp) = ui.allocate_exact_size(vec2(total_w, total_h), Sense::click());
    let hovered = resp.hovered();
    if hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let fill = if hovered { hover_bg } else { bg };
    ui.painter()
        .rect_filled(rect, CornerRadius::same((total_h * 0.5).round() as u8), fill);

    let icon_center = pos2(rect.left() + pad_x + icon_size * 0.5, rect.center().y);
    paint_icon(ui.painter(), icon_center, fg);

    let text_pos = pos2(
        rect.left() + pad_x + icon_size + gap,
        rect.center().y - galley.size().y * 0.5,
    );
    ui.painter().galley(text_pos, galley, fg);

    resp
}

fn step_like_hold(
    state: &mut LikeHoldState,
    is_liked: bool,
    primary_down_inside: bool,
    clicked: bool,
    hovered: bool,
    now: Instant,
) -> (bool, f32) {
    if !is_liked {
        state.hold_start = None;
        state.show_hold_hint = false;
        if state.suppress_next_click {
            if clicked || !primary_down_inside {
                state.suppress_next_click = false;
            }
            return (false, 0.0);
        }
        return (clicked, 0.0);
    }

    state.suppress_next_click = false;
    if primary_down_inside {
        state.show_hold_hint = false;
        let start = *state.hold_start.get_or_insert(now);
        let elapsed = now.saturating_duration_since(start);
        if elapsed >= HOLD_TO_UNLIKE_DURATION {
            state.hold_start = None;
            state.suppress_next_click = true;
            return (true, 0.0);
        }
        let progress =
            (elapsed.as_secs_f32() / HOLD_TO_UNLIKE_DURATION.as_secs_f32()).clamp(0.001, 1.0);
        return (false, progress);
    }

    state.hold_start = None;
    if clicked {
        state.show_hold_hint = true;
    } else if !hovered {
        state.show_hold_hint = false;
    }
    (false, 0.0)
}

/// Shared like button: single-click to like, continuous 550ms primary-hold with progress ring to unlike.
#[allow(clippy::too_many_arguments)]
pub fn like_button(
    ui: &mut Ui,
    id_salt: impl Hash,
    is_liked: bool,
    size: Vec2,
    icon_size: f32,
    hover_bg: Color32,
    theme: &BongTheme,
) -> LikeButtonOutcome {
    let id = ui.make_persistent_id(id_salt);
    let (rect, _) = ui.allocate_exact_size(size, Sense::empty());
    let mut resp = ui.interact(rect, id, Sense::click());
    let hovered = resp.hovered();
    if hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let primary_down_inside = resp.is_pointer_button_down_on()
        && ui.input(|i| i.pointer.primary_down())
        && ui.rect_contains_pointer(rect);

    let mut state = ui
        .memory(|m| m.data.get_temp::<LikeHoldState>(id))
        .unwrap_or_default();
    let (toggled, hold_progress) = step_like_hold(
        &mut state,
        is_liked,
        primary_down_inside,
        resp.clicked(),
        hovered,
        Instant::now(),
    );
    ui.memory_mut(|m| {
        if state == LikeHoldState::default() {
            m.data.remove_temp::<LikeHoldState>(id);
        } else {
            m.data.insert_temp(id, state);
        }
    });

    if hovered || hold_progress > 0.0 {
        let radius = (size.x.min(size.y) * 0.5).round() as u8;
        ui.painter()
            .rect_filled(rect, CornerRadius::same(radius), hover_bg);
    }

    let fg = if is_liked {
        theme.primary
    } else if hovered {
        theme.on_surface
    } else {
        theme.on_surface_variant
    };
    paint_heart_icon(ui.painter(), rect.center(), icon_size, is_liked, fg);

    if hold_progress > 0.0 {
        let ring_r = (size.x.min(size.y) * 0.5 - 1.5).max(icon_size * 0.5 + 1.5);
        ui.painter().circle_stroke(
            rect.center(),
            ring_r,
            Stroke::new(1.8_f32, theme.primary.gamma_multiply(0.22)),
        );
        let steps = ((hold_progress * 28.0).ceil() as usize).clamp(4, 28);
        let span = TAU * hold_progress;
        let pts: Vec<Pos2> = (0..=steps)
            .map(|i| {
                let angle = -FRAC_PI_2 + span * (i as f32 / steps as f32);
                rect.center() + vec2(angle.cos(), angle.sin()) * ring_r
            })
            .collect();
        ui.painter()
            .add(Shape::line(pts, Stroke::new(2.0_f32, theme.primary)));
        ui.ctx().request_repaint();
    }

    if is_liked {
        if state.show_hold_hint && hovered {
            resp.show_tooltip_text("Giữ để bỏ thích");
        } else {
            resp = resp.on_hover_text("Giữ để bỏ thích");
        }
    } else {
        resp = resp.on_hover_text("Yêu thích");
    }

    LikeButtonOutcome {
        response: resp,
        toggled,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme::ThemePreset;

    #[test]
    fn like_hold_state_machine_likes_on_click_and_unlikes_only_after_550ms_hold() {
        let mut state = LikeHoldState::default();
        let t0 = Instant::now();

        // Single click while unliked immediately likes.
        let (toggled, prog) = step_like_hold(&mut state, false, false, true, true, t0);
        assert!(toggled);
        assert_eq!(prog, 0.0);

        // Single click while liked does NOT unlike and sets hold hint.
        let (toggled, prog) = step_like_hold(&mut state, true, false, true, true, t0);
        assert!(!toggled);
        assert_eq!(prog, 0.0);
        assert!(state.show_hold_hint);

        // Hold for 300ms then release early cancels without unliking.
        let (_, prog1) = step_like_hold(&mut state, true, true, false, true, t0);
        assert!(prog1 > 0.0);
        let (toggled, prog2) = step_like_hold(
            &mut state,
            true,
            true,
            false,
            true,
            t0 + Duration::from_millis(300),
        );
        assert!(!toggled);
        assert!(prog2 > 0.5 && prog2 < 0.6);

        let (toggled, prog_cancel) = step_like_hold(
            &mut state,
            true,
            false,
            true,
            true,
            t0 + Duration::from_millis(320),
        );
        assert!(!toggled);
        assert_eq!(prog_cancel, 0.0);
        assert!(state.hold_start.is_none());

        // Hold continuously for 550ms triggers unlike.
        let t_hold = t0 + Duration::from_millis(500);
        let (toggled, prog_start) = step_like_hold(&mut state, true, true, false, true, t_hold);
        assert!(!toggled);
        assert!(prog_start > 0.0);

        let (toggled, prog_done) =
            step_like_hold(&mut state, true, true, false, true, t_hold + HOLD_TO_UNLIKE_DURATION);
        assert!(toggled);
        assert_eq!(prog_done, 0.0);
        assert!(state.suppress_next_click);

        // Release click immediately after 550ms unlike does NOT re-like.
        let (re_liked, _) = step_like_hold(
            &mut state,
            false,
            false,
            true,
            true,
            t_hold + Duration::from_millis(560),
        );
        assert!(!re_liked);
        assert!(!state.suppress_next_click);
    }

    #[test]
    fn like_button_requests_repaint_only_while_holding_liked_track() {
        let ctx = egui::Context::default();
        let theme = BongTheme::from_preset(ThemePreset::BongWarm);
        let mut btn_center = pos2(24.0, 24.0);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(200.0, 100.0));

        // 1. Settle initial layout, then verify idle frame on liked track -> zero repaint requests.
        let mut out_idle = egui::FullOutput::default();
        for _ in 0..2 {
            out_idle = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let out = like_button(
                            ui,
                            "test_like",
                            true,
                            vec2(28.0, 28.0),
                            15.0,
                            theme.secondary_container,
                            &theme,
                        );
                        btn_center = out.response.rect.center();
                        assert!(!out.toggled);
                    });
                },
            );
        }
        assert_eq!(out_idle.viewport_output[&egui::ViewportId::ROOT].repaint_delay, Duration::MAX);

        // 2. Hover + press and hold primary button -> immediate repaint requested.
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                events: vec![egui::Event::PointerMoved(btn_center)],
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    like_button(
                        ui,
                        "test_like",
                        true,
                        vec2(28.0, 28.0),
                        15.0,
                        theme.secondary_container,
                        &theme,
                    );
                });
            },
        );
        let out_hold = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                events: vec![
                    egui::Event::PointerMoved(btn_center),
                    egui::Event::PointerButton {
                        pos: btn_center,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: Default::default(),
                    },
                ],
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let out = like_button(
                        ui,
                        "test_like",
                        true,
                        vec2(28.0, 28.0),
                        15.0,
                        theme.secondary_container,
                        &theme,
                    );
                    assert!(!out.toggled);
                });
            },
        );
        assert_eq!(
            out_hold.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
            Duration::ZERO
        );

        // 3. Release early and move pointer off -> next idle frame requests zero repaints.
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                events: vec![
                    egui::Event::PointerButton {
                        pos: btn_center,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: Default::default(),
                    },
                    egui::Event::PointerMoved(pos2(190.0, 90.0)),
                ],
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let out = like_button(
                        ui,
                        "test_like",
                        true,
                        vec2(28.0, 28.0),
                        15.0,
                        theme.secondary_container,
                        &theme,
                    );
                    assert!(!out.toggled);
                });
            },
        );
        let mut out_after_release = egui::FullOutput::default();
        for _ in 0..2 {
            out_after_release = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        like_button(
                            ui,
                            "test_like",
                            true,
                            vec2(28.0, 28.0),
                            15.0,
                            theme.secondary_container,
                            &theme,
                        );
                    });
                },
            );
        }
        assert_eq!(
            out_after_release.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
            Duration::MAX
        );
    }
}
