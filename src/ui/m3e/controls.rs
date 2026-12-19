//! Material 3 Expressive (M3E) spring-driven UI primitives (Wave UI-1b).
//!
//! Pure tonal elevation, zero blur, zero hard gray borders, strictly `unorm_*` alpha,
//! and strict zero-idle settle (`needs_repaint == false` whenever settled/idle).

use std::f32::consts::{FRAC_PI_2, TAU};

use bong::config::M3eMotionPreset;
use egui::{
    Color32, CornerRadius, CursorIcon, FontId, LayerId, Order, Painter, Pos2, Rect, Response,
    Sense, Shape, Ui, Vec2, pos2, vec2,
};

use crate::ui::color::{mix_rgb, unorm_tint};
use crate::ui::m3e::color::M3ePalette;
use crate::ui::m3e::motion::{
    FAST_EFFECTS, FAST_SPATIAL, LOADING_MORPH, Spring1D, SpringSpec, eval_cubic_bezier,
};
use crate::ui::m3e::shapes::{M3eShapeKind, morph_shapes, paint_morphed_artwork, rotate_polygon};
use crate::ui::state::format_duration_ms;

/// Official 7-shape cycle for the M3E morphing buffer loader.
pub const LOADER_SHAPES: [M3eShapeKind; 7] = [
    M3eShapeKind::SoftBurst,
    M3eShapeKind::Cookie9,
    M3eShapeKind::Pentagon,
    M3eShapeKind::Pill,
    M3eShapeKind::Sunny,
    M3eShapeKind::Cookie4,
    M3eShapeKind::Oval,
];

const LOADER_SPIN_PERIOD_SECS: f64 = 4.666;
const LOADER_STEP_PERIOD_SECS: f64 = 2.600;
const LOADER_MORPH_PERIOD_SECS: f64 = 4.550;

const SEEKBAR_TRACK_HEIGHT: f32 = 7.0;
const SEEKBAR_HANDLE_GAP: f32 = 6.0;
const SEEKBAR_HANDLE_HEIGHT: f32 = 26.0;
const SEEKBAR_HANDLE_REST_W: f32 = 4.0;
const SEEKBAR_HANDLE_DRAG_W: f32 = 2.5;
const SEEKBAR_HIT_HEIGHT: f32 = 30.0;

#[inline]
fn corner_u8(radius: f32) -> CornerRadius {
    let clamped = if radius.is_finite() {
        radius.round().clamp(0.0, 255.0) as u8
    } else {
        0
    };
    CornerRadius::same(clamped)
}

/// Persistent spring state for `m3e_morph_play_button`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MorphPlayState {
    pub corner_spring: Spring1D,
    pub press_spring: Spring1D,
}

impl MorphPlayState {
    pub fn new(is_playing: bool, preset: M3eMotionPreset) -> Self {
        let initial = if is_playing { 1.0 } else { 0.0 };
        Self {
            corner_spring: Spring1D::new(initial, SpringSpec::from_preset(preset)),
            press_spring: Spring1D::new(0.0, FAST_SPATIAL),
        }
    }

    /// Advances both button springs and returns `true` only if another repaint is needed.
    pub fn step(
        &mut self,
        is_playing: bool,
        is_pressed: bool,
        preset: M3eMotionPreset,
        dt_secs: f32,
    ) -> bool {
        self.corner_spring.set_spec(SpringSpec::from_preset(preset));
        self.corner_spring.set_target(if is_playing { 1.0 } else { 0.0 });
        self.press_spring.set_target(if is_pressed { 1.0 } else { 0.0 });
        let a = self.corner_spring.step(dt_secs);
        let b = self.press_spring.step(dt_secs);
        a || b
    }
}

impl Default for MorphPlayState {
    fn default() -> Self {
        Self::new(false, M3eMotionPreset::Expressive)
    }
}

/// M3E Play/Pause button that spring-morphs from a Pill (paused) to a Squircle (playing).
///
/// Returns `(response, needs_repaint)` where `needs_repaint == false` once settled.
pub fn m3e_morph_play_button(
    ui: &mut Ui,
    is_playing: bool,
    size: Vec2,
    palette: &M3ePalette,
    motion: M3eMotionPreset,
    state: &mut MorphPlayState,
) -> (Response, bool) {
    let (rect, mut response) = ui.allocate_exact_size(size.max(Vec2::ZERO), Sense::click());
    response = response.on_hover_cursor(CursorIcon::PointingHand);

    let dt = ui.input(|i| i.stable_dt);
    let is_pressed = response.is_pointer_button_down_on();
    let needs_repaint = state.step(is_playing, is_pressed, motion, dt);

    if ui.is_rect_visible(rect) {
        let shrink = state.press_spring.value.clamp(-0.1, 1.15) * (rect.height().min(rect.width()) * 0.035);
        let draw_rect = rect.shrink(shrink);

        let pill_r = draw_rect.height() * 0.5;
        let squircle_r = (draw_rect.height() * 0.26).clamp(10.0, 16.0).min(pill_r);
        let t = state.corner_spring.value;
        let radius = (pill_r + (squircle_r - pill_r) * t).clamp(squircle_r * 0.8, pill_r);
        let rounding = corner_u8(radius);

        let painter = ui.painter();
        painter.rect_filled(draw_rect, rounding, palette.primary);

        let state_alpha = if is_pressed {
            0.12
        } else if response.hovered() {
            0.08
        } else {
            0.0
        };
        if state_alpha > 0.0 {
            painter.rect_filled(draw_rect, rounding, unorm_tint(palette.on_primary, state_alpha));
        }

        let icon_dim = draw_rect.height().min(draw_rect.width()) * 0.38;
        paint_play_pause_glyph(painter, draw_rect.center(), icon_dim, is_playing, palette.on_primary);
    }

    (response, needs_repaint)
}

fn paint_play_pause_glyph(
    painter: &Painter,
    center: Pos2,
    size: f32,
    is_playing: bool,
    color: Color32,
) {
    if size <= 1.0 {
        return;
    }
    if is_playing {
        let bar_w = (size * 0.27).max(2.0);
        let bar_h = size * 0.96;
        let gap = size * 0.22;
        let rounding = corner_u8(bar_w * 0.45);
        let left = Rect::from_center_size(
            pos2(center.x - (bar_w + gap) * 0.5, center.y),
            vec2(bar_w, bar_h),
        );
        let right = Rect::from_center_size(
            pos2(center.x + (bar_w + gap) * 0.5, center.y),
            vec2(bar_w, bar_h),
        );
        painter.rect_filled(left, rounding, color);
        painter.rect_filled(right, rounding, color);
    } else {
        // Optically centered play triangle (+6% horizontal offset).
        let half_h = size * 0.5;
        let half_w = size * 0.44;
        let ox = size * 0.06;
        let pts = vec![
            pos2(center.x - half_w + ox, center.y - half_h),
            pos2(center.x + half_w + ox, center.y),
            pos2(center.x - half_w + ox, center.y + half_h),
        ];
        painter.add(Shape::convex_polygon(pts, color, egui::Stroke::NONE));
    }
}

/// Persistent spring state for `m3e_squircle_icon_button`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SquircleToggleState {
    pub morph_spring: Spring1D,
}

impl SquircleToggleState {
    pub fn new(selected: bool, preset: M3eMotionPreset) -> Self {
        Self {
            morph_spring: Spring1D::new(
                if selected { 1.0 } else { 0.0 },
                SpringSpec::from_preset(preset),
            ),
        }
    }

    pub fn step(&mut self, selected: bool, preset: M3eMotionPreset, dt_secs: f32) -> bool {
        self.morph_spring.set_spec(SpringSpec::from_preset(preset));
        self.morph_spring.set_target(if selected { 1.0 } else { 0.0 });
        self.morph_spring.step(dt_secs)
    }
}

impl Default for SquircleToggleState {
    fn default() -> Self {
        Self::new(false, M3eMotionPreset::Expressive)
    }
}

/// Companion icon toggle button (Queue / Shuffle / Repeat) that morphs from a circle
/// (`height / 2`) at rest to a squircle (`12.0` px) in `secondary_container` when selected.
pub fn m3e_squircle_icon_button(
    ui: &mut Ui,
    selected: bool,
    size: Vec2,
    palette: &M3ePalette,
    motion: M3eMotionPreset,
    state: &mut SquircleToggleState,
    paint_icon: impl FnOnce(&Painter, Rect, Color32),
) -> (Response, bool) {
    let (rect, mut response) = ui.allocate_exact_size(size.max(Vec2::ZERO), Sense::click());
    response = response.on_hover_cursor(CursorIcon::PointingHand);

    let dt = ui.input(|i| i.stable_dt);
    let needs_repaint = state.step(selected, motion, dt);

    if ui.is_rect_visible(rect) {
        let t_raw = state.morph_spring.value;
        let t_col = t_raw.clamp(0.0, 1.0);
        let circle_r = rect.height() * 0.5;
        let squircle_r = 12.0_f32.min(circle_r);
        let radius = (circle_r + (squircle_r - circle_r) * t_raw).clamp(squircle_r * 0.8, circle_r);
        let rounding = corner_u8(radius);

        let bg = mix_rgb(palette.surface_container_high, palette.secondary_container, t_col);
        let fg = mix_rgb(
            palette.on_surface_variant,
            palette.on_secondary_container,
            t_col,
        );

        let painter = ui.painter();
        painter.rect_filled(rect, rounding, bg);

        let state_alpha = if response.is_pointer_button_down_on() {
            0.12
        } else if response.hovered() {
            0.08
        } else {
            0.0
        };
        if state_alpha > 0.0 {
            painter.rect_filled(rect, rounding, unorm_tint(fg, state_alpha));
        }

        paint_icon(painter, rect, fg);
    }

    (response, needs_repaint)
}

/// Persistent spring & drag state for `m3e_expressive_seekbar`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SeekbarSpringState {
    pub handle_width_spring: Spring1D,
    pub bubble_spring: Spring1D,
    pub drag_progress: Option<f32>,
    last_bubble_progress: f32,
}

impl SeekbarSpringState {
    pub fn new() -> Self {
        Self {
            handle_width_spring: Spring1D::new(SEEKBAR_HANDLE_REST_W, FAST_SPATIAL),
            bubble_spring: Spring1D::new(0.0, FAST_EFFECTS),
            drag_progress: None,
            last_bubble_progress: 0.0,
        }
    }

    pub fn step(&mut self, is_dragging: bool, show_bubble: bool, dt_secs: f32) -> bool {
        self.handle_width_spring.set_target(if is_dragging {
            SEEKBAR_HANDLE_DRAG_W
        } else {
            SEEKBAR_HANDLE_REST_W
        });
        self.bubble_spring.set_target(if show_bubble { 1.0 } else { 0.0 });
        let a = self.handle_width_spring.step(dt_secs);
        let b = self.bubble_spring.step(dt_secs);
        a || b
    }
}

impl Default for SeekbarSpringState {
    fn default() -> Self {
        Self::new()
    }
}

/// Result returned by `m3e_expressive_seekbar`.
pub struct SeekbarOutput {
    pub response: Response,
    pub seek_to: Option<f32>,
    pub needs_repaint: bool,
}

/// Maps pointer X coordinate onto `[0.0, 1.0]` along `[left, right]` without NaN.
#[inline]
pub fn map_seekbar_x_to_progress(x: f32, left: f32, right: f32) -> f32 {
    if !x.is_finite() || !left.is_finite() || !right.is_finite() || right <= left {
        return 0.0;
    }
    ((x - left) / (right - left)).clamp(0.0, 1.0)
}

/// Formats `progress * duration_secs` as `MM:SS` (or `H:MM:SS`), safely handling zero/non-finite duration.
pub fn format_seekbar_time(progress: f32, duration_secs: f32) -> String {
    if !progress.is_finite() || !duration_secs.is_finite() || duration_secs <= 0.0 {
        return format_duration_ms(0);
    }
    let clamped = progress.clamp(0.0, 1.0);
    let ms = (f64::from(clamped) * f64::from(duration_secs) * 1000.0)
        .round()
        .max(0.0) as u64;
    format_duration_ms(ms)
}

/// Thick Material 3 Expressive seekbar:
/// - `7.0` px active/inactive tracks with `6.0` px gaps flanking the handle
/// - `26.0` px vertical pill handle (`4.0` px resting -> `2.5` px dragging)
/// - Floating `MM:SS` (`inverse_surface` / `inverse_on_surface`) bubble only while hovered/dragged
pub fn m3e_expressive_seekbar(
    ui: &mut Ui,
    progress: f32,
    duration_secs: f32,
    palette: &M3ePalette,
    motion: M3eMotionPreset,
    state: &mut SeekbarSpringState,
) -> SeekbarOutput {
    let width = ui.available_width().max(48.0);
    let (rect, mut response) =
        ui.allocate_exact_size(vec2(width, SEEKBAR_HIT_HEIGHT), Sense::click_and_drag());
    response = response.on_hover_cursor(CursorIcon::PointingHand);

    let track_left = rect.left() + SEEKBAR_HANDLE_REST_W;
    let track_right = (rect.right() - SEEKBAR_HANDLE_REST_W).max(track_left);
    let center_y = rect.center().y;

    let base_progress = if progress.is_finite() {
        progress.clamp(0.0, 1.0)
    } else {
        0.0
    };

    let pointer_x = response
        .interact_pointer_pos()
        .or_else(|| ui.input(|i| i.pointer.hover_pos()))
        .map(|p| p.x);

    let mut seek_to = None;
    let is_dragging = response.dragged();

    if is_dragging {
        if let Some(px) = pointer_x {
            let p = map_seekbar_x_to_progress(px, track_left, track_right);
            state.drag_progress = Some(p);
            seek_to = Some(p);
        }
    } else if response.drag_stopped() {
        if let Some(p) = state
            .drag_progress
            .take()
            .or_else(|| pointer_x.map(|px| map_seekbar_x_to_progress(px, track_left, track_right)))
        {
            seek_to = Some(p);
        }
    } else {
        state.drag_progress = None;
        if response.clicked() {
            if let Some(px) = pointer_x {
                seek_to = Some(map_seekbar_x_to_progress(px, track_left, track_right));
            }
        }
    }

    let display_progress = state.drag_progress.or(seek_to).unwrap_or(base_progress);
    let hovered = response.hovered();
    let show_bubble = hovered || is_dragging;

    let handle_spec = match motion {
        M3eMotionPreset::Fluid => SpringSpec::from_preset(M3eMotionPreset::Fluid),
        M3eMotionPreset::Expressive | M3eMotionPreset::Standard => FAST_SPATIAL,
    };
    state.handle_width_spring.set_spec(handle_spec);

    let dt = ui.input(|i| i.stable_dt);
    let needs_repaint = state.step(is_dragging, show_bubble, dt);

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let span = track_right - track_left;
        let handle_x = track_left + display_progress * span;
        let handle_w = state.handle_width_spring.value.clamp(2.0, 4.5);
        let half_handle = handle_w * 0.5;
        let track_r = corner_u8(SEEKBAR_TRACK_HEIGHT * 0.5);

        let active_right = handle_x - half_handle - SEEKBAR_HANDLE_GAP;
        if active_right > track_left + 0.5 {
            let active_rect = Rect::from_min_max(
                pos2(track_left, center_y - SEEKBAR_TRACK_HEIGHT * 0.5),
                pos2(active_right, center_y + SEEKBAR_TRACK_HEIGHT * 0.5),
            );
            painter.rect_filled(active_rect, track_r, palette.primary);
        }

        let inactive_left = handle_x + half_handle + SEEKBAR_HANDLE_GAP;
        if track_right > inactive_left + 0.5 {
            let inactive_rect = Rect::from_min_max(
                pos2(inactive_left, center_y - SEEKBAR_TRACK_HEIGHT * 0.5),
                pos2(track_right, center_y + SEEKBAR_TRACK_HEIGHT * 0.5),
            );
            painter.rect_filled(inactive_rect, track_r, palette.surface_container_highest);
        }

        let handle_rect = Rect::from_center_size(
            pos2(handle_x, center_y),
            vec2(handle_w, SEEKBAR_HANDLE_HEIGHT),
        );
        painter.rect_filled(handle_rect, corner_u8(handle_w * 0.5), palette.primary);

        let bubble_alpha = state.bubble_spring.value.clamp(0.0, 1.0);
        if show_bubble || bubble_alpha > 0.02 {
            if is_dragging {
                state.last_bubble_progress = display_progress;
            } else if let Some(px) = pointer_x.filter(|_| hovered) {
                state.last_bubble_progress = map_seekbar_x_to_progress(px, track_left, track_right);
            }
            let bubble_progress = state.last_bubble_progress;
            let bubble_x = track_left + bubble_progress * span;
            let label = format_seekbar_time(bubble_progress, duration_secs);

            let tip_layer = LayerId::new(Order::Tooltip, response.id.with("time_bubble"));
            let tip_painter = ui.ctx().layer_painter(tip_layer);
            let fg = if bubble_alpha >= 0.99 {
                palette.inverse_on_surface
            } else {
                unorm_tint(palette.inverse_on_surface, bubble_alpha)
            };
            let bg = if bubble_alpha >= 0.99 {
                palette.inverse_surface
            } else {
                unorm_tint(palette.inverse_surface, bubble_alpha)
            };
            let galley = tip_painter.layout_no_wrap(label, FontId::monospace(11.5), fg);
            let pill_size = galley.size() + vec2(14.0, 6.0);
            let half_pw = pill_size.x * 0.5;
            let clamped_cx = bubble_x.clamp(
                (rect.left() + half_pw).min(rect.center().x),
                (rect.right() - half_pw).max(rect.center().x),
            );
            let lift = 2.0 * (1.0 - bubble_alpha);
            let pill_center = pos2(
                clamped_cx,
                center_y - SEEKBAR_HANDLE_HEIGHT * 0.5 - pill_size.y * 0.5 - 6.0 + lift,
            );
            let pill_rect = Rect::from_center_size(pill_center, pill_size);
            tip_painter.rect_filled(pill_rect, corner_u8(pill_size.y * 0.5), bg);
            tip_painter.galley(pill_rect.center() - galley.size() * 0.5, galley, fg);
        }
    }

    SeekbarOutput {
        response,
        seek_to,
        needs_repaint,
    }
}

/// Evaluates the underdamped `LOADING_MORPH` (`k = 200, zeta = 0.60`) unit step response
/// over one `650 ms` morph beat (`u in [0, 1]`), normalized to exact `0.0 -> 1.0` endpoints
/// with ~9.5% expressive overshoot.
fn loading_morph_ease(u: f32) -> f32 {
    let u = u.clamp(0.0, 1.0);
    if u <= 0.0 {
        return 0.0;
    }
    if u >= 1.0 {
        return 1.0;
    }
    let beat_secs = (LOADER_MORPH_PERIOD_SECS / LOADER_SHAPES.len() as f64) as f32;
    let omega_n = LOADING_MORPH.stiffness.sqrt();
    let zeta = LOADING_MORPH.damping_ratio;
    let omega_d = omega_n * (1.0 - zeta * zeta).sqrt();
    let eval_raw = |t: f32| {
        let env = (-zeta * omega_n * t).exp();
        let ratio = zeta / (1.0 - zeta * zeta).sqrt();
        1.0 - env * ((omega_d * t).cos() + ratio * (omega_d * t).sin())
    };
    let end = eval_raw(beat_secs).max(1e-4);
    (eval_raw(u * beat_secs) / end).clamp(-0.15, 1.15)
}

/// Official 7-shape Material 3 Expressive morphing buffer loader:
/// `SoftBurst -> Cookie9 -> Pentagon -> Pill -> Sunny -> Cookie4 -> Oval`.
///
/// 3-layer motion: continuous spin (`4666 ms`), stepped `+90 deg` rotation (`2600 ms` with
/// `cubic-bezier(0.24, 0.0, 0.68, 0.91)`), and 7-shape morph (`4550 ms`).
///
/// **Strict Buffer-Only Gate:** When `is_buffering == false`, draws nothing and returns `false`.
pub fn m3e_buffer_loader(
    painter: &Painter,
    center: Pos2,
    diameter: f32,
    is_buffering: bool,
    elapsed_secs: f64,
    palette: &M3ePalette,
) -> bool {
    if !is_buffering || !diameter.is_finite() || diameter <= 0.0 {
        return false;
    }

    let t = if elapsed_secs.is_finite() && elapsed_secs >= 0.0 {
        elapsed_secs
    } else {
        0.0
    };

    let spin_rad = ((t.rem_euclid(LOADER_SPIN_PERIOD_SECS) / LOADER_SPIN_PERIOD_SECS) as f32) * TAU;

    let quarter_period = LOADER_STEP_PERIOD_SECS * 0.25;
    let step_cycle = t.rem_euclid(LOADER_STEP_PERIOD_SECS) / quarter_period;
    let step_idx = (step_cycle.floor() as u32) % 4;
    let step_frac = step_cycle.fract() as f32;
    let stepped_rad =
        (step_idx as f32 + eval_cubic_bezier(0.24, 0.0, 0.68, 0.91, step_frac)) * FRAC_PI_2;

    let morph_pos = (t.rem_euclid(LOADER_MORPH_PERIOD_SECS) / LOADER_MORPH_PERIOD_SECS)
        * (LOADER_SHAPES.len() as f64);
    let from_idx = (morph_pos.floor() as usize) % LOADER_SHAPES.len();
    let to_idx = (from_idx + 1) % LOADER_SHAPES.len();
    let morph_t = loading_morph_ease(morph_pos.fract() as f32);

    let morphed = morph_shapes(
        LOADER_SHAPES[from_idx].polygon(),
        LOADER_SHAPES[to_idx].polygon(),
        morph_t,
    );
    let rotated = rotate_polygon(&morphed, spin_rad + stepped_rad);

    let rect = Rect::from_center_size(center, Vec2::splat(diameter));
    paint_morphed_artwork(painter, rect, &rotated, None, palette.primary, Color32::WHITE);
    true
}

/// Paints a compact M3E tonal shape frame (`Pill`, `Squircle`, `Cookie7`, etc.)
/// in `secondary_container` for active navigation items.
pub fn paint_nav_active_shape(
    painter: &Painter,
    rect: Rect,
    shape: M3eShapeKind,
    palette: &M3ePalette,
) {
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    if shape == M3eShapeKind::Pill {
        painter.rect_filled(rect, corner_u8(rect.height() * 0.5), palette.secondary_container);
    } else {
        paint_morphed_artwork(
            painter,
            rect,
            shape.polygon(),
            None,
            palette.secondary_container,
            Color32::WHITE,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Id;
    use crate::ui::m3e::color::{DEFAULT_M3E_SEED, M3eColorScheme, M3eContrast, generate_palette};

    fn test_palette() -> M3ePalette {
        generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        )
    }

    #[test]
    fn buffer_loader_strict_gate_draws_nothing_and_returns_false_when_idle() {
        let ctx = egui::Context::default();
        let palette = test_palette();
        let mut idle_repaint = true;
        let mut active_repaint = false;

        let idle_out = ctx.run(egui::RawInput::default(), |ctx| {
            let painter = ctx.layer_painter(LayerId::new(Order::Middle, Id::new("idle_loader")));
            idle_repaint = m3e_buffer_loader(
                &painter,
                pos2(50.0, 50.0),
                32.0,
                false,
                1.25,
                &palette,
            );
        });
        assert!(!idle_repaint);
        assert!(
            idle_out.shapes.is_empty(),
            "idle buffer loader must emit zero shapes"
        );

        let active_out = ctx.run(egui::RawInput::default(), |ctx| {
            let painter = ctx.layer_painter(LayerId::new(Order::Middle, Id::new("active_loader")));
            active_repaint = m3e_buffer_loader(
                &painter,
                pos2(50.0, 50.0),
                32.0,
                true,
                1.25,
                &palette,
            );
        });
        assert!(active_repaint);
        assert!(
            active_out
                .shapes
                .iter()
                .any(|cs| matches!(cs.shape, Shape::Mesh(_))),
            "active buffer loader must draw morphed polygon mesh"
        );
    }

    #[test]
    fn morph_play_and_squircle_toggle_settle_to_zero_repaint() {
        for preset in M3eMotionPreset::ALL {
            let mut play = MorphPlayState::new(false, preset);
            let mut settled = false;
            for _ in 0..180 {
                if !play.step(true, false, preset, 1.0 / 60.0) {
                    settled = true;
                    break;
                }
            }
            assert!(settled, "MorphPlayState failed to settle for {preset:?}");
            assert!(!play.step(true, false, preset, 1.0 / 60.0));

            let mut toggle = SquircleToggleState::new(false, preset);
            let mut toggle_settled = false;
            for _ in 0..180 {
                if !toggle.step(true, preset, 1.0 / 60.0) {
                    toggle_settled = true;
                    break;
                }
            }
            assert!(toggle_settled, "SquircleToggleState failed to settle for {preset:?}");
            assert!(!toggle.step(true, preset, 1.0 / 60.0));
        }

        // Headless egui pass confirms zero repaint when already settled.
        let ctx = egui::Context::default();
        let palette = test_palette();
        let mut play = MorphPlayState::new(true, M3eMotionPreset::Expressive);
        let mut toggle = SquircleToggleState::new(true, M3eMotionPreset::Expressive);
        let mut play_repaint = true;
        let mut toggle_repaint = true;
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let (_, pr) = m3e_morph_play_button(
                    ui,
                    true,
                    vec2(72.0, 48.0),
                    &palette,
                    M3eMotionPreset::Expressive,
                    &mut play,
                );
                play_repaint = pr;
                let (_, tr) = m3e_squircle_icon_button(
                    ui,
                    true,
                    vec2(44.0, 44.0),
                    &palette,
                    M3eMotionPreset::Expressive,
                    &mut toggle,
                    |p, r, c| {
                        p.circle_filled(r.center(), 6.0, c);
                    },
                );
                toggle_repaint = tr;
            });
        });
        assert!(!play_repaint);
        assert!(!toggle_repaint);
    }

    #[test]
    fn seekbar_clamps_progress_and_handles_zero_duration_without_nan() {
        assert_eq!(map_seekbar_x_to_progress(-50.0, 10.0, 210.0), 0.0);
        assert_eq!(map_seekbar_x_to_progress(110.0, 10.0, 210.0), 0.5);
        assert_eq!(map_seekbar_x_to_progress(999.0, 10.0, 210.0), 1.0);
        assert_eq!(map_seekbar_x_to_progress(50.0, 100.0, 100.0), 0.0);
        assert_eq!(map_seekbar_x_to_progress(f32::NAN, 10.0, 210.0), 0.0);

        assert_eq!(format_seekbar_time(0.5, 0.0), "00:00");
        assert_eq!(format_seekbar_time(0.5, -10.0), "00:00");
        assert_eq!(format_seekbar_time(f32::NAN, 180.0), "00:00");
        assert_eq!(format_seekbar_time(0.5, f32::INFINITY), "00:00");
        assert_eq!(format_seekbar_time(0.5, 180.0), "01:30");
        assert_eq!(format_seekbar_time(1.5, 180.0), "03:00");

        let ctx = egui::Context::default();
        let palette = test_palette();
        let mut state = SeekbarSpringState::new();
        let mut needs_repaint = true;
        let mut seek_to = Some(0.5);
        let mut seek_rect = Rect::NOTHING;

        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let out = m3e_expressive_seekbar(
                    ui,
                    0.35,
                    0.0,
                    &palette,
                    M3eMotionPreset::Expressive,
                    &mut state,
                );
                needs_repaint = out.needs_repaint;
                seek_to = out.seek_to;
                seek_rect = out.response.rect;
            });
        });
        assert!(!needs_repaint, "idle seekbar must not request repaints");
        assert!(seek_to.is_none());
        assert!(seek_rect.height() >= SEEKBAR_HANDLE_HEIGHT);

        // Simulate a click at the horizontal midpoint of the seekbar.
        let click_pos = seek_rect.center();
        for pressed in [true, false] {
            let mut input = egui::RawInput::default();
            input.events.push(egui::Event::PointerMoved(click_pos));
            input.events.push(egui::Event::PointerButton {
                pos: click_pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let out = m3e_expressive_seekbar(
                        ui,
                        0.0,
                        180.0,
                        &palette,
                        M3eMotionPreset::Expressive,
                        &mut state,
                    );
                    if out.seek_to.is_some() {
                        seek_to = out.seek_to;
                    }
                });
            });
        }
        let landed = seek_to.expect("click on seekbar must emit seek_to");
        assert!((landed - 0.5).abs() < 0.05, "expected ~0.5 seek, got {landed}");
    }

    #[test]
    fn nav_active_shape_renders_pill_and_expressive_badges() {
        let ctx = egui::Context::default();
        let palette = test_palette();
        let out = ctx.run(egui::RawInput::default(), |ctx| {
            let painter = ctx.layer_painter(LayerId::new(Order::Middle, Id::new("nav_badge")));
            paint_nav_active_shape(
                &painter,
                Rect::from_min_size(pos2(0.0, 0.0), vec2(56.0, 32.0)),
                M3eShapeKind::Pill,
                &palette,
            );
            paint_nav_active_shape(
                &painter,
                Rect::from_min_size(pos2(0.0, 40.0), vec2(40.0, 40.0)),
                M3eShapeKind::Cookie7,
                &palette,
            );
        });
        assert!(out.shapes.len() >= 2);
    }
}
