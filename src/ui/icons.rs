use std::hash::Hash;

use bong::models::RepeatMode;
use egui::epaint::PathShape;
use egui::{
    Color32, CornerRadius, CursorIcon, Painter, Pos2, Rect, Response, Sense, Stroke, StrokeKind,
    Ui, Vec2, pos2, vec2,
};

use crate::ui::theme::BongTheme;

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

/// Draws an animated hamburger (`open_t = 0.0`) <-> `menu_open` (`open_t = 1.0`) vector icon.
pub fn paint_hamburger_icon(
    painter: &Painter,
    center: Pos2,
    size: f32,
    open_t: f32,
    color: Color32,
) {
    let t = open_t.clamp(0.0, 1.0);
    let half = size * 0.42;
    let dy = size * 0.28;
    let stroke = Stroke::new((size * 0.11).clamp(1.5, 1.8), color);

    // Top and bottom bars indent left as `open_t` approaches 1.0 to make room for the chevron.
    let top_bot_left = -half + t * (size * 0.24);
    let mid_left = -half + t * (size * 0.14);
    let right = half;

    painter.line_segment(
        [
            pos2(center.x + top_bot_left, center.y - dy),
            pos2(center.x + right, center.y - dy),
        ],
        stroke,
    );
    painter.line_segment(
        [
            pos2(center.x + mid_left, center.y),
            pos2(center.x + right, center.y),
        ],
        stroke,
    );
    painter.line_segment(
        [
            pos2(center.x + top_bot_left, center.y + dy),
            pos2(center.x + right, center.y + dy),
        ],
        stroke,
    );

    if t > 0.08 {
        let chev_fg = color.gamma_multiply(t);
        let chev_stroke = Stroke::new((size * 0.11).clamp(1.5, 1.8), chev_fg);
        let tip = pos2(center.x - half * 0.92, center.y);
        let arm = size * 0.20 * t;
        painter.line_segment([tip, tip + vec2(arm, -arm)], chev_stroke);
        painter.line_segment([tip, tip + vec2(arm, arm)], chev_stroke);
    }
}

/// Draws a crisp 4-point compass/diamond icon for `Khám phá`.
pub fn paint_explore_icon(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let r = size * 0.44;
    let stroke = Stroke::new(1.55_f32, color);
    painter.circle_stroke(center, r, stroke);
    let needle = vec![
        center + vec2(r * 0.44, -r * 0.44),
        center + vec2(r * 0.14, r * 0.14),
        center + vec2(-r * 0.44, r * 0.44),
        center + vec2(-r * 0.14, -r * 0.14),
    ];
    painter.add(PathShape::convex_polygon(needle, color, Stroke::NONE));
}

/// Draws a crisp shuffle crossed-arrows vector icon.
pub fn paint_shuffle_icon(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let s = size * 0.42;
    let stroke = Stroke::new(1.45_f32, color);
    painter.line_segment(
        [center + vec2(-s, -s * 0.58), center + vec2(-s * 0.18, -s * 0.58)],
        stroke,
    );
    painter.line_segment(
        [center + vec2(-s * 0.18, -s * 0.58), center + vec2(s * 0.22, s * 0.58)],
        stroke,
    );
    painter.line_segment(
        [center + vec2(s * 0.22, s * 0.58), center + vec2(s * 0.95, s * 0.58)],
        stroke,
    );

    painter.line_segment(
        [center + vec2(-s, s * 0.58), center + vec2(-s * 0.18, s * 0.58)],
        stroke,
    );
    painter.line_segment(
        [center + vec2(-s * 0.18, s * 0.58), center + vec2(s * 0.22, -s * 0.58)],
        stroke,
    );
    painter.line_segment(
        [center + vec2(s * 0.22, -s * 0.58), center + vec2(s * 0.95, -s * 0.58)],
        stroke,
    );

    let ah = s * 0.30;
    for y in [-s * 0.58, s * 0.58] {
        let tip = center + vec2(s * 0.98, y);
        painter.line_segment([tip, tip + vec2(-ah, -ah)], stroke);
        painter.line_segment([tip, tip + vec2(-ah, ah)], stroke);
    }
}

/// Draws a crisp repeat loop vector icon (`Off`, `All`, `One` with tiny vector `1`).
pub fn paint_repeat_icon(
    painter: &Painter,
    center: Pos2,
    size: f32,
    mode: RepeatMode,
    color: Color32,
) {
    let w = size * 0.42;
    let h = size * 0.30;
    let stroke = Stroke::new(1.45_f32, color);
    let ah = size * 0.14;

    // Top bar -> right arrow
    painter.line_segment(
        [center + vec2(-w, 0.0), center + vec2(-w, -h * 0.55)],
        stroke,
    );
    painter.line_segment(
        [center + vec2(-w, -h * 0.55), center + vec2(-w * 0.55, -h)],
        stroke,
    );
    painter.line_segment(
        [center + vec2(-w * 0.55, -h), center + vec2(w, -h)],
        stroke,
    );
    let top_tip = center + vec2(w, -h);
    painter.line_segment([top_tip, top_tip + vec2(-ah, -ah)], stroke);
    painter.line_segment([top_tip, top_tip + vec2(-ah, ah)], stroke);

    // Bottom bar -> left arrow
    painter.line_segment(
        [center + vec2(w, 0.0), center + vec2(w, h * 0.55)],
        stroke,
    );
    painter.line_segment(
        [center + vec2(w, h * 0.55), center + vec2(w * 0.55, h)],
        stroke,
    );
    painter.line_segment(
        [center + vec2(w * 0.55, h), center + vec2(-w, h)],
        stroke,
    );
    let bot_tip = center + vec2(-w, h);
    painter.line_segment([bot_tip, bot_tip + vec2(ah, -ah)], stroke);
    painter.line_segment([bot_tip, bot_tip + vec2(ah, ah)], stroke);

    if mode == RepeatMode::One {
        let s1 = Stroke::new(1.5_f32, color);
        painter.line_segment(
            [center + vec2(0.0, -size * 0.14), center + vec2(0.0, size * 0.15)],
            s1,
        );
        painter.line_segment(
            [
                center + vec2(0.0, -size * 0.14),
                center + vec2(-size * 0.09, -size * 0.06),
            ],
            s1,
        );
    }
}

/// Draws 3 stacked vertical dots (`⋮`) for track row context menus.
pub fn paint_more_vert_icon(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let r = (size * 0.095).clamp(1.3, 2.0);
    let dy = size * 0.28;
    for offset in [-dy, 0.0, dy] {
        painter.circle_filled(center + vec2(0.0, offset), r, color);
    }
}

/// Draws an up/down chevron for toggling the slide-up Now Playing overlay.
pub fn paint_chevron_up_down_icon(
    painter: &Painter,
    center: Pos2,
    size: f32,
    pointing_down: bool,
    color: Color32,
) {
    let w = size * 0.34;
    let h = size * 0.18;
    let dy = if pointing_down { h } else { -h };
    let stroke = Stroke::new(1.6_f32, color);
    painter.line_segment([center + vec2(-w, -dy), center + vec2(0.0, dy)], stroke);
    painter.line_segment([center + vec2(0.0, dy), center + vec2(w, -dy)], stroke);
}

/// Draws a crisp left/right chevron (`<` / `>`) for horizontal shelf steppers.
pub fn paint_chevron_left_right_icon(
    painter: &Painter,
    center: Pos2,
    size: f32,
    pointing_right: bool,
    color: Color32,
) {
    let w = size * 0.19;
    let h = size * 0.33;
    let dx = if pointing_right { w } else { -w };
    let stroke = Stroke::new(1.65_f32, color);
    painter.line_segment([center + vec2(-dx, -h), center + vec2(dx, 0.0)], stroke);
    painter.line_segment([center + vec2(dx, 0.0), center + vec2(-dx, h)], stroke);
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

/// M3E Heart icon-button toggle:
/// - Unliked: circular outline (`radius = size.y / 2`) + outline heart
/// - Liked: `12px` squircle filled (`primary_container`) + filled `primary` heart
///
/// Single click toggles immediately (paired with bottom Toast `Hoàn tác` undo).
pub fn m3e_heart_button(
    ui: &mut Ui,
    id_salt: impl Hash,
    is_liked: bool,
    size: Vec2,
    icon_size: f32,
    theme: &BongTheme,
) -> Response {
    let id = ui.make_persistent_id(id_salt);
    let (rect, _) = ui.allocate_exact_size(size, Sense::empty());
    let resp = ui.interact(rect, id, Sense::click());
    let hovered = resp.hovered();
    if hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let morph_t = ui.ctx().animate_bool_with_time(id.with("m3e"), is_liked, 0.16);
    let round_r = size.x.min(size.y) * 0.5;
    let squircle_r = 12.0_f32.min(round_r);
    let radius = (round_r + (squircle_r - round_r) * morph_t).round() as u8;

    let bg = if morph_t > 0.01 {
        let base = if hovered {
            theme.primary_container.linear_multiply(1.12)
        } else {
            theme.primary_container
        };
        base.gamma_multiply(morph_t)
    } else if hovered {
        theme.secondary_container
    } else {
        Color32::TRANSPARENT
    };
    if bg != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, CornerRadius::same(radius), bg);
    }

    if morph_t < 0.99 {
        let outline_alpha = (1.0 - morph_t) * if hovered { 0.85 } else { 0.45 };
        ui.painter().rect_stroke(
            rect.shrink(0.6),
            CornerRadius::same(radius),
            Stroke::new(1.1_f32, theme.on_surface_variant.gamma_multiply(outline_alpha)),
            StrokeKind::Inside,
        );
    }

    let fg = if is_liked {
        theme.primary
    } else if hovered {
        theme.on_surface
    } else {
        theme.on_surface_variant
    };
    paint_heart_icon(ui.painter(), rect.center(), icon_size, is_liked, fg);

    let tip = if is_liked {
        "Bỏ yêu thích"
    } else {
        "Yêu thích"
    };
    resp.on_hover_text(tip)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme::ThemePreset;
    use std::time::Duration;

    #[test]
    fn m3e_heart_button_toggles_on_click_and_stays_zero_repaint_when_idle() {
        let ctx = egui::Context::default();
        let theme = BongTheme::from_preset(ThemePreset::BongWarm);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(200.0, 100.0));
        let mut center = pos2(24.0, 24.0);
        let mut liked = false;

        // First frames settle the animate_bool_with_time state -> idle repaint_delay == MAX.
        let mut out_idle = egui::FullOutput::default();
        for f in 0..4 {
            out_idle = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(f as f64 * 0.2),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let resp = m3e_heart_button(
                            ui,
                            "test_m3e_heart",
                            liked,
                            vec2(30.0, 30.0),
                            15.0,
                            &theme,
                        );
                        center = resp.rect.center();
                    });
                },
            );
        }
        assert_eq!(
            out_idle.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
            Duration::MAX
        );

        // Single click toggles liked state immediately.
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(1.0),
                events: vec![
                    egui::Event::PointerMoved(center),
                    egui::Event::PointerButton {
                        pos: center,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: Default::default(),
                    },
                ],
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let resp = m3e_heart_button(
                        ui,
                        "test_m3e_heart",
                        liked,
                        vec2(30.0, 30.0),
                        15.0,
                        &theme,
                    );
                    if resp.clicked() {
                        liked = !liked;
                    }
                });
            },
        );
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(1.02),
                events: vec![egui::Event::PointerButton {
                    pos: center,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: Default::default(),
                }],
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let resp = m3e_heart_button(
                        ui,
                        "test_m3e_heart",
                        liked,
                        vec2(30.0, 30.0),
                        15.0,
                        &theme,
                    );
                    if resp.clicked() {
                        liked = !liked;
                    }
                });
            },
        );
        assert!(liked);
    }

    #[test]
    fn vector_icons_paint_without_panicking() {
        let ctx = egui::Context::default();
        let out = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let p = ui.painter();
                let c = pos2(50.0, 50.0);
                paint_hamburger_icon(p, c, 16.0, 0.5, Color32::WHITE);
                paint_explore_icon(p, c, 16.0, Color32::WHITE);
                paint_shuffle_icon(p, c, 16.0, Color32::WHITE);
                paint_repeat_icon(p, c, 16.0, RepeatMode::One, Color32::WHITE);
                paint_more_vert_icon(p, c, 16.0, Color32::WHITE);
                paint_chevron_up_down_icon(p, c, 16.0, true, Color32::WHITE);
                paint_chevron_left_right_icon(p, c, 16.0, false, Color32::WHITE);
                paint_chevron_left_right_icon(p, c, 16.0, true, Color32::WHITE);
            });
        });
        assert!(!out.shapes.is_empty());
    }
}
