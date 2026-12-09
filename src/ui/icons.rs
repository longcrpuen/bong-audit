use std::hash::Hash;
use std::time::Duration;

use bong::models::RepeatMode;
use egui::epaint::{PathShape, RectShape};
use egui::{
    Color32, CornerRadius, CursorIcon, Id, Order, Painter, Pos2, Rect, Response, Sense, Stroke,
    Ui, Vec2, pos2, vec2,
};

use crate::ui::theme::BongTheme;

pub const DEFAULT_UNLIKE_MS: f64 = 600.0;
const UNLIKE_RETURN_SECS: f64 = 0.18;
const UNLIKE_HINT_SECS: f64 = 3.0;
const UNLIKE_HINT_TEXT: &str = "Giữ để bỏ thích";
const UNLIKE_HINT_MEMORY_KEY: &str = "bong_unlike_hold_hint";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeartAction {
    None,
    Like,
    Unlike,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum UnlikePhase {
    Idle,
    Pressed(f64),
    Returning { since: f64, from: f32 },
    Accepted(f64),
}

#[derive(Debug, Clone, Copy)]
struct UnlikeHintState {
    owner: Id,
    anchor: Pos2,
    until: f64,
}

impl Default for UnlikeHintState {
    fn default() -> Self {
        Self {
            owner: Id::NULL,
            anchor: Pos2::ZERO,
            until: 0.0,
        }
    }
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

/// Draws 3 clean symmetric horizontal rounded hamburger bars (`18px` wide, `1.8px` stroke,
/// `5px` vertical spacing, pixel-snapped).
pub fn paint_hamburger_icon(painter: &Painter, center: Pos2, color: Color32) {
    let px = 1.0 / painter.ctx().pixels_per_point().max(1.0);
    let snap = |v: f32| (v / px).round() * px;
    let bar_w = 18.0_f32;
    let bar_h = 1.8_f32;
    let cx = snap(center.x);
    let cy = snap(center.y);

    for dy in [-5.0_f32, 0.0, 5.0] {
        let rect = Rect::from_center_size(pos2(cx, snap(cy + dy)), vec2(bar_w, bar_h));
        painter.rect_filled(rect, CornerRadius::same(1), color);
    }
}

/// Paints the 3-bar animated white equalizer matching `ytm-rs/src/ui/widgets.rs`.
/// Returns the blended `on` animation factor (`0.0` once settled while paused, emitting 0 repaints).
pub fn paint_equalizer_bars(ui: &Ui, id: Id, rect: Rect, playing: bool) -> f32 {
    const WAVES: [(f32, f32, f32); 3] = [(4.1, 2.3, 0.0), (3.3, 5.2, 1.9), (4.7, 2.9, 3.7)];
    const REST: [f32; 3] = [0.35, 0.6, 0.45];

    let on = crate::ui::theme::anim_bool_timed(ui.ctx(), id, playing, 0.35);
    let bar_w = (rect.width() * 0.22).max(2.0);
    let gap = bar_w * 0.75;
    let total_w = bar_w * 3.0 + gap * 2.0;
    let start_x = rect.center().x - total_w * 0.5;
    let t = ui.input(|i| i.time) as f32;
    let painter = ui.painter();

    for i in 0..3 {
        let (f1, f2, ph) = WAVES[i];
        let live = (0.5 + 0.3 * (t * f1 + ph).sin() + 0.2 * (t * f2 + ph * 1.3).sin())
            .clamp(0.18, 1.0);
        let h_frac = REST[i] + (live - REST[i]) * on;
        let bar_h = (rect.height() * h_frac).max(2.0);
        let x0 = start_x + i as f32 * (bar_w + gap);
        let bar_rect = Rect::from_min_max(
            pos2(x0, rect.bottom() - bar_h),
            pos2(x0 + bar_w, rect.bottom()),
        );
        painter.add(
            RectShape::filled(bar_rect, CornerRadius::same(1), Color32::WHITE)
                .with_round_to_pixels(false),
        );
    }

    if on > 0.0 {
        ui.ctx().request_repaint_after(Duration::from_millis(16));
    }

    on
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

/// Draws a crisp shuffle crossed-arrows vector icon using connected polylines whose strokes
/// stay strictly within the icon's padded inner bounding box (`size x size` shrunk by `1.2px`).
pub fn paint_shuffle_icon(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let rx = size * 0.35;
    let ry = size * 0.22;
    let bend_l = -size * 0.12;
    let bend_r = size * 0.12;
    let ah = size * 0.11;
    let stroke = Stroke::new((size * 0.095).clamp(1.3, 1.5), color);

    painter.add(PathShape::line(
        vec![
            center + vec2(-rx, -ry),
            center + vec2(bend_l, -ry),
            center + vec2(bend_r, ry),
            center + vec2(rx, ry),
        ],
        stroke,
    ));
    painter.add(PathShape::line(
        vec![
            center + vec2(-rx, ry),
            center + vec2(bend_l, ry),
            center + vec2(bend_r, -ry),
            center + vec2(rx, -ry),
        ],
        stroke,
    ));

    for y in [-ry, ry] {
        let tip = center + vec2(rx, y);
        painter.add(PathShape::line(
            vec![tip + vec2(-ah, -ah), tip, tip + vec2(-ah, ah)],
            stroke,
        ));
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

fn cubic_bezier(p0: Vec2, p1: Vec2, p2: Vec2, p3: Vec2, t: f32) -> Vec2 {
    let u = 1.0 - t;
    p0 * (u * u * u)
        + p1 * (3.0 * u * u * t)
        + p2 * (3.0 * u * t * t)
        + p3 * (t * t * t)
}

/// Draws a crisp Material / `ytm-rs`-proportioned heart icon (`filled` solid or `~1.8px` outline).
pub fn paint_heart_icon(
    painter: &Painter,
    center: Pos2,
    size: f32,
    filled: bool,
    color: Color32,
) {
    let scale = size / 21.6;
    let map_pt = |v: Vec2| center + vec2((v.x - 12.0) * scale, (v.y - 12.15) * scale);

    // Smooth C1 right-half contour in a 24x24 viewbox from top cleft (12.0, 5.2) to tip (12.0, 21.2).
    let mut right_raw = Vec::with_capacity(17);
    right_raw.push(vec2(12.0, 5.2));
    for i in 1..=5 {
        right_raw.push(cubic_bezier(
            vec2(12.0, 5.2),
            vec2(13.1, 3.85),
            vec2(14.75, 3.0),
            vec2(16.5, 3.0),
            i as f32 / 5.0,
        ));
    }
    for i in 1..=5 {
        right_raw.push(cubic_bezier(
            vec2(16.5, 3.0),
            vec2(19.58, 3.0),
            vec2(22.0, 5.42),
            vec2(22.0, 8.5),
            i as f32 / 5.0,
        ));
    }
    for i in 1..=6 {
        right_raw.push(cubic_bezier(
            vec2(22.0, 8.5),
            vec2(22.0, 12.55),
            vec2(17.8, 16.4),
            vec2(12.0, 21.2),
            i as f32 / 6.0,
        ));
    }

    if filled {
        let mut right_half: Vec<Pos2> = right_raw.iter().copied().map(map_pt).collect();
        right_half.push(map_pt(vec2(11.75, 13.0)));

        let mut left_half = Vec::with_capacity(right_raw.len() + 1);
        left_half.push(map_pt(vec2(12.25, 13.0)));
        for v in right_raw.iter().rev() {
            left_half.push(map_pt(vec2(24.0 - v.x, v.y)));
        }

        painter.add(PathShape::convex_polygon(left_half, color, Stroke::NONE));
        painter.add(PathShape::convex_polygon(right_half, color, Stroke::NONE));
    } else {
        let mut pts: Vec<Pos2> = right_raw.iter().copied().map(map_pt).collect();
        for v in right_raw[1..right_raw.len() - 1].iter().rev() {
            pts.push(map_pt(vec2(24.0 - v.x, v.y)));
        }
        let stroke = Stroke::new((size * 0.096).clamp(1.5, 1.85), color);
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

/// Paints a minimal vector user silhouette (head + upper shoulders arc) inside a circular avatar.
pub fn paint_user_silhouette_icon(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let head_center = center + vec2(0.0, -size * 0.10);
    painter.circle_filled(head_center, size * 0.16, color);

    let sh_center = center + vec2(0.0, size * 0.30);
    let sh_r = size * 0.27;
    let steps = 16usize;
    let pts: Vec<Pos2> = (0..=steps)
        .map(|i| {
            let angle = std::f32::consts::PI + (i as f32 / steps as f32) * std::f32::consts::PI;
            sh_center + vec2(angle.cos() * sh_r, angle.sin() * sh_r)
        })
        .collect();
    painter.add(PathShape::convex_polygon(pts, color, Stroke::NONE));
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
        let min_side = size.x.min(size.y);
        let is_circle = (size.x - size.y).abs() < 0.5
            && f32::from(rounding.nw) >= min_side * 0.45
            && rounding.nw == rounding.ne
            && rounding.nw == rounding.sw
            && rounding.nw == rounding.se;
        if is_circle {
            // Paint circular hover targets via `circle_filled` rather than `rect_filled` with
            // `r == size / 2`, preventing fractional-DPI corner-arc fold lines on translucent fills.
            ui.painter().circle_filled(rect.center(), min_side * 0.5, fill);
        } else {
            ui.painter().rect_filled(rect, rounding, fill);
        }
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

fn lerp_color32(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let inv = 1.0 - t;
    Color32::from_rgba_unmultiplied(
        (f32::from(a.r()) * inv + f32::from(b.r()) * t).round() as u8,
        (f32::from(a.g()) * inv + f32::from(b.g()) * t).round() as u8,
        (f32::from(a.b()) * inv + f32::from(b.b()) * t).round() as u8,
        (f32::from(a.a()) * inv + f32::from(b.a()) * t).round() as u8,
    )
}

fn hint_state_id() -> Id {
    Id::new(UNLIKE_HINT_MEMORY_KEY)
}

/// Paints the floating `"Giữ để bỏ thích"` tooltip pill on `Order::Tooltip` when active.
pub fn render_unlike_hold_hint(ctx: &egui::Context, theme: &BongTheme) {
    let now = ctx.input(|i| i.time);
    let Some(hint) = ctx.data(|d| d.get_temp::<UnlikeHintState>(hint_state_id())) else {
        return;
    };
    if now >= hint.until {
        ctx.data_mut(|d| d.remove_temp::<UnlikeHintState>(hint_state_id()));
        return;
    }

    let remaining = (hint.until - now) as f32;
    let fade = (remaining / 0.25).clamp(0.0, 1.0);
    let layer = egui::LayerId::new(Order::Tooltip, Id::new("bong_unlike_hold_tooltip"));
    let painter = ctx.layer_painter(layer);
    let font = egui::FontId::proportional(11.5);
    let fg = theme.on_surface.gamma_multiply(fade);
    let bg = theme.surface_container_highest.gamma_multiply(fade);
    let galley = painter.layout_no_wrap(UNLIKE_HINT_TEXT.to_owned(), font, fg);
    let pill_size = galley.size() + vec2(14.0, 8.0);
    let screen = ctx.screen_rect();
    let cx = hint.anchor.x.clamp(
        screen.left() + pill_size.x * 0.5 + 6.0,
        (screen.right() - pill_size.x * 0.5 - 6.0).max(screen.left() + pill_size.x * 0.5),
    );
    let cy = (hint.anchor.y - pill_size.y * 0.5 - 6.0)
        .max(screen.top() + pill_size.y * 0.5 + 4.0);
    let pill_rect = Rect::from_center_size(pos2(cx, cy), pill_size);

    painter.rect_filled(pill_rect, CornerRadius::same(10), bg);
    painter.galley(pill_rect.center() - galley.size() * 0.5, galley, fg);
    ctx.request_repaint_after(Duration::from_millis(16));
}

/// Borderless vector Heart button with `600ms` Hold-to-Unlike (`ytm-rs/src/ui/ratings.rs` parity):
/// - Unliked: clicking likes immediately (`HeartAction::Like`).
/// - Liked: quick click (< 600ms) keeps liked and shows `"Giữ để bỏ thích"` tooltip pill for 3.0s;
///   holding primary pointer down >= 600ms smoothly drains heart fill toward dim gray and returns
///   `HeartAction::Unlike`.
/// - Requests `16ms` repaints ONLY while pressing, returning, or displaying the hint (`0 Hz` idle).
pub fn borderless_heart_button(
    ui: &mut Ui,
    id_salt: impl Hash,
    is_liked: bool,
    size: Vec2,
    icon_size: f32,
    theme: &BongTheme,
) -> (HeartAction, Response) {
    let id = ui.make_persistent_id(id_salt);
    let phase_id = id.with("unlike_hold");
    let (rect, _) = ui.allocate_exact_size(size, Sense::empty());
    let resp = ui.interact(rect, id, Sense::click_and_drag());
    let hovered = resp.hovered();
    if hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let now = ui.input(|i| i.time);
    let mut action = HeartAction::None;
    let mut drain_progress = 0.0_f32;

    if !is_liked {
        ui.ctx()
            .data_mut(|d| d.insert_temp(phase_id, UnlikePhase::Idle));
        let fg = if hovered {
            theme.on_surface
        } else {
            theme.on_surface_variant
        };
        paint_heart_icon(ui.painter(), rect.center(), icon_size, false, fg);
        if resp.clicked() {
            action = HeartAction::Like;
        }
        return (action, resp);
    }

    let mut phase = ui
        .ctx()
        .data(|d| d.get_temp::<UnlikePhase>(phase_id))
        .unwrap_or(UnlikePhase::Idle);
    let pointer_primary_down = ui.input(|i| i.pointer.primary_down());
    let held = (resp.is_pointer_button_down_on() || (pointer_primary_down && hovered))
        && ui.rect_contains_pointer(rect);

    if held {
        match phase {
            UnlikePhase::Idle | UnlikePhase::Returning { .. } => {
                phase = UnlikePhase::Pressed(now);
                drain_progress = 0.0;
                ui.ctx().request_repaint_after(Duration::from_millis(16));
            }
            UnlikePhase::Pressed(start) => {
                let p = (((now - start) * 1000.0) / DEFAULT_UNLIKE_MS).clamp(0.0, 1.0) as f32;
                if p >= 1.0 {
                    phase = UnlikePhase::Accepted(now);
                    drain_progress = 1.0;
                    action = HeartAction::Unlike;
                    ui.ctx()
                        .data_mut(|d| d.remove_temp::<UnlikeHintState>(hint_state_id()));
                } else {
                    drain_progress = p;
                    ui.ctx().request_repaint_after(Duration::from_millis(16));
                }
            }
            UnlikePhase::Accepted(_) => {
                drain_progress = 1.0;
            }
        }
    } else {
        match phase {
            UnlikePhase::Pressed(start) => {
                let from = (((now - start) * 1000.0) / DEFAULT_UNLIKE_MS).clamp(0.0, 1.0) as f32;
                ui.ctx().data_mut(|d| {
                    d.insert_temp(
                        hint_state_id(),
                        UnlikeHintState {
                            owner: id,
                            anchor: rect.center_top(),
                            until: now + UNLIKE_HINT_SECS,
                        },
                    );
                });
                if from > 0.01 {
                    phase = UnlikePhase::Returning { since: now, from };
                    drain_progress = from;
                } else {
                    phase = UnlikePhase::Idle;
                    drain_progress = 0.0;
                }
                ui.ctx().request_repaint_after(Duration::from_millis(16));
            }
            UnlikePhase::Returning { since, from } => {
                let frac = ((now - since) / UNLIKE_RETURN_SECS).clamp(0.0, 1.0) as f32;
                if frac >= 1.0 {
                    phase = UnlikePhase::Idle;
                    drain_progress = 0.0;
                } else {
                    drain_progress = from * (1.0 - frac);
                    ui.ctx().request_repaint_after(Duration::from_millis(16));
                }
            }
            UnlikePhase::Accepted(_) => {
                phase = UnlikePhase::Idle;
                drain_progress = 0.0;
            }
            UnlikePhase::Idle => {
                if resp.clicked() {
                    ui.ctx().data_mut(|d| {
                        d.insert_temp(
                            hint_state_id(),
                            UnlikeHintState {
                                owner: id,
                                anchor: rect.center_top(),
                                until: now + UNLIKE_HINT_SECS,
                            },
                        );
                    });
                    ui.ctx().request_repaint_after(Duration::from_millis(16));
                }
            }
        }
    }

    ui.ctx().data_mut(|d| d.insert_temp(phase_id, phase));

    let dim_gray = theme.on_surface_variant.gamma_multiply(0.55);
    let fill_factor = (1.0 - drain_progress).clamp(0.0, 1.0);
    let active_fg = if hovered && drain_progress <= 0.01 {
        theme.primary.linear_multiply(1.08)
    } else {
        theme.primary
    };
    let fg = lerp_color32(dim_gray, active_fg, fill_factor);

    if drain_progress > 0.001 {
        // Show dim outline behind the draining filled heart so hold progress reads unmistakably.
        paint_heart_icon(ui.painter(), rect.center(), icon_size, false, dim_gray);
        if fill_factor > 0.02 {
            let half = icon_size * 0.52;
            let fill_top = rect.center().y + half - (half * 2.0 * fill_factor);
            let clip_rect = Rect::from_min_max(
                pos2(rect.left() - 2.0, fill_top),
                pos2(rect.right() + 2.0, rect.bottom() + 2.0),
            );
            let clipped = ui.painter().with_clip_rect(ui.clip_rect().intersect(clip_rect));
            paint_heart_icon(&clipped, rect.center(), icon_size, true, fg);
        }
    } else {
        paint_heart_icon(ui.painter(), rect.center(), icon_size, true, fg);
    }

    // Paint the tooltip if this button owns the active hint (works in both app & standalone tests).
    let owns_hint = ui.ctx().data(|d| {
        d.get_temp::<UnlikeHintState>(hint_state_id())
            .is_some_and(|h| h.owner == id)
    });
    if owns_hint {
        render_unlike_hold_hint(ui.ctx(), theme);
    }

    (action, resp)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme::ThemePreset;

    #[test]
    fn unlike_hold_quick_click_shows_hint_and_600ms_hold_unlikes_with_zero_hz_idle() {
        let ctx = egui::Context::default();
        crate::ui::theme::configure_vietnamese_fonts(&ctx);
        let theme = BongTheme::from_preset(ThemePreset::BongWarm);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(260.0, 120.0));
        let mut center = pos2(30.0, 40.0);
        let mut liked = false;

        // Warm up egui's initial layout pass; settled unliked frame must be 0 Hz (Duration::MAX).
        let mut out_idle = egui::FullOutput::default();
        for f in 0..3 {
            out_idle = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(f as f64 * 0.02),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let (act, resp) = borderless_heart_button(
                            ui,
                            "test_unlike_hold",
                            liked,
                            vec2(30.0, 30.0),
                            15.0,
                            &theme,
                        );
                        assert_eq!(act, HeartAction::None);
                        center = resp.rect.center();
                    });
                },
            );
        }
        assert_eq!(
            out_idle.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
            Duration::MAX
        );

        // Clicking an unliked heart likes immediately.
        for (t, pressed) in [(0.10, true), (0.12, false)] {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(t),
                    events: vec![
                        egui::Event::PointerMoved(center),
                        egui::Event::PointerButton {
                            pos: center,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: Default::default(),
                        },
                    ],
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let (act, _) = borderless_heart_button(
                            ui,
                            "test_unlike_hold",
                            liked,
                            vec2(30.0, 30.0),
                            15.0,
                            &theme,
                        );
                        if act == HeartAction::Like {
                            liked = true;
                        }
                    });
                },
            );
        }
        assert!(liked, "clicking unliked heart must like immediately");

        // Quick click on liked heart (< 600ms) must NOT unlike and must display hint tooltip.
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(1.00),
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
                    let (act, _) = borderless_heart_button(
                        ui,
                        "test_unlike_hold",
                        liked,
                        vec2(30.0, 30.0),
                        15.0,
                        &theme,
                    );
                    assert_eq!(act, HeartAction::None);
                });
            },
        );
        let quick_release_out = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(1.12),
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
                    let (act, _) = borderless_heart_button(
                        ui,
                        "test_unlike_hold",
                        liked,
                        vec2(30.0, 30.0),
                        15.0,
                        &theme,
                    );
                    assert_eq!(act, HeartAction::None, "quick click must not unlike");
                });
            },
        );
        assert!(liked, "track must remain liked after quick click");
        assert!(
            ctx.data(|d| d.get_temp::<UnlikeHintState>(hint_state_id()).is_some()),
            "quick click on liked heart must activate the 3s hold hint"
        );
        assert!(
            quick_release_out.viewport_output[&egui::ViewportId::ROOT].repaint_delay
                <= Duration::from_millis(20),
            "returning animation + hint must schedule ~16ms repaint"
        );

        // After 3.0s hint expires and return animation finishes -> back to 0 Hz (Duration::MAX).
        let mut after_hint = egui::FullOutput::default();
        for t in [1.5, 4.5, 4.6] {
            after_hint = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(t),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let _ = borderless_heart_button(
                            ui,
                            "test_unlike_hold",
                            liked,
                            vec2(30.0, 30.0),
                            15.0,
                            &theme,
                        );
                    });
                },
            );
        }
        assert_eq!(
            after_hint.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
            Duration::MAX,
            "expired hint must settle cleanly to 0 Hz idle"
        );

        // Holding primary pointer down >= 600ms drains fill and triggers HeartAction::Unlike.
        let mut unliked = false;
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(5.00),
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
                    let (act, _) = borderless_heart_button(
                        ui,
                        "test_unlike_hold",
                        liked,
                        vec2(30.0, 30.0),
                        15.0,
                        &theme,
                    );
                    assert_eq!(act, HeartAction::None);
                });
            },
        );
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(5.65),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let (act, _) = borderless_heart_button(
                        ui,
                        "test_unlike_hold",
                        liked,
                        vec2(30.0, 30.0),
                        15.0,
                        &theme,
                    );
                    if act == HeartAction::Unlike {
                        unliked = true;
                        liked = false;
                    }
                });
            },
        );
        assert!(unliked && !liked, "holding >= 600ms must trigger Unlike");
    }

    #[test]
    fn equalizer_bars_animate_while_playing_and_settle_to_zero_hz_when_paused() {
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(120.0, 120.0));
        let eq_rect = Rect::from_min_size(pos2(20.0, 20.0), vec2(24.0, 24.0));
        let eq_id = Id::new("test_eq_bars");

        // Playing: requests 16ms repaints and ramps `on` upward.
        let mut on_playing = 0.0_f32;
        let mut playing_out = egui::FullOutput::default();
        for (idx, t) in [0.0_f64, 0.2, 0.45].iter().enumerate() {
            playing_out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(*t),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        on_playing = paint_equalizer_bars(ui, eq_id, eq_rect, true);
                    });
                },
            );
            if idx == 2 {
                assert!(on_playing > 0.9, "expected on ~= 1.0 while playing, got {on_playing}");
            }
        }
        assert!(
            playing_out.viewport_output[&egui::ViewportId::ROOT].repaint_delay
                <= Duration::from_millis(20)
        );

        // Paused: smoothly settles down to 0.0 and emits zero repaints (Duration::MAX).
        let mut on_paused = 1.0_f32;
        let mut paused_out = egui::FullOutput::default();
        for t in [0.5_f64, 0.7, 1.0, 1.5] {
            paused_out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(t),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        on_paused = paint_equalizer_bars(ui, eq_id, eq_rect, false);
                    });
                },
            );
        }
        assert_eq!(on_paused, 0.0, "paused EQ must settle to rest heights (on == 0.0)");
        assert_eq!(
            paused_out.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
            Duration::MAX,
            "settled paused EQ must request 0 Hz repaints"
        );
    }

    #[test]
    fn vector_icons_paint_without_panicking() {
        let ctx = egui::Context::default();
        let out = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let p = ui.painter();
                let c = pos2(50.0, 50.0);
                paint_hamburger_icon(p, c, Color32::WHITE);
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

    #[test]
    fn paint_shuffle_icon_strokes_stay_within_padded_inner_bounds_and_hover_uses_circle() {
        let ctx = egui::Context::default();
        ctx.set_pixels_per_point(1.25);
        for size in [14.0_f32, 15.0, 16.0, 20.0] {
            let center = pos2(64.3, 48.7);
            let inner_bounds = Rect::from_center_size(center, vec2(size, size)).shrink(1.2);
            let mut icon_shapes = Vec::new();
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let (_, painter) =
                        ui.allocate_painter(vec2(128.0, 96.0), Sense::hover());
                    let before = ui.ctx().graphics(|g| {
                        g.get(painter.layer_id())
                            .map_or(0, |l| l.all_entries().count())
                    });
                    paint_shuffle_icon(&painter, center, size, Color32::WHITE);
                    ui.ctx().graphics(|g| {
                        if let Some(list) = g.get(painter.layer_id()) {
                            for cs in list.all_entries().skip(before) {
                                if !matches!(cs.shape, egui::Shape::Noop) {
                                    icon_shapes.push(cs.shape.clone());
                                }
                            }
                        }
                    });
                });
            });

            assert_eq!(
                icon_shapes.len(),
                4,
                "shuffle icon must emit exactly 4 connected polylines (2 crossed shafts + 2 arrowheads)"
            );
            for shape in &icon_shapes {
                match shape {
                    egui::Shape::Path(path) => {
                        let half_w = path.stroke.width * 0.5;
                        for pt in &path.points {
                            let pt_box = Rect::from_center_size(*pt, vec2(half_w * 2.0, half_w * 2.0));
                            assert!(
                                inner_bounds.contains_rect(pt_box),
                                "shuffle stroke point {pt:?} (+-{half_w}) exceeded padded inner box {inner_bounds:?} at size {size}"
                            );
                        }
                    }
                    other => panic!("unexpected non-polyline shape in paint_shuffle_icon: {other:?}"),
                }
            }
        }

        // Verify circular `icon_only_button` hover emits `Shape::Circle` (never `Shape::Rect` with r=14).
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(200.0, 200.0));
        let hover_pos = pos2(24.0, 24.0);
        let mut hover_out = egui::FullOutput::default();
        for _ in 0..2 {
            hover_out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events: vec![egui::Event::PointerMoved(hover_pos)],
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ctx, |ui| {
                            ui.scope_builder(
                                egui::UiBuilder::new()
                                    .max_rect(Rect::from_min_size(pos2(10.0, 10.0), vec2(28.0, 28.0))),
                                |ui| {
                                    let _ = icon_only_button(
                                        ui,
                                        vec2(28.0, 28.0),
                                        CornerRadius::same(14),
                                        Color32::TRANSPARENT,
                                        Color32::from_white_alpha(24),
                                        None,
                                        |p, c, _| paint_shuffle_icon(p, c, 15.0, Color32::WHITE),
                                    );
                                },
                            );
                        });
                },
            );
        }
        assert!(
            hover_out.shapes.iter().any(|cs| matches!(
                &cs.shape,
                egui::Shape::Circle(c) if c.fill == Color32::from_white_alpha(24)
            )),
            "circular icon_only_button hover must emit Shape::Circle"
        );
        assert!(
            !hover_out.shapes.iter().any(|cs| matches!(
                &cs.shape,
                egui::Shape::Rect(r) if r.fill == Color32::from_white_alpha(24)
            )),
            "circular icon_only_button hover must never emit rounded-rect corner-fold Shape::Rect"
        );
    }

    #[test]
    fn heart_icon_filled_halves_are_strictly_convex_and_outline_uses_1_8px_stroke() {
        let ctx = egui::Context::default();
        let mut filled_shapes = Vec::new();
        let mut outline_shapes = Vec::new();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let (_, painter) = ui.allocate_painter(vec2(120.0, 60.0), Sense::hover());
                let b0 = ui.ctx().graphics(|g| {
                    g.get(painter.layer_id())
                        .map_or(0, |l| l.all_entries().count())
                });
                paint_heart_icon(&painter, pos2(30.0, 30.0), 19.0, true, Color32::WHITE);
                let b1 = ui.ctx().graphics(|g| {
                    let list = g.get(painter.layer_id()).expect("layer");
                    for cs in list.all_entries().skip(b0) {
                        if !matches!(cs.shape, egui::Shape::Noop) {
                            filled_shapes.push(cs.shape.clone());
                        }
                    }
                    list.all_entries().count()
                });
                paint_heart_icon(&painter, pos2(80.0, 30.0), 18.0, false, Color32::WHITE);
                ui.ctx().graphics(|g| {
                    if let Some(list) = g.get(painter.layer_id()) {
                        for cs in list.all_entries().skip(b1) {
                            if !matches!(cs.shape, egui::Shape::Noop) {
                                outline_shapes.push(cs.shape.clone());
                            }
                        }
                    }
                });
            });
        });

        assert_eq!(filled_shapes.len(), 2, "filled heart must emit 2 convex halves");
        for shape in &filled_shapes {
            let egui::Shape::Path(poly) = shape else {
                panic!("expected PathShape::convex_polygon, got {shape:?}");
            };
            let n = poly.points.len();
            assert!(n >= 10);
            for i in 0..n {
                let a = poly.points[i];
                let b = poly.points[(i + 1) % n];
                let c = poly.points[(i + 2) % n];
                let cross = (b.x - a.x) * (c.y - b.y) - (b.y - a.y) * (c.x - b.x);
                assert!(
                    cross > -1e-4,
                    "filled heart half vertex {i} must turn monotonically clockwise, cross = {cross}"
                );
            }
        }

        assert_eq!(outline_shapes.len(), 1);
        let egui::Shape::Path(outline) = &outline_shapes[0] else {
            panic!("expected closed_line PathShape");
        };
        assert!(outline.closed);
        assert!(
            (outline.stroke.width - 1.8).abs() <= 0.12,
            "18px heart outline stroke must be ~1.8px, got {}",
            outline.stroke.width
        );
    }
}
