//! Material 3 Expressive (M3E) spring-driven UI primitives (Wave UI-1d).
//!
//! Pure tonal elevation, zero blur, zero hard gray borders, strictly `unorm_*` alpha,
//! and strict zero-idle settle (`needs_repaint == false` whenever settled/idle).

use std::f32::consts::{FRAC_PI_2, TAU};
use std::sync::OnceLock;

use bong::config::M3eMotionPreset;
use egui::epaint::{Vertex, WHITE_UV};
use egui::{
    Color32, CornerRadius, CursorIcon, FontFamily, FontId, Mesh, Painter, Pos2, Rect, Response,
    Sense, Shape, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};

use crate::ui::classic::vector::{IconKey, paint_icon};
use crate::ui::color::{mix_rgb, unorm_tint};
use crate::ui::fonts::m3e_mono_bold;
use crate::ui::m3e::color::M3ePalette;
use crate::ui::m3e::layers::M3eLayer;
use crate::ui::m3e::motion::{
    DEFAULT_EFFECTS, FAST_EFFECTS, FAST_SPATIAL, LOADING_MORPH, Spring1D, SpringSpec,
    eval_cubic_bezier,
};
use crate::ui::m3e::shapes::{
    CornerRounding, M3eShapeKind, RoundedPolygon, morph_shapes, paint_morphed_artwork,
    rotate_polygon,
};
use crate::ui::state::format_duration_ms;
use super::shell::{font_body, font_medium};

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

const SEEKBAR_TRACK_HEIGHT: f32 = 4.5;
const SEEKBAR_HANDLE_GAP: f32 = 6.0;
const SEEKBAR_HANDLE_HEIGHT: f32 = 26.0;
const SEEKBAR_HANDLE_REST_W: f32 = 4.0;
const SEEKBAR_HANDLE_DRAG_W: f32 = 2.0;
const SEEKBAR_HIT_HEIGHT: f32 = 30.0;
const WAVY_AMPLITUDE_PX: f32 = 3.0;
const WAVY_WAVELENGTH_PX: f32 = 40.0;
const LOADER_INNER_RATIO: f32 = 38.0 / 48.0;

#[inline]
pub fn corner_u8_val(radius: f32) -> u8 {
    if radius.is_finite() {
        radius.round().clamp(0.0, 255.0) as u8
    } else {
        0
    }
}

#[inline]
pub fn corner_u8(radius: f32) -> CornerRadius {
    CornerRadius::same(corner_u8_val(radius))
}

/// Computes concentric inner corner radius `max(0.0, outer - padding)` for nested M3E surfaces.
#[inline]
pub fn concentric_radius(outer: f32, padding: f32) -> f32 {
    if !outer.is_finite() || !padding.is_finite() {
        return 0.0;
    }
    (outer - padding).max(0.0)
}

/// Computes concentric `CornerRadius` from an outer radius and inner padding.
#[inline]
pub fn concentric_corner_radius(outer: f32, padding: f32) -> CornerRadius {
    corner_u8(concentric_radius(outer, padding))
}

/// Optical horizontal clearance for text inset from a rounded card edge.
#[inline]
pub fn optical_safe_pad_x(card_radius_px: f32) -> f32 {
    let radius = if card_radius_px.is_finite() {
        card_radius_px
    } else {
        bong::config::M3E_CARD_RADIUS_DEFAULT
    };
    (radius * 0.68).max(18.0)
}

/// Optical vertical clearance for text inset from a rounded card edge.
#[inline]
pub fn optical_safe_pad_y(card_radius_px: f32) -> f32 {
    (card_radius_px * 0.45).max(10.0)
}

/// Concentric tile corner radius (`(outer_r - pad).max(8.0)`) for nested M3E sub-tiles.
#[inline]
pub fn concentric_tile_corner_radius(outer_r: f32, padding: f32) -> CornerRadius {
    corner_u8((outer_r - padding).max(8.0))
}

/// M3E `-11.5%` optical baseline downward `y` adjustment for inline icons beside text.
#[inline]
pub const fn icon_baseline_offset_y(font_size: f32) -> f32 {
    font_size * 0.115
}

#[inline]
pub(super) fn font_mono_bold(ctx: &egui::Context, size: f32) -> FontId {
    let has_bold = ctx.fonts(|f| {
        f.families()
            .iter()
            .any(|fam| *fam == FontFamily::Name("m3e_mono_bold".into()))
    });
    if has_bold {
        m3e_mono_bold(size)
    } else {
        FontId::new(size, FontFamily::Proportional)
    }
}

/// M3E v4.0 state-layer opacity (`16%` dragged, `10%` pressed or focused, `8%` hovered).
#[inline]
pub(super) fn m3e_state_layer_alpha(resp: &Response) -> f32 {
    if resp.dragged() {
        0.16
    } else if resp.is_pointer_button_down_on() || resp.has_focus() {
        0.10
    } else if resp.hovered() {
        0.08
    } else {
        0.0
    }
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

/// M3E Play/Pause button that morphs from a pill (`paused`) to a squircle (`playing`)
/// for `CleanDocked` bars (`0.26 * dim` squircle), or stays full pill/circle (`FloatingPill` /
/// `ExpressiveDock`) via `m3e_pill_play_button`.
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
    paint_play_button_impl(ui, is_playing, size, palette, motion, state, true)
}

/// Pill/Circle-only Play/Pause button for `FloatingPill` and Split Expressive Island playbars
/// (enforces M3E FloatingToolbar rule: zero square filled buttons inside floating pill bars).
pub fn m3e_pill_play_button(
    ui: &mut Ui,
    is_playing: bool,
    size: Vec2,
    palette: &M3ePalette,
    motion: M3eMotionPreset,
    state: &mut MorphPlayState,
) -> (Response, bool) {
    paint_play_button_impl(ui, is_playing, size, palette, motion, state, false)
}

fn paint_play_button_impl(
    ui: &mut Ui,
    is_playing: bool,
    size: Vec2,
    palette: &M3ePalette,
    motion: M3eMotionPreset,
    state: &mut MorphPlayState,
    allow_squircle_morph: bool,
) -> (Response, bool) {
    let (rect, mut response) = ui.allocate_exact_size(size.max(Vec2::ZERO), Sense::click());
    response = response.on_hover_cursor(CursorIcon::PointingHand);

    let dt = super::motion::frame_animation_dt(ui.ctx());
    let is_pressed = response.is_pointer_button_down_on();
    let needs_repaint = state.step(is_playing, is_pressed, motion, dt);

    if ui.is_rect_visible(rect) {
        let shrink = state.press_spring.value.clamp(-0.1, 1.15) * (rect.height().min(rect.width()) * 0.035);
        let draw_rect = rect.shrink(shrink);

        let pill_r = draw_rect.height() * 0.5;
        let radius = if allow_squircle_morph {
            let squircle_r = (draw_rect.height() * 0.26).clamp(10.0, 16.0).min(pill_r);
            let t = state.corner_spring.value;
            (pill_r + (squircle_r - pill_r) * t).clamp(squircle_r * 0.8, pill_r)
        } else {
            pill_r
        };
        let rounding = corner_u8(radius);

        let painter = ui.painter();
        painter.rect_filled(
            draw_rect,
            rounding,
            mix_rgb(
                palette.primary,
                palette.on_primary,
                m3e_state_layer_alpha(&response),
            ),
        );

        let icon_dim = (draw_rect.height().min(draw_rect.width()) * 0.455).clamp(14.0, 28.0);
        paint_play_pause_glyph(painter, draw_rect.center(), icon_dim, is_playing, palette.on_primary);
    }

    (response, needs_repaint)
}

fn cached_rounded_play_triangle() -> &'static [[f32; 2]] {
    static PLAY_TRI: OnceLock<Vec<[f32; 2]>> = OnceLock::new();
    PLAY_TRI.get_or_init(|| {
        let poly = RoundedPolygon::from_vertices(
            &[[-0.38, -0.50], [0.50, 0.0], [-0.38, 0.50]],
            &[CornerRounding::new(0.14, 0.55); 3],
        );
        poly.sample_dense(10)
    })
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
        // Optically centered smooth rounded-corner play glyph with 0.9px AA feather ring.
        let unit = cached_rounded_play_triangle();
        let n = unit.len();
        if n < 3 {
            return;
        }
        let mut mesh = Mesh::default();
        mesh.vertices.reserve(2 * n + 1);
        mesh.indices.reserve(3 * n * 3);
        let mut inner = Vec::with_capacity(n);
        for &[px, py] in unit {
            let p = pos2(center.x + px * size, center.y + py * size);
            inner.push(p);
            mesh.vertices.push(Vertex { pos: p, uv: WHITE_UV, color });
        }
        for i in 0..n {
            let p_prev = inner[(i + n - 1) % n];
            let p_curr = inner[i];
            let p_next = inner[(i + 1) % n];
            let e0 = p_curr - p_prev;
            let e1 = p_next - p_curr;
            let n0 = if e0.length() > 1e-6 { vec2(e0.y, -e0.x).normalized() } else { Vec2::ZERO };
            let n1 = if e1.length() > 1e-6 { vec2(e1.y, -e1.x).normalized() } else { Vec2::ZERO };
            let mut out_n = n0 + n1;
            if out_n.length() > 1e-6 {
                out_n = out_n.normalized();
            } else {
                out_n = (p_curr - center).normalized();
            }
            mesh.vertices.push(Vertex {
                pos: p_curr + out_n * 0.9,
                uv: WHITE_UV,
                color: Color32::TRANSPARENT,
            });
        }
        let center_idx = (2 * n) as u32;
        mesh.vertices.push(Vertex { pos: center, uv: WHITE_UV, color });
        let n_u = n as u32;
        for i in 0..n_u {
            let next = (i + 1) % n_u;
            let oc = n_u + i;
            let on = n_u + next;
            mesh.indices.extend_from_slice(&[center_idx, i, next]);
            mesh.indices.extend_from_slice(&[i, oc, on, i, on, next]);
        }
        painter.add(Shape::mesh(mesh));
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

    let dt = super::motion::frame_animation_dt(ui.ctx());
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
        painter.rect_filled(
            rect,
            rounding,
            mix_rgb(bg, fg, m3e_state_layer_alpha(&response)),
        );

        paint_icon(painter, rect, fg);
    }

    (response, needs_repaint)
}

pub(super) const CONNECTED_ACTION_GAP: f32 = 2.0;

pub(super) fn paint_connected_track_action(
    ui: &Ui,
    response: &Response,
    palette: &M3ePalette,
    icon: IconKey,
    icon_size: f32,
    paired: bool,
    active: bool,
) {
    let rect = response.rect;
    let t = ui
        .ctx()
        .animate_bool_with_time(response.id.with("connected"), active, 0.12);
    let full = rect.height() * 0.5;
    let outer = corner_u8_val(full);
    let inner = if paired {
        corner_u8_val(6.0 + (full - 6.0) * t)
    } else {
        outer
    };
    let radius = if icon == IconKey::MoreHoriz {
        CornerRadius {
            nw: inner,
            sw: inner,
            ne: outer,
            se: outer,
        }
    } else {
        CornerRadius {
            nw: outer,
            sw: outer,
            ne: inner,
            se: inner,
        }
    };
    let bg = mix_rgb(
        palette.surface_container_high,
        palette.secondary_container,
        t,
    );
    let fg = mix_rgb(
        palette.on_surface_variant,
        palette.on_secondary_container,
        t,
    );
    ui.painter().rect_filled(
        rect,
        radius,
        mix_rgb(bg, fg, m3e_state_layer_alpha(response)),
    );
    paint_icon(ui.painter(), icon, rect.center(), icon_size, fg);
}

/// Persistent spring & drag state for `m3e_expressive_seekbar`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SeekbarSpringState {
    pub handle_width_spring: Spring1D,
    pub bubble_spring: Spring1D,
    pub wave_amp_spring: Spring1D,
    pub wave_phase: f32,
    pub drag_progress: Option<f32>,
    pub bubble_below: bool,
    last_bubble_progress: f32,
}

impl SeekbarSpringState {
    pub fn new() -> Self {
        Self {
            handle_width_spring: Spring1D::new(SEEKBAR_HANDLE_REST_W, FAST_SPATIAL),
            bubble_spring: Spring1D::new(0.0, FAST_EFFECTS),
            wave_amp_spring: Spring1D::new(0.0, SpringSpec::new(220.0, 0.92)),
            wave_phase: 0.0,
            drag_progress: None,
            bubble_below: false,
            last_bubble_progress: 0.0,
        }
    }

    /// Advances handle, bubble, and wave amplitude springs; advances `wave_phase` while active.
    ///
    /// Steady wave phase glide during playback is paced externally at 30 FPS by the shell/app,
    /// so `needs_repaint` settles to `false` whenever paused & settled.
    pub fn step(
        &mut self,
        is_dragging: bool,
        show_bubble: bool,
        wave_active: bool,
        dt_secs: f32,
    ) -> bool {
        self.handle_width_spring.set_target(if is_dragging {
            SEEKBAR_HANDLE_DRAG_W
        } else {
            SEEKBAR_HANDLE_REST_W
        });
        self.bubble_spring.set_target(if show_bubble { 1.0 } else { 0.0 });
        self.wave_amp_spring.set_target(if wave_active { 1.0 } else { 0.0 });

        let handle = self.handle_width_spring.step(dt_secs);
        let bubble = self.bubble_spring.step(dt_secs);
        let wave_amp = self.wave_amp_spring.step(dt_secs);

        if self.wave_amp_spring.value > 0.005 && dt_secs.is_finite() && dt_secs > 0.0 {
            self.wave_phase = (self.wave_phase
                + dt_secs.clamp(0.0, 0.05) * 4.2 * self.wave_amp_spring.value.clamp(0.0, 1.0))
                .rem_euclid(TAU);
        }

        handle || bubble || wave_amp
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

/// Smooth M3E v4.0 wavy progress edge amplitude envelope:
/// ramps smoothly from `0.0 -> 1.0` over `0.0..0.1`, holds `1.0` for `0.1..=0.95`,
/// and flattens smoothly from `1.0 -> 0.0` over `0.95..1.0` (`.empty`/`.complete` = `0.0`).
#[inline]
pub fn wavy_progress_edge_envelope(progress: f32) -> f32 {
    if !progress.is_finite() || progress <= 0.0 || progress >= 1.0 {
        return 0.0;
    }
    let smooth = |u: f32| {
        let t = u.clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    if progress < 0.1 {
        smooth(progress / 0.1)
    } else if progress > 0.95 {
        smooth((1.0 - progress) / 0.05)
    } else {
        1.0
    }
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

fn seekbar_bubble_rect(
    screen: Rect,
    handle: Rect,
    size: Vec2,
    above_boundary: Option<f32>,
    below: bool,
    lift: f32,
) -> Option<Rect> {
    if screen.width() < size.x || screen.height() < size.y {
        return None;
    }
    let x = (handle.center().x - size.x * 0.5).clamp(screen.left(), screen.right() - size.x);
    let above = handle.top().min(above_boundary.unwrap_or(handle.top())) - size.y - 6.0 + lift;
    let below_y = handle.bottom() + 4.0 - lift;
    let candidates = if below {
        [below_y, above]
    } else {
        [above, below_y]
    };
    candidates.into_iter().find_map(|y| {
        let rect = Rect::from_min_size(pos2(x, y), size);
        screen.contains_rect(rect).then_some(rect)
    })
}

/// Thick Material 3 Expressive seekbar:
/// - `7.0` px active/inactive tracks (animated sine wave while playing) with `6.0` px gaps flanking the handle
/// - `26.0` px vertical pill handle (`4.0` px resting -> `2.5` px dragging)
/// - Floating `MM:SS` (`inverse_surface` / `inverse_on_surface`) bubble only while hovered/dragged
pub fn m3e_expressive_seekbar(
    ui: &mut Ui,
    progress: f32,
    duration_secs: f32,
    is_playing: bool,
    palette: &M3ePalette,
    motion: M3eMotionPreset,
    state: &mut SeekbarSpringState,
) -> SeekbarOutput {
    m3e_expressive_seekbar_with_height(
        ui,
        progress,
        duration_secs,
        is_playing,
        palette,
        motion,
        SEEKBAR_HIT_HEIGHT,
        None,
        state,
    )
}

#[allow(clippy::too_many_arguments)]
fn m3e_expressive_seekbar_with_height(
    ui: &mut Ui,
    progress: f32,
    duration_secs: f32,
    is_playing: bool,
    palette: &M3ePalette,
    motion: M3eMotionPreset,
    hit_height: f32,
    above_boundary: Option<f32>,
    state: &mut SeekbarSpringState,
) -> SeekbarOutput {
    let hit_h = hit_height.clamp(18.0, 40.0);
    let handle_h = SEEKBAR_HANDLE_HEIGHT.min((hit_h - 2.0).max(16.0));
    let width = ui.available_width().max(48.0);
    let (rect, mut response) =
        ui.allocate_exact_size(vec2(width, hit_h), Sense::click_and_drag());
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
    let edge_env = wavy_progress_edge_envelope(display_progress);
    let wave_active = is_playing && edge_env > 0.01;

    let handle_spec = match motion {
        M3eMotionPreset::Fluid => SpringSpec::from_preset(M3eMotionPreset::Fluid),
        M3eMotionPreset::Expressive | M3eMotionPreset::Standard => FAST_SPATIAL,
    };
    state.handle_width_spring.set_spec(handle_spec);

    let dt = super::motion::frame_animation_dt(ui.ctx());
    let needs_repaint = state.step(is_dragging, show_bubble, wave_active, dt);

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let span = track_right - track_left;
        let handle_x = track_left + display_progress * span;
        let handle_w = state.handle_width_spring.value.clamp(SEEKBAR_HANDLE_DRAG_W, 4.5);
        let half_handle = handle_w * 0.5;
        let track_r = corner_u8(SEEKBAR_TRACK_HEIGHT * 0.5);

        let active_right = handle_x - half_handle - SEEKBAR_HANDLE_GAP;
        let active_w = active_right - track_left;
        let amp = state.wave_amp_spring.value.clamp(0.0, 1.0) * edge_env;
        if display_progress > 0.001 && active_w > 0.5 {
            const TAPER_PX: f32 = 6.0;
            let steps = if amp > 0.004 && active_w > 10.0 {
                ((active_w / 4.5).ceil() as usize).clamp(10, 128)
            } else {
                1
            };
            let wave_amp = WAVY_AMPLITUDE_PX * amp;
            let mut pts = Vec::with_capacity(steps + 1);
            for i in 0..=steps {
                let frac = i as f32 / steps as f32;
                let x = track_left + frac * active_w;
                let edge_dist = (x - track_left).min(active_right - x);
                let t = (edge_dist / TAPER_PX).clamp(0.0, 1.0);
                let taper = t * t * (3.0 - 2.0 * t);
                let phase = ((x - track_left) * (TAU / WAVY_WAVELENGTH_PX)) - state.wave_phase;
                let y = center_y + phase.sin() * wave_amp * taper;
                pts.push(pos2(x, y));
            }
            painter.add(Shape::line(pts, Stroke::new(SEEKBAR_TRACK_HEIGHT, palette.primary)));
            let cap_r = SEEKBAR_TRACK_HEIGHT * 0.5;
            painter.circle_filled(pos2(track_left, center_y), cap_r, palette.primary);
            painter.circle_filled(pos2(active_right, center_y), cap_r, palette.primary);
        }

        let inactive_left = handle_x + half_handle + SEEKBAR_HANDLE_GAP;
        if display_progress < 0.999 && track_right > inactive_left + 0.5 {
            let inactive_rect = Rect::from_min_max(
                pos2(inactive_left, center_y - SEEKBAR_TRACK_HEIGHT * 0.5),
                pos2(track_right, center_y + SEEKBAR_TRACK_HEIGHT * 0.5),
            );
            painter.rect_filled(inactive_rect, track_r, palette.surface_container_highest);
            // M3E 4px stop indicator dot at trailing end of inactive track.
            if display_progress < 0.98 && inactive_rect.width() >= 8.0 {
                painter.circle_filled(
                    pos2((track_right - 4.0).max(inactive_left + 2.0), center_y),
                    2.0,
                    palette.primary,
                );
            }
        }

        let handle_rect = Rect::from_center_size(
            pos2(handle_x, center_y),
            vec2(handle_w, handle_h),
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

            let tip_painter = M3eLayer::TooltipBubble.painter(ui.ctx());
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
            let galley = tip_painter.layout_no_wrap(label, font_mono_bold(ui.ctx(), 12.0), fg);
            let pill_size = vec2((galley.size().x + 18.0).max(48.0), 44.0);
            let bubble_handle = Rect::from_center_size(pos2(bubble_x, center_y), vec2(0.0, handle_h));
            let lift = 2.0 * (1.0 - bubble_alpha);
            if let Some(pill_rect) = seekbar_bubble_rect(
                ui.ctx().screen_rect(),
                bubble_handle,
                pill_size,
                above_boundary,
                state.bubble_below,
                lift,
            ) {
                tip_painter.rect_filled(pill_rect, corner_u8(pill_size.y * 0.5), bg);
                tip_painter.galley(pill_rect.center() - galley.size() * 0.5, galley, fg);
            }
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

    let container_rect = Rect::from_center_size(center, Vec2::splat(diameter));
    let _ = container_rect;
    painter.circle_filled(center, diameter * 0.5, palette.primary_container);

    let rect = Rect::from_center_size(center, Vec2::splat(diameter * LOADER_INNER_RATIO));
    paint_morphed_artwork(
        painter,
        rect,
        &rotated,
        None,
        palette.on_primary_container,
        Color32::WHITE,
    );
    true
}

/// Persistent spring state for an M3E connected or standard button group (`N` buttons).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ButtonGroupState<const N: usize> {
    pub press_springs: [Spring1D; N],
    pub select_springs: [Spring1D; N],
    synced: bool,
}

impl<const N: usize> ButtonGroupState<N> {
    pub fn new(selected: [bool; N], preset: M3eMotionPreset) -> Self {
        let spec = SpringSpec::from_preset(preset);
        let mut select_springs = [Spring1D::new(0.0, spec); N];
        for (s, &sel) in select_springs.iter_mut().zip(selected.iter()) {
            if sel {
                s.snap(1.0);
            }
        }
        Self {
            press_springs: [Spring1D::new(0.0, FAST_SPATIAL); N],
            select_springs,
            synced: true,
        }
    }

    /// Advances press & selection springs; snaps `select_springs` on first call when `!synced`.
    pub fn step(
        &mut self,
        pressed: [bool; N],
        selected: [bool; N],
        motion: M3eMotionPreset,
        dt_secs: f32,
    ) -> bool {
        let spec = SpringSpec::from_preset(motion);
        if !self.synced {
            for (s, &sel) in self.select_springs.iter_mut().zip(selected.iter()) {
                s.set_spec(spec);
                s.snap(if sel { 1.0 } else { 0.0 });
            }
            self.synced = true;
        }

        let mut needs_repaint = false;
        for (((press, select), &is_pressed), &is_selected) in self
            .press_springs
            .iter_mut()
            .zip(self.select_springs.iter_mut())
            .zip(pressed.iter())
            .zip(selected.iter())
        {
            press.set_target(if is_pressed { 1.0 } else { 0.0 });
            select.set_spec(spec);
            select.set_target(if is_selected { 1.0 } else { 0.0 });
            needs_repaint |= press.step(dt_secs);
            needs_repaint |= select.step(dt_secs);
        }
        needs_repaint
    }

    /// Returns normalized per-button width factors whose sum equals `N as f32` so expanding
    /// a pressed (`+0.12`) or selected (`+0.06`) button compresses siblings with zero total width change.
    pub fn width_factors(&self) -> [f32; N] {
        if N == 0 {
            return [1.0; N];
        }
        let mut raw = [1.0_f32; N];
        let mut sum = 0.0_f32;
        for ((dst, press), select) in raw
            .iter_mut()
            .zip(self.press_springs.iter())
            .zip(self.select_springs.iter())
        {
            let p = press.value.clamp(-0.15, 1.15);
            let s = select.value.clamp(-0.15, 1.15);
            let w = (1.0 + 0.12 * p + 0.06 * s).max(0.25);
            *dst = w;
            sum += w;
        }
        let scale = (N as f32) / sum.max(1e-4);
        for w in &mut raw {
            *w *= scale;
        }
        raw
    }
}

impl<const N: usize> Default for ButtonGroupState<N> {
    fn default() -> Self {
        Self {
            press_springs: [Spring1D::new(0.0, FAST_SPATIAL); N],
            select_springs: [Spring1D::new(0.0, SpringSpec::default()); N],
            synced: false,
        }
    }
}

fn compute_group_rects<const N: usize>(
    outer_rect: Rect,
    gap: f32,
    factors: [f32; N],
) -> [Rect; N] {
    let n_f = N.max(1) as f32;
    let total_gap = gap * (N.saturating_sub(1) as f32);
    let content_w = (outer_rect.width() - total_gap).max(n_f);
    let unit_w = content_w / n_f;
    let mut x = outer_rect.left();
    std::array::from_fn(|i| {
        let w = (unit_w * factors[i]).max(1.0);
        let r = Rect::from_min_size(pos2(x, outer_rect.top()), vec2(w, outer_rect.height()));
        x += w + gap;
        r
    })
}

#[allow(clippy::too_many_arguments)]
fn interact_button_group<const N: usize>(
    ui: &mut Ui,
    height: f32,
    unit_aspect: f32,
    gap: f32,
    selected: [bool; N],
    motion: M3eMotionPreset,
    state: &mut ButtonGroupState<N>,
    id_salt: &str,
) -> (Rect, [Rect; N], [Response; N], bool) {
    let h = height.clamp(24.0, 72.0);
    let n_f = N.max(1) as f32;
    let total_gap = gap * (N.saturating_sub(1) as f32);
    let desired_unit = (h * unit_aspect).max(28.0);
    let total_w = (desired_unit * n_f + total_gap).min(ui.available_width().max(n_f * 24.0 + total_gap));
    let (outer_rect, outer_resp) = ui.allocate_exact_size(vec2(total_w, h), Sense::hover());

    let hit_rects = compute_group_rects(outer_rect, gap, state.width_factors());
    let responses: [Response; N] = std::array::from_fn(|i| {
        ui.interact(hit_rects[i], outer_resp.id.with((id_salt, i)), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand)
    });
    let pressed: [bool; N] = std::array::from_fn(|i| responses[i].is_pointer_button_down_on());
    let dt = super::motion::frame_animation_dt(ui.ctx());
    let needs_repaint = state.step(pressed, selected, motion, dt);
    let draw_rects = compute_group_rects(outer_rect, gap, state.width_factors());
    (outer_rect, draw_rects, responses, needs_repaint)
}

pub type TransportGroupState = ButtonGroupState<3>;

pub struct TransportGroupOutput {
    pub prev: bool,
    pub toggle_pause: bool,
    pub next: bool,
    pub needs_repaint: bool,
}

/// Connected M3E transport button group `[Prev | Play/Pause | Next]` with pill outer ends,
/// squircle inner corners, spring corner morphing, and sibling width squeeze.
pub fn m3e_transport_button_group(
    ui: &mut Ui,
    is_playing: bool,
    height: f32,
    palette: &M3ePalette,
    motion: M3eMotionPreset,
    state: &mut TransportGroupState,
) -> TransportGroupOutput {
    const GAP: f32 = 2.0;
    let selected = [false, is_playing, false];
    let (outer_rect, draw_rects, responses, needs_repaint) = interact_button_group(
        ui,
        height,
        1.25,
        GAP,
        selected,
        motion,
        state,
        "m3e_transport_group",
    );

    if ui.is_rect_visible(outer_rect) {
        let painter = ui.painter();
        let h = outer_rect.height();
        let pill_r = corner_u8_val(h * 0.5);
        let squircle_inner = (h * 0.22).clamp(6.0, 10.0);
        let press_inner = (h * 0.36).min(h * 0.5);
        let icon_sz = (h * 0.42).clamp(12.0, 22.0);

        for i in 0..3 {
            let p = state.press_springs[i].value.clamp(0.0, 1.0);
            let draw_rect = draw_rects[i].shrink2(vec2(0.0, p * 1.0));
            let rounding = match i {
                0 => {
                    let inner = corner_u8_val(squircle_inner + (press_inner - squircle_inner) * p);
                    CornerRadius {
                        nw: pill_r,
                        sw: pill_r,
                        ne: inner,
                        se: inner,
                    }
                }
                1 => {
                    let t_sel = state.select_springs[1].value.clamp(0.0, 1.0);
                    let r_rest = (h * 0.38).min(h * 0.5);
                    let r_play = (h * 0.22).clamp(6.0, 11.0);
                    let r = (r_rest + (r_play - r_rest) * t_sel - p * 1.5).clamp(4.0, h * 0.5);
                    corner_u8(r)
                }
                _ => {
                    let inner = corner_u8_val(squircle_inner + (press_inner - squircle_inner) * p);
                    CornerRadius {
                        ne: pill_r,
                        se: pill_r,
                        nw: inner,
                        sw: inner,
                    }
                }
            };

            let (bg, fg) = if i == 1 {
                (palette.primary, palette.on_primary)
            } else {
                (palette.surface_container_high, palette.on_surface)
            };
            painter.rect_filled(
                draw_rect,
                rounding,
                mix_rgb(bg, fg, m3e_state_layer_alpha(&responses[i])),
            );

            match i {
                0 => paint_icon(painter, IconKey::Prev, draw_rect.center(), icon_sz, fg),
                1 => paint_play_pause_glyph(
                    painter,
                    draw_rect.center(),
                    icon_sz * 1.05,
                    is_playing,
                    fg,
                ),
                _ => paint_icon(painter, IconKey::Next, draw_rect.center(), icon_sz, fg),
            }
        }
    }

    TransportGroupOutput {
        prev: responses[0].clicked(),
        toggle_pause: responses[1].clicked(),
        next: responses[2].clicked(),
        needs_repaint,
    }
}

/// Horizontal gap between pills in `m3e_standard_button_group`.
pub const STANDARD_BUTTON_GROUP_GAP: f32 = 12.0;
/// Vertical gap between wrapped rows in `m3e_standard_button_group`.
pub const STANDARD_BUTTON_GROUP_ROW_GAP: f32 = 8.0;
/// Horizontal gap between segments in `m3e_connected_button_group`.
pub const CONNECTED_BUTTON_GROUP_GAP: f32 = 2.0;

/// Persistent spring state for dynamically sized M3E standard and connected button groups.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DynamicButtonGroupState {
    pub press_springs: Vec<Spring1D>,
    pub select_springs: Vec<Spring1D>,
    pub last_pressed: Vec<bool>,
    synced_len: usize,
    selected_buf: Vec<bool>,
    now_pressed_buf: Vec<bool>,
    factors_buf: Vec<f32>,
    galleys: Vec<Option<std::sync::Arc<egui::Galley>>>,
    base_widths: Vec<f32>,
    rows: Vec<std::ops::Range<usize>>,
    widths: Vec<f32>,
}

impl DynamicButtonGroupState {
    /// Advances all press/selection springs; snaps `select_springs` on first call or length change.
    #[allow(dead_code, reason = "Kept for callers that supply their own button state")]
    pub fn step(
        &mut self,
        pressed: &[bool],
        selected: &[bool],
        motion: M3eMotionPreset,
        dt_secs: f32,
    ) -> bool {
        self.step_springs(Some((pressed, selected)), motion, dt_secs)
    }

    fn step_springs(
        &mut self,
        inputs: Option<(&[bool], &[bool])>,
        motion: M3eMotionPreset,
        dt_secs: f32,
    ) -> bool {
        let selected = inputs.map_or(self.selected_buf.as_slice(), |(_, selected)| selected);
        let n = selected.len();
        let spec = SpringSpec::from_preset(motion);
        if self.synced_len != n
            || self.select_springs.len() != n
            || self.press_springs.len() != n
            || self.last_pressed.len() != n
        {
            self.press_springs.clear();
            self.press_springs.resize(n, Spring1D::new(0.0, FAST_SPATIAL));
            self.select_springs.clear();
            self.select_springs
                .extend(selected.iter().map(|&sel| Spring1D::new(f32::from(sel), spec)));
            self.last_pressed.clear();
            self.last_pressed.resize(n, false);
            self.synced_len = n;
        }

        let pressed = inputs.map_or(self.last_pressed.as_slice(), |(pressed, _)| pressed);
        let mut needs_repaint = false;
        for (i, &is_selected) in selected.iter().enumerate() {
            let is_pressed = pressed.get(i).copied().unwrap_or(false);
            self.press_springs[i].set_target(if is_pressed { 1.0 } else { 0.0 });
            self.select_springs[i].set_spec(spec);
            self.select_springs[i].set_target(if is_selected { 1.0 } else { 0.0 });
            needs_repaint |= self.press_springs[i].step(dt_secs);
            needs_repaint |= self.select_springs[i].step(dt_secs);
        }
        needs_repaint
    }

    fn prepare_frame(
        &mut self,
        selected: impl ExactSizeIterator<Item = bool>,
        motion: M3eMotionPreset,
        dt: f32,
    ) -> bool {
        self.now_pressed_buf.clear();
        self.now_pressed_buf.resize(selected.len(), false);
        self.selected_buf.clear();
        self.selected_buf.extend(selected);
        self.step_springs(None, motion, dt)
    }

    fn update_factors(&mut self) {
        self.factors_buf.clear();
        self.factors_buf.extend(
            self.select_springs
                .iter()
                .zip(&self.press_springs)
                .map(|(sel, press)| sel.value.max(press.value).clamp(0.0, 1.0)),
        );
    }

    fn update_pressed(&mut self) -> bool {
        let changed = self.now_pressed_buf != self.last_pressed;
        if changed {
            self.last_pressed.copy_from_slice(&self.now_pressed_buf);
        }
        changed
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_button_group_item(
    painter: &egui::Painter,
    draw_rect: Rect,
    rounding: CornerRadius,
    t_sel: f32,
    resp: &Response,
    label: &str,
    pre_galley: Option<std::sync::Arc<egui::Galley>>,
    font: &FontId,
    palette: &M3ePalette,
) {
    let bg = mix_rgb(palette.surface_container_high, palette.primary, t_sel);
    let fg = mix_rgb(palette.on_surface, palette.on_primary, t_sel);
    painter.rect_filled(
        draw_rect,
        rounding,
        mix_rgb(bg, fg, m3e_state_layer_alpha(resp)),
    );

    let pad_x = 8.0_f32.min(draw_rect.width() * 0.14);
    let max_text_w = (draw_rect.width() - pad_x * 2.0).max(8.0);
    let clipped = painter.with_clip_rect(
        draw_rect
            .shrink2(vec2(pad_x * 0.5, 0.0))
            .intersect(painter.clip_rect()),
    );
    if let Some(galley) = pre_galley.filter(|g| g.size().x <= max_text_w + 0.5) {
        clipped.galley(draw_rect.center() - galley.size() * 0.5, galley, fg);
        return;
    }
    let mut job = egui::text::LayoutJob::simple(label.to_owned(), font.clone(), fg, max_text_w);
    job.wrap = egui::text::TextWrapping {
        max_width: max_text_w,
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    let text_galley = painter.layout_job(job);
    clipped.galley(
        draw_rect.center() - text_galley.size() * 0.5,
        text_galley,
        fg,
    );
}

/// Partitions `base_widths` into 1 row when everything fits, 2 balanced rows when a 2-row
/// split fits within `avail_w`, or greedy wrapped rows for narrow multi-item lists.
fn standard_button_group_rows(
    base_widths: &[f32],
    avail_w: f32,
    gap: f32,
    rows: &mut Vec<std::ops::Range<usize>>,
) {
    rows.clear();
    let n = base_widths.len();
    if n == 0 {
        return;
    }
    let row_width = |range: std::ops::Range<usize>| -> f32 {
        let count = range.end.saturating_sub(range.start);
        base_widths[range].iter().sum::<f32>() + gap * (count.saturating_sub(1) as f32)
    };
    if n == 1 || row_width(0..n) <= avail_w + 0.5 {
        rows.push(0..n);
        return;
    }

    let mut best_two: Option<(usize, f32, f32)> = None;
    for split in 1..n {
        let w0 = row_width(0..split);
        let w1 = row_width(split..n);
        let max_w = w0.max(w1);
        let diff = (w0 - w1).abs();
        if max_w <= avail_w + 0.5 {
            let better = match best_two {
                None => true,
                Some((_, best_max, best_diff)) => {
                    diff < best_diff - 0.5
                        || ((diff - best_diff).abs() <= 0.5 && max_w < best_max)
                }
            };
            if better {
                best_two = Some((split, max_w, diff));
            }
        }
    }
    if let Some((split, _, _)) = best_two {
        rows.extend([0..split, split..n]);
        return;
    }

    let mut start = 0;
    while start < n {
        let mut end = start + 1;
        let mut acc = base_widths[start];
        while end < n {
            let next_w = acc + gap + base_widths[end];
            if next_w <= avail_w + 0.5 {
                acc = next_w;
                end += 1;
            } else {
                break;
            }
        }
        rows.push(start..end);
        start = end;
    }
}

/// Computes row item widths by expanding each active item `i` up to `+15%` and squishing
/// immediate adjacent neighbors (`i - 1`, `i + 1`) symmetrically while clamping each neighbor
/// to `>= 0.72 * base_widths[n]` so the total row width remains strictly constant.
fn standard_button_group_widths(base_widths: &[f32], active_factors: &[f32], widths: &mut Vec<f32>) {
    let n = base_widths.len();
    let base = |i: usize| {
        let w = base_widths[i];
        if w.is_finite() { w.max(0.0) } else { 0.0 }
    };
    widths.clear();
    widths.extend((0..n).map(base));
    if n <= 1 {
        return;
    }

    for i in 0..n {
        let raw_t = active_factors.get(i).copied().unwrap_or(0.0);
        let t = if raw_t.is_finite() {
            raw_t.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if t <= 0.0 || base(i) <= 0.0 {
            continue;
        }
        let desired_extra = base(i) * 0.15 * t;
        let left = i.checked_sub(1);
        let right = (i + 1 < n).then_some(i + 1);
        match (left, right) {
            (Some(l), Some(r)) => {
                let avail_l = (widths[l] - 0.72 * base(l)).max(0.0);
                let avail_r = (widths[r] - 0.72 * base(r)).max(0.0);
                let half = desired_extra * 0.5;
                let mut take_l = half.min(avail_l);
                let mut take_r = half.min(avail_r);
                let mut rem = desired_extra - (take_l + take_r);
                if rem > 0.0 {
                    let add_l = (avail_l - take_l).max(0.0).min(rem);
                    take_l += add_l;
                    rem -= add_l;
                }
                if rem > 0.0 {
                    let add_r = (avail_r - take_r).max(0.0).min(rem);
                    take_r += add_r;
                }
                let actual_extra = take_l + take_r;
                widths[l] -= take_l;
                widths[r] -= take_r;
                widths[i] += actual_extra;
            }
            (Some(k), None) | (None, Some(k)) => {
                let avail = (widths[k] - 0.72 * base(k)).max(0.0);
                let actual_extra = desired_extra.min(avail);
                widths[k] -= actual_extra;
                widths[i] += actual_extra;
            }
            (None, None) => {}
        }
    }
}

/// M3E Standard Button Group (`12 px` horizontal gaps, clean balanced multi-row wrap when
/// narrower than total pills), `+15%` active/pressed width expansion with neighbor squish,
/// same-frame hit/draw parity, and pill-to-squircle corner morph.
#[allow(clippy::too_many_arguments)]
pub fn m3e_standard_button_group<T: Copy + PartialEq>(
    ui: &mut Ui,
    id_salt: &str,
    options: &[(T, &str)],
    active: T,
    height: f32,
    palette: &M3ePalette,
    motion: M3eMotionPreset,
    state: &mut DynamicButtonGroupState,
) -> (Option<T>, bool) {
    let n = options.len();
    if n == 0 {
        return (None, false);
    }

    let h = height.clamp(24.0, 72.0);
    let font = font_medium(ui.ctx(), 12.5);
    state.galleys.clear();
    state.base_widths.clear();
    for (_, label) in options {
        let g = ui
            .painter()
            .layout_no_wrap((*label).to_owned(), font.clone(), Color32::PLACEHOLDER);
        state.base_widths.push((g.size().x + 26.0).max(h));
        state.galleys.push(Some(g));
    }

    let dt = super::motion::frame_animation_dt(ui.ctx());
    let mut needs_repaint = state.prepare_frame(options.iter().map(|(v, _)| *v == active), motion, dt);

    state.update_factors();
    let factors = state.factors_buf.as_slice();
    let avail_w = ui.available_width().max(48.0);
    standard_button_group_rows(
        &state.base_widths,
        avail_w,
        STANDARD_BUTTON_GROUP_GAP,
        &mut state.rows,
    );
    let base_id = ui.id().with(id_salt);
    let pill_r = h * 0.5;
    let squircle_r = (h * 0.28).clamp(8.0, 12.0).min(pill_r);

    let mut chosen = None;
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = STANDARD_BUTTON_GROUP_ROW_GAP;
        for row_range in &state.rows {
            let row_len = row_range.end - row_range.start;
            standard_button_group_widths(
                &state.base_widths[row_range.clone()],
                &factors[row_range.clone()],
                &mut state.widths,
            );
            let widths = &mut state.widths;
            if row_len == 1 {
                widths[0] = widths[0].min(avail_w);
            }
            let total_row_w = widths.iter().sum::<f32>()
                + STANDARD_BUTTON_GROUP_GAP * (row_len.saturating_sub(1) as f32);

            let (row_rect, _) = ui.allocate_exact_size(vec2(total_row_w, h), Sense::hover());
            let visible = ui.is_rect_visible(row_rect);
            let painter = ui.painter().clone();
            let mut x = row_rect.left();
            for (local_i, w) in widths.iter().copied().enumerate() {
                let i = row_range.start + local_i;
                let (val, label) = &options[i];
                let rect = Rect::from_min_size(pos2(x, row_rect.top()), vec2(w, h));
                x += w + STANDARD_BUTTON_GROUP_GAP;

                let resp = ui
                    .interact(rect, base_id.with(i), Sense::click())
                    .on_hover_cursor(CursorIcon::PointingHand);
                state.now_pressed_buf[i] = resp.is_pointer_button_down_on();
                if resp.clicked() && *val != active {
                    chosen = Some(*val);
                }

                if visible {
                    let t_morph = factors[i];
                    let t_col = state.select_springs[i].value.clamp(0.0, 1.0);
                    let radius =
                        (pill_r + (squircle_r - pill_r) * t_morph).clamp(squircle_r * 0.8, pill_r);
                    paint_button_group_item(
                        &painter,
                        rect,
                        corner_u8(radius),
                        t_col,
                        &resp,
                        label,
                        state.galleys[i].take(),
                        &font,
                        palette,
                    );
                }
            }
        }
    });

    state.galleys.clear();
    needs_repaint |= state.update_pressed();

    (chosen, needs_repaint)
}

/// M3E Connected Button Group (`2 px` gaps, full-pill outer caps, `8 px` inner corners
/// morphing ONLY the active segment's shape & color with zero width displacement on neighbors
/// and exact same-frame hit/draw parity).
#[allow(clippy::too_many_arguments)]
pub fn m3e_connected_button_group<T: Copy + PartialEq>(
    ui: &mut Ui,
    id_salt: &str,
    options: &[(T, &str)],
    active: T,
    height: f32,
    palette: &M3ePalette,
    motion: M3eMotionPreset,
    state: &mut DynamicButtonGroupState,
) -> (Option<T>, bool) {
    let n = options.len();
    if n == 0 {
        return (None, false);
    }

    let h = height.clamp(24.0, 72.0);
    let total_gap = CONNECTED_BUTTON_GROUP_GAP * (n.saturating_sub(1) as f32);
    let min_w = (n as f32 * 24.0 + total_gap).max(24.0);
    let total_w = ui.available_width().max(min_w);
    let (outer_rect, outer_resp) = ui.allocate_exact_size(vec2(total_w, h), Sense::hover());

    let content_w = (outer_rect.width() - total_gap).max(n as f32);
    let seg_w = content_w / (n as f32);
    let dt = super::motion::frame_animation_dt(ui.ctx());
    let mut needs_repaint = state.prepare_frame(options.iter().map(|(v, _)| *v == active), motion, dt);

    let mut chosen = None;
    let visible = ui.is_rect_visible(outer_rect);
    let painter = ui.painter().clone();
    let font = font_medium(ui.ctx(), 12.5);
    let pill_r = h * 0.5;
    let inner_r = 8.0_f32.min(pill_r);

    let mut dx = outer_rect.left();
    for (i, (val, label)) in options.iter().enumerate() {
        let rect = Rect::from_min_size(pos2(dx, outer_rect.top()), vec2(seg_w, h));
        dx += seg_w + CONNECTED_BUTTON_GROUP_GAP;

        let resp = ui
            .interact(rect, outer_resp.id.with((id_salt, i)), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        state.now_pressed_buf[i] = resp.is_pointer_button_down_on();

        if resp.clicked() && *val != active {
            chosen = Some(*val);
        }

        if visible {
            let t_sel = state.select_springs[i].value.clamp(0.0, 1.0);
            let t_press = state.press_springs[i].value.clamp(0.0, 1.0);
            let t_morph = t_sel.max(t_press * 0.72);
            let inner_morphed = inner_r + (pill_r - inner_r) * t_morph;
            let left_r = corner_u8_val(if i == 0 { pill_r } else { inner_morphed });
            let right_r = corner_u8_val(if i + 1 == n { pill_r } else { inner_morphed });
            let rounding = CornerRadius {
                nw: left_r,
                sw: left_r,
                ne: right_r,
                se: right_r,
            };

            paint_button_group_item(
                &painter,
                rect,
                rounding,
                t_sel,
                &resp,
                label,
                None,
                &font,
                palette,
            );
        }
    }

    needs_repaint |= state.update_pressed();

    (chosen, needs_repaint)
}

/// Persistent spring state for `m3e_expressive_switch`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExpressiveSwitchState {
    pub toggle_spring: Spring1D,
    pub press_spring: Spring1D,
    synced: bool,
}

impl ExpressiveSwitchState {
    #[cfg(test)]
    pub fn new(on: bool, preset: M3eMotionPreset) -> Self {
        Self {
            toggle_spring: Spring1D::new(
                if on { 1.0 } else { 0.0 },
                SpringSpec::from_preset(preset),
            ),
            press_spring: Spring1D::new(0.0, FAST_SPATIAL),
            synced: true,
        }
    }

    /// Advances toggle and press springs; snaps `toggle_spring` on first call when `!synced`.
    pub fn step(
        &mut self,
        on: bool,
        is_pressed: bool,
        motion: M3eMotionPreset,
        dt_secs: f32,
    ) -> bool {
        let spec = SpringSpec::from_preset(motion);
        if !self.synced {
            self.toggle_spring.set_spec(spec);
            self.toggle_spring.snap(if on { 1.0 } else { 0.0 });
            self.synced = true;
        }
        self.toggle_spring.set_spec(spec);
        self.toggle_spring.set_target(if on { 1.0 } else { 0.0 });
        self.press_spring.set_target(if is_pressed { 1.0 } else { 0.0 });
        let a = self.toggle_spring.step(dt_secs);
        let b = self.press_spring.step(dt_secs);
        a || b
    }
}

impl Default for ExpressiveSwitchState {
    fn default() -> Self {
        Self {
            toggle_spring: Spring1D::new(0.0, SpringSpec::default()),
            press_spring: Spring1D::new(0.0, FAST_SPATIAL),
            synced: false,
        }
    }
}

/// `52x32 px` M3E switch with spring thumb morphing (`16 -> 24 -> 28 px`) and ON checkmark.
pub fn m3e_expressive_switch(
    ui: &mut Ui,
    on: bool,
    palette: &M3ePalette,
    motion: M3eMotionPreset,
    state: &mut ExpressiveSwitchState,
) -> (Response, bool) {
    m3e_expressive_switch_alpha(ui, on, palette, 1.0, motion, state)
}

pub fn m3e_expressive_switch_alpha(
    ui: &mut Ui,
    on: bool,
    palette: &M3ePalette,
    alpha: f32,
    motion: M3eMotionPreset,
    state: &mut ExpressiveSwitchState,
) -> (Response, bool) {
    let (rect, mut response) = ui.allocate_exact_size(vec2(52.0, 32.0), Sense::click());
    response = response.on_hover_cursor(CursorIcon::PointingHand);

    let is_pressed = response.is_pointer_button_down_on();
    let dt = super::motion::frame_animation_dt(ui.ctx());
    let needs_repaint = state.step(on, is_pressed, motion, dt);

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let t = state.toggle_spring.value.clamp(0.0, 1.0);
        let t_pos = state.toggle_spring.value.clamp(-0.1, 1.1);
        let p = state.press_spring.value.clamp(0.0, 1.0);
        let track_r = corner_u8(16.0);

        let track_fill = mix_rgb(palette.surface_container_highest, palette.primary, t);
        painter.rect_filled(rect, track_r, unorm_tint(track_fill, alpha));
        if t < 0.99 {
            painter.rect_stroke(
                rect,
                track_r,
                Stroke::new(1.5_f32, unorm_tint(palette.outline, (1.0 - t) * alpha)),
                StrokeKind::Inside,
            );
        }

        let base_diam = 16.0 + (24.0 - 16.0) * t;
        let thumb_diam = (base_diam + (28.0 - base_diam) * p).clamp(14.0, 29.0);
        let thumb_x = (rect.left() + 16.0) + (rect.width() - 32.0) * t_pos;
        let thumb_center = pos2(thumb_x, rect.center().y);

        let state_alpha = m3e_state_layer_alpha(&response);
        if state_alpha > 0.0 {
            let halo_base = mix_rgb(palette.on_surface, palette.primary, t);
            painter.circle_filled(thumb_center, 18.0, unorm_tint(halo_base, state_alpha * alpha));
        }

        let thumb_color = mix_rgb(palette.outline, palette.on_primary, t);
        painter.circle_filled(thumb_center, thumb_diam * 0.5, unorm_tint(thumb_color, alpha));

        if t > 0.35 {
            let check_alpha = ((t - 0.35) / 0.65).clamp(0.0, 1.0);
            let check_color = unorm_tint(palette.primary, check_alpha * alpha);
            let s = thumb_diam * 0.5;
            let pts = vec![
                thumb_center + vec2(-0.30 * s, 0.02 * s),
                thumb_center + vec2(-0.07 * s, 0.26 * s),
                thumb_center + vec2(0.32 * s, -0.22 * s),
            ];
            painter.add(Shape::line(pts, Stroke::new(1.8_f32, check_color)));
        }
    }

    (response, needs_repaint)
}

/// M3E tonal skeleton block pulsing with a subtle diagonal top-left -> bottom-right wave
/// between `surface_container_high` and `surface_container_highest`. Strictly paints nothing
/// and returns `false` when `!is_loading`.
pub fn m3e_skeleton_rect(
    ui: &Ui,
    rect: Rect,
    rounding: CornerRadius,
    is_loading: bool,
    palette: &M3ePalette,
) -> bool {
    m3e_skeleton_rect_alpha(ui, rect, rounding, is_loading, palette, 1.0)
}

pub fn m3e_skeleton_rect_alpha(
    ui: &Ui,
    rect: Rect,
    rounding: CornerRadius,
    is_loading: bool,
    palette: &M3ePalette,
    alpha: f32,
) -> bool {
    if !is_loading || alpha <= 0.0 || !ui.is_rect_visible(rect) {
        return false;
    }

    let t = ui.input(|i| i.time);
    let diag = (rect.center().x + rect.center().y) * 0.0045;
    let pulse = 0.5 + 0.5 * ((t as f32) * 3.0 - diag).sin();
    let color = mix_rgb(
        palette.surface_container_high,
        palette.surface_container_highest,
        pulse,
    );
    ui.painter().rect_filled(rect, rounding, unorm_tint(color, alpha));
    let pass = ui.ctx().cumulative_pass_nr();
    ui.ctx().data_mut(|d| {
        d.insert_temp(crate::ui::classic::widgets::skeleton_id(), pass);
    });
    let window_active = ui.input(|i| i.viewport().minimized != Some(true));
    if window_active {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(66));
    }
    true
}

/// Compact monospace codec/stream pill chip (`primary_container` / `on_primary_container`).
pub fn m3e_codec_chip(ui: &mut Ui, text: &str, palette: &M3ePalette) {
    let font = font_mono_bold(ui.ctx(), 11.0);
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), font, palette.on_primary_container);
    let size = galley.size() + vec2(18.0, 9.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    if ui.is_rect_visible(rect) {
        let r = corner_u8(rect.height() * 0.5);
        ui.painter()
            .rect_filled(rect, r, palette.primary_container);
        ui.painter().galley(
            rect.center() - galley.size() * 0.5,
            galley,
            palette.on_primary_container,
        );
    }
}

/// Persistent sliding & stretching spring state for the shared navigation pill indicator.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NavIndicatorSpring {
    pub left: Spring1D,
    pub right: Spring1D,
    pub alpha: Spring1D,
    synced: bool,
}

impl Default for NavIndicatorSpring {
    fn default() -> Self {
        let spec = SpringSpec::default();
        Self {
            left: Spring1D::new(0.0, spec),
            right: Spring1D::new(0.0, spec),
            alpha: Spring1D::new(0.0, DEFAULT_EFFECTS),
            synced: false,
        }
    }
}

impl NavIndicatorSpring {
    pub fn step(
        &mut self,
        target: Option<(f32, f32)>,
        motion: M3eMotionPreset,
        dt_secs: f32,
    ) -> bool {
        let base_spec = SpringSpec::from_preset(motion);
        let lead_spec = SpringSpec::new(base_spec.stiffness * 1.25, base_spec.damping_ratio);

        if !self.synced {
            if let Some((l, r)) = target {
                self.left.set_spec(base_spec);
                self.right.set_spec(base_spec);
                self.left.snap(l);
                self.right.snap(r);
                self.alpha.snap(1.0);
                self.synced = true;
                return false;
            }
            self.alpha.set_spec(DEFAULT_EFFECTS);
            self.alpha.set_target(0.0);
            return self.alpha.step(dt_secs);
        }

        match target {
            Some((target_left, target_right)) => {
                if target_left > self.left.value {
                    self.right.set_spec(lead_spec);
                    self.left.set_spec(base_spec);
                } else if target_left < self.left.value {
                    self.left.set_spec(lead_spec);
                    self.right.set_spec(base_spec);
                } else {
                    self.left.set_spec(base_spec);
                    self.right.set_spec(base_spec);
                }
                self.left.set_target(target_left);
                self.right.set_target(target_right);
                self.alpha.set_spec(DEFAULT_EFFECTS);
                self.alpha.set_target(1.0);
                let rep_l = self.left.step(dt_secs);
                let rep_r = self.right.step(dt_secs);
                let rep_a = self.alpha.step(dt_secs);
                rep_l || rep_r || rep_a
            }
            None => {
                self.alpha.set_spec(DEFAULT_EFFECTS);
                self.alpha.set_target(0.0);
                self.alpha.step(dt_secs)
            }
        }
    }
}

/// Persistent spring state for floating top-bar pill navigation tabs (`pill -> 14 px` rounded rect).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NavPillTabState {
    pub active_spring: Spring1D,
    synced: bool,
}

impl Default for NavPillTabState {
    fn default() -> Self {
        Self {
            active_spring: Spring1D::new(0.0, FAST_SPATIAL),
            synced: false,
        }
    }
}

impl NavPillTabState {
    pub fn step(&mut self, active: bool, motion: M3eMotionPreset, dt_secs: f32) -> bool {
        let spec = SpringSpec::from_preset(motion);
        self.active_spring.set_spec(spec);
        let target = if active { 1.0 } else { 0.0 };
        if !self.synced {
            self.active_spring.snap(target);
            self.synced = true;
            return false;
        }
        self.active_spring.set_target(target);
        self.active_spring.step(dt_secs)
    }
}

/// Computes the interpolated width for an active-expanded Top Bar navigation tab pill.
///
/// Collapsed tabs sit at `38 px` (icon-only); the active tab smoothly expands to `[icon + label]`.
pub fn m3e_nav_pill_tab_width(ctx: &egui::Context, label: &str, t_active: f32) -> f32 {
    let t = t_active.clamp(0.0, 1.0);
    const COLLAPSED_W: f32 = 38.0;
    let font = font_medium(ctx, 13.0);
    let label_w = ctx.fonts(|f| {
        f.layout_no_wrap(label.to_string(), font, Color32::WHITE)
            .size()
            .x
    });
    let expanded_w = (12.0 + 15.0 + 6.0 + label_w + 14.0).ceil().max(72.0);
    egui::lerp(COLLAPSED_W..=expanded_w, t)
}

/// Computes an upward-placed tooltip rect strictly clamped inside `screen_rect.shrink(8.0)`.
pub fn upward_tooltip_rect(screen_rect: Rect, anchor_rect: Rect, pill_size: Vec2) -> Rect {
    let bounds = screen_rect.shrink(8.0);
    let safe_w = pill_size.x.min(bounds.width().max(1.0));
    let safe_h = pill_size.y.min(bounds.height().max(1.0));
    let x = (anchor_rect.center().x - safe_w * 0.5)
        .clamp(bounds.left(), (bounds.right() - safe_w).max(bounds.left()));
    let y = (anchor_rect.top() - 8.0 - safe_h)
        .clamp(bounds.top(), (bounds.bottom() - safe_h).max(bounds.top()));
    Rect::from_min_size(pos2(x, y), vec2(safe_w, safe_h))
}

/// Wrapped 34 px connected filter chips with a selection-driven corner spring.
pub fn m3e_filter_chips<T: Copy + PartialEq>(
    ui: &mut Ui,
    id_salt: &str,
    options: &[(T, &str)],
    active: T,
    palette: &M3ePalette,
    motion: M3eMotionPreset,
    state: &mut DynamicButtonGroupState,
) -> (Option<T>, bool) {
    m3e_stationary_selection_group(ui, id_salt, options, active, 34.0, palette, motion, state)
}

/// Stationary pill tab bar (`Search` / `Library` sub-tabs) with spring selection feedback.
#[allow(clippy::too_many_arguments)]
pub fn m3e_stationary_pill_tabs<T: Copy + PartialEq>(
    ui: &mut Ui,
    id_salt: &str,
    options: &[(T, &str)],
    active: T,
    height: f32,
    palette: &M3ePalette,
    motion: M3eMotionPreset,
    state: &mut DynamicButtonGroupState,
) -> (Option<T>, bool) {
    let (clicked, repaint) = m3e_stationary_selection_group(
        ui, id_salt, options, active, height.clamp(26.0, 48.0), palette, motion, state,
    );
    (clicked.filter(|value| *value != active), repaint)
}

#[allow(clippy::too_many_arguments)]
fn m3e_stationary_selection_group<T: Copy + PartialEq>(
    ui: &mut Ui,
    id_salt: &str,
    options: &[(T, &str)],
    active: T,
    h: f32,
    palette: &M3ePalette,
    motion: M3eMotionPreset,
    state: &mut DynamicButtonGroupState,
) -> (Option<T>, bool) {
    if options.is_empty() {
        return (None, false);
    }
    let dt = super::motion::frame_animation_dt(ui.ctx());
    let mut needs_repaint = state.prepare_frame(options.iter().map(|(v, _)| *v == active), motion, dt);

    let font = font_medium(ui.ctx(), 12.5);
    let mut chosen = None;

    const SEAM: f32 = 2.0;
    const INNER_R: f32 = 5.0;
    let galleys: Vec<_> = options
        .iter()
        .map(|(_, label)| {
            ui.painter().layout_no_wrap((*label).to_owned(), font.clone(), Color32::PLACEHOLDER)
        })
        .collect();
    let widths: Vec<f32> = galleys.iter().map(|g| (g.size().x + 28.0).max(h + 12.0)).collect();
    // Greedy row split so each wrapped row is its own connected group.
    let avail_w = ui.available_width();
    let mut rows: Vec<std::ops::Range<usize>> = Vec::new();
    let (mut start, mut x) = (0, 0.0);
    for (i, w) in widths.iter().enumerate() {
        if i > start && x + w > avail_w {
            rows.push(start..i);
            start = i;
            x = 0.0;
        }
        x += w + SEAM;
    }
    rows.push(start..options.len());

    ui.push_id(id_salt, |ui| {
        ui.spacing_mut().item_spacing = vec2(SEAM, 6.0);
        for row in rows {
          ui.horizontal(|ui| {
            for i in row.clone() {
                let (val, _) = &options[i];
                let galley = galleys[i].clone();
                let w = widths[i];
                let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
                let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                state.now_pressed_buf[i] = resp.is_pointer_button_down_on();
                if resp.clicked() {
                    chosen = Some(*val);
                }
                if ui.is_rect_visible(rect) {
                    let t = state.select_springs[i].value.clamp(0.0, 1.0);
                    let t_press = state.press_springs[i].value.clamp(0.0, 1.0);
                    let inner = corner_u8(egui::lerp(INNER_R..=h * 0.5, t.max(t_press * 0.72))).nw;
                    let full = corner_u8(h * 0.5).nw;
                    let (left, right) = (
                        if i == row.start { full } else { inner },
                        if i + 1 == row.end { full } else { inner },
                    );
                    let radius = CornerRadius { nw: left, sw: left, ne: right, se: right };
                    let bg = mix_rgb(palette.surface_container_high, palette.primary, t);
                    let fg = mix_rgb(palette.on_surface, palette.on_primary, t);
                    ui.painter().rect_filled(
                        rect, radius, mix_rgb(bg, fg, m3e_state_layer_alpha(&resp)),
                    );
                    ui.painter().galley(rect.center() - galley.size() * 0.5, galley, fg);
                }
            }
          });
        }
    });

    needs_repaint |= state.update_pressed();
    (chosen, needs_repaint)
}

/// Paints a crisp M3E Rich-style dark tonal tooltip bubble above `anchor_rect` on `M3eLayer::TooltipBubble`.
pub fn m3e_upward_tooltip_styled(
    ctx: &egui::Context,
    anchor_rect: Rect,
    text: &str,
    palette: &M3ePalette,
    mono: bool,
) -> Rect {
    let painter = M3eLayer::TooltipBubble.painter(ctx);
    let font = if mono {
        font_mono_bold(ctx, 11.5)
    } else {
        font_medium(ctx, 12.0)
    };
    let fg = palette.on_surface;
    let bg = palette.surface_container_highest;
    let galley = painter.layout_no_wrap(text.to_string(), font, fg);
    let pad_x = if mono { 10.0 } else { 12.0 };
    let pill_h = if mono { 24.0 } else { 28.0 };
    let pill_size = vec2((galley.size().x + pad_x * 2.0).ceil(), pill_h);
    let rect = upward_tooltip_rect(ctx.screen_rect(), anchor_rect, pill_size);
    let radius = if mono {
        corner_u8(pill_h * 0.5)
    } else {
        CornerRadius::same(8)
    };
    painter.rect_filled(rect, radius, bg);
    painter.galley(rect.center() - galley.size() * 0.5, galley, fg);
    rect
}

pub fn m3e_upward_tooltip(
    ctx: &egui::Context,
    anchor_rect: Rect,
    text: &str,
    palette: &M3ePalette,
) -> Rect {
    m3e_upward_tooltip_styled(ctx, anchor_rect, text, palette, false)
}

/// Active-expanded pill navigation tab: icon-only when collapsed, `[icon + label]` when active.
#[allow(clippy::too_many_arguments)]
pub fn m3e_nav_pill_tab_label(
    ui: &mut Ui,
    inactive_icon: IconKey,
    active_icon: IconKey,
    label: &str,
    tooltip: Option<&str>,
    active: bool,
    t_active: f32,
    palette: &M3ePalette,
) -> Response {
    let t_col = t_active.clamp(0.0, 1.0);
    let fg = mix_rgb(palette.on_surface_variant, palette.on_primary, t_col);

    let font = font_medium(ui.ctx(), 13.0);
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, fg);
    let width = m3e_nav_pill_tab_width(ui.ctx(), label, t_col);
    let size = vec2(width, 34.0);
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click());
    resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    if !active || t_col < 0.5 {
        resp = resp.on_hover_text(tooltip.unwrap_or(label));
    }

    if ui.is_rect_visible(rect) {
        let rounding = CornerRadius::same(17);
        let painter = ui.painter();
        let state_alpha = m3e_state_layer_alpha(&resp);
        if state_alpha > 0.0 {
            painter.rect_filled(rect, rounding, unorm_tint(fg, state_alpha));
        }
        let icon_x = egui::lerp(rect.center().x..=(rect.left() + 19.5), t_col);
        let icon_key = if active || t_col >= 0.5 {
            active_icon
        } else {
            inactive_icon
        };
        paint_icon(painter, icon_key, pos2(icon_x, rect.center().y), 19.0, fg);
        if t_col > 0.15 {
            let label_alpha = ((t_col - 0.15) / 0.85).clamp(0.0, 1.0);
            let text_left = rect.left() + 33.0;
            let text_clip = Rect::from_min_max(
                pos2(text_left, rect.top()),
                pos2((rect.right() - 8.0).max(text_left), rect.bottom()),
            )
            .intersect(painter.clip_rect());
            painter.with_clip_rect(text_clip).galley(
                pos2(text_left, rect.center().y - galley.size().y * 0.5),
                galley,
                unorm_tint(fg, label_alpha),
            );
        }
    }

    resp
}

/// Compact pill action button (`Sửa & Ghim`, `M3E Studio`, CTAs) with UNORM-safe state layer.
#[allow(clippy::too_many_arguments)]
pub fn m3e_pill_action_button(
    ui: &mut Ui,
    label: &str,
    active: bool,
    active_bg: Color32,
    active_fg: Color32,
    inactive_bg: Color32,
    inactive_fg: Color32,
    height: f32,
) -> Response {
    let fg = if active { active_fg } else { inactive_fg };
    let bg = if active { active_bg } else { inactive_bg };
    let font = font_medium(ui.ctx(), 12.5);
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, fg);
    let h = height.clamp(24.0, 48.0);
    let size = vec2(galley.size().x + 26.0, h);
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click());
    resp = resp.on_hover_cursor(CursorIcon::PointingHand);

    if ui.is_rect_visible(rect) {
        let rounding = corner_u8(h * 0.5);
        let painter = ui.painter();
        let alpha = m3e_state_layer_alpha(&resp);
        if bg.is_opaque() {
            painter.rect_filled(rect, rounding, mix_rgb(bg, fg, alpha));
        } else {
            // Focus View supplies a fading palette as the panel slides.
            painter.rect_filled(rect, rounding, bg);
            if alpha > 0.0 {
                painter.rect_filled(rect, rounding, unorm_tint(fg, alpha));
            }
        }
        painter.galley(rect.center() - galley.size() * 0.5, galley, fg);
    }
    resp
}

/// Renders a clickable artist name link with UNORM-safe hover/active underline.
pub fn render_artist_link(
    ui: &mut Ui,
    artist: &str,
    text_color: Color32,
    link_color: Color32,
    is_active: bool,
    row_alpha: f32,
) -> Response {
    let resp = ui
        .add(
            egui::Label::new(
                egui::RichText::new(artist)
                    .font(font_body(ui.ctx(), 11.5))
                    .color(text_color),
            )
            .truncate()
            .selectable(false)
            .sense(Sense::click()),
        )
        .on_hover_cursor(CursorIcon::PointingHand);
    if resp.hovered() || is_active {
        let r = resp.rect;
        ui.painter().line_segment(
            [pos2(r.left(), r.bottom() - 1.0), pos2(r.right(), r.bottom() - 1.0)],
            Stroke::new(
                1.0_f32,
                unorm_tint(
                    link_color,
                    if resp.hovered() {
                        row_alpha
                    } else {
                        0.45 * row_alpha
                    },
                ),
            ),
        );
    }
    resp
}

/// `20px / 28px / 32px` visual corner-radius preview cards bound to `M3eConfig::card_radius_px`.
/// Each chip keeps its stored config value (`20 / 28 / 32 px`) while mapping its rendered
/// preview radius to distinct steps (`8 / 14 / 22 px`) on the `44 px` height.
pub fn m3e_corner_radius_chips(
    ui: &mut Ui,
    current_px: f32,
    palette: &M3ePalette,
) -> Option<f32> {
    const OPTIONS: [(f32, f32, &str); 3] = [
        (20.0, 8.0, "20px"),
        (28.0, 14.0, "28px"),
        (32.0, 22.0, "32px"),
    ];
    let n = OPTIONS.len();
    let h = 44.0_f32;
    let gap = 8.0_f32;
    let total_gap = gap * ((n - 1) as f32);
    let min_w = (n as f32 * 64.0 + total_gap).max(64.0);
    let total_w = ui.available_width().max(min_w);
    let (outer_rect, outer_resp) = ui.allocate_exact_size(vec2(total_w, h), Sense::hover());

    let seg_w = (outer_rect.width() - total_gap).max(n as f32) / (n as f32);
    let visible = ui.is_rect_visible(outer_rect);
    let painter = ui.painter().clone();
    let font = font_mono_bold(ui.ctx(), 12.5);

    let mut chosen = None;
    let mut dx = outer_rect.left();
    for (i, &(val, preview_r, label)) in OPTIONS.iter().enumerate() {
        let rect = Rect::from_min_size(pos2(dx, outer_rect.top()), vec2(seg_w, h));
        dx += seg_w + gap;
        let selected = (current_px - val).abs() < 1.5;
        let resp = ui
            .interact(rect, outer_resp.id.with(("m3e_corner_radius_seg", i)), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        if resp.clicked() && !selected {
            chosen = Some(val);
        }
        if visible {
            let t_sel = ui
                .ctx()
                .animate_bool_with_time(outer_resp.id.with(("m3e_corner_radius_anim", i)), selected, 0.16);
            let rounding = corner_u8(preview_r);
            let bg = mix_rgb(palette.surface_container_high, palette.primary_container, t_sel);
            let fg = mix_rgb(palette.on_surface, palette.on_primary_container, t_sel);
            painter.rect_filled(
                rect,
                rounding,
                mix_rgb(bg, fg, m3e_state_layer_alpha(&resp)),
            );
            if t_sel > 0.02 {
                painter.rect_stroke(
                    rect,
                    rounding,
                    Stroke::new(2.0_f32, unorm_tint(palette.primary, t_sel)),
                    StrokeKind::Inside,
                );
            }

            let galley = painter.layout_no_wrap(label.to_string(), font.clone(), fg);
            painter.galley(rect.center() - galley.size() * 0.5, galley, fg);
        }
    }
    chosen
}

/// M3E vertical `ScrollArea` without Classic notch clamping or forced-visible scrollbars.
pub fn m3e_vertical_scroll(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash,
    reset_scroll: bool,
    add_contents: impl FnOnce(&mut Ui),
) -> egui::scroll_area::ScrollAreaOutput<()> {
    let mut sa = egui::ScrollArea::vertical()
        .id_salt(id_salt)
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
        .auto_shrink([false, false]);
    if reset_scroll {
        sa = sa.vertical_scroll_offset(0.0);
    }
    sa.show(ui, add_contents)
}

/// Shared horizontal `[elapsed | expressive seekbar | total]` row that expands timestamp columns
/// dynamically so `H:MM:SS` durations (`1:12:05`, `11:33:36`) never clip.
#[allow(clippy::too_many_arguments)]
pub fn m3e_seekbar_with_timestamps(
    ui: &mut Ui,
    pos_ms: u64,
    dur_ms: u64,
    is_playing: bool,
    palette: &M3ePalette,
    motion: M3eMotionPreset,
    seekbar: &mut SeekbarSpringState,
    seek_wheel: &mut crate::ui::seek_wheel::SeekWheel,
    player_actions: &mut crate::ui::state::PlayerBarActions,
) -> bool {
    let progress = if dur_ms > 0 {
        (pos_ms as f64 / dur_ms as f64) as f32
    } else {
        0.0
    };
    let dur_secs = (dur_ms as f64 / 1000.0) as f32;
    let shown_ms = seekbar
        .drag_progress
        .map(|p| {
            (f64::from(p.clamp(0.0, 1.0)) * dur_ms as f64)
                .round()
                .max(0.0) as u64
        })
        .unwrap_or(pos_ms);

    let mono = font_mono_bold(ui.ctx(), 11.5);
    let shown_g = ui.painter().layout_no_wrap(
        format_duration_ms(shown_ms),
        mono.clone(),
        palette.on_surface_variant,
    );
    let dur_g = ui.painter().layout_no_wrap(
        format_duration_ms(dur_ms),
        mono,
        palette.on_surface_variant,
    );
    let time_w = shown_g.size().x.max(dur_g.size().x).ceil().max(42.0) + 4.0;
    let slot = ui.available_rect_before_wrap();
    let row_h = slot.height().clamp(18.0, 22.0);
    // The shared playbar places a 44px transport row up to 6px above this row.
    const TRANSPORT_CLEARANCE: f32 = 44.0 + 6.0;
    let row_top = slot.center().y - row_h * 0.5;
    ui.add_space((row_top - slot.top()).max(0.0));
    let above_boundary = ui.cursor().top() - TRANSPORT_CLEARANCE;

    let mut needs_repaint = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        let (left_r, _) = ui.allocate_exact_size(vec2(time_w, row_h), Sense::hover());
        ui.painter().galley(
            pos2(
                left_r.right() - shown_g.size().x,
                left_r.center().y - shown_g.size().y * 0.5,
            ),
            shown_g,
            palette.on_surface_variant,
        );

        let slider_w = (ui.available_width() - time_w - 10.0).max(56.0);
        ui.allocate_ui_with_layout(
            vec2(slider_w, row_h),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_width(slider_w);
                let s_out = m3e_expressive_seekbar_with_height(
                    ui,
                    progress,
                    dur_secs,
                    is_playing,
                    palette,
                    motion,
                    row_h,
                    Some(above_boundary),
                    seekbar,
                );
                needs_repaint |= s_out.needs_repaint;
                seek_wheel.hover(&s_out.response);
                if let Some(p) = s_out.seek_to {
                    let target_ms = (f64::from(p.clamp(0.0, 1.0)) * dur_ms as f64)
                        .round()
                        .max(0.0) as u64;
                    if s_out.response.dragged() {
                        player_actions.seek_preview_ms = Some(target_ms);
                    } else {
                        player_actions.seek_commit_ms = Some(target_ms);
                    }
                }
            },
        );

        let (right_r, _) = ui.allocate_exact_size(vec2(time_w, row_h), Sense::hover());
        ui.painter().galley(
            pos2(right_r.left(), right_r.center().y - dur_g.size().y * 0.5),
            dur_g,
            palette.on_surface_variant,
        );
    });
    needs_repaint
}

/// Computed responsive layout for the Playbar volume control.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VolumeSliderLayout {
    pub total_w: f32,
    pub bar_w: f32,
    pub show_pct: bool,
}

const VOLUME_SPEAKER_W: f32 = 36.0;
const VOLUME_GAP: f32 = 6.0;
const PLAYBAR_VOLUME_TRACK_W: f32 = 64.0;

/// Fits the Playbar speaker and fixed-width track inside `avail_w`.
fn compute_volume_slider_layout(avail_w: f32) -> Option<VolumeSliderLayout> {
    let full_w = VOLUME_SPEAKER_W + VOLUME_GAP + PLAYBAR_VOLUME_TRACK_W;
    let avail = avail_w.max(0.0);
    if avail >= full_w {
        return Some(VolumeSliderLayout {
            total_w: full_w,
            bar_w: PLAYBAR_VOLUME_TRACK_W,
            show_pct: false,
        });
    }
    if avail >= VOLUME_SPEAKER_W {
        return Some(VolumeSliderLayout {
            total_w: VOLUME_SPEAKER_W,
            bar_w: 0.0,
            show_pct: false,
        });
    }
    None
}

/// Compact M3E pill volume slider with speaker toggle and monospace `%` readout.
pub fn m3e_pill_volume_slider(
    ui: &mut Ui,
    volume: f32,
    palette: &M3ePalette,
    bar_w: f32,
    volume_wheel: Option<&mut crate::ui::volume_wheel::VolumeWheel>,
) -> Option<f32> {
    let pct_font = font_mono_bold(ui.ctx(), 11.0);
    let bar_w = bar_w.max(40.0);
    let max_pct_w = ui
        .painter()
        .layout_no_wrap("100%".to_string(), pct_font, palette.on_surface_variant)
        .size()
        .x
        .ceil();
    let layout = VolumeSliderLayout {
        total_w: VOLUME_SPEAKER_W + VOLUME_GAP + bar_w + VOLUME_GAP + max_pct_w,
        bar_w,
        show_pct: true,
    };
    let (next_vol, _) = render_volume_slider_inner(ui, volume, palette, layout, max_pct_w, volume_wheel);
    next_vol
}

/// Budget-aware M3E pill volume slider guaranteed to stay strictly inside `avail_w`.
///
/// Returns `(next_volume, allocated_rect)`.
pub fn m3e_pill_volume_slider_fit(
    ui: &mut Ui,
    volume: f32,
    palette: &M3ePalette,
    avail_w: f32,
    volume_wheel: Option<&mut crate::ui::volume_wheel::VolumeWheel>,
) -> (Option<f32>, Rect) {
    let Some(layout) = compute_volume_slider_layout(avail_w) else {
        return (None, Rect::NOTHING);
    };
    render_volume_slider_inner(ui, volume, palette, layout, 0.0, volume_wheel)
}

fn render_volume_slider_inner(
    ui: &mut Ui,
    volume: f32,
    palette: &M3ePalette,
    layout: VolumeSliderLayout,
    max_pct_w: f32,
    volume_wheel: Option<&mut crate::ui::volume_wheel::VolumeWheel>,
) -> (Option<f32>, Rect) {
    let mut next_volume = None;
    let vol = if volume.is_finite() {
        volume.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let pct_font = font_mono_bold(ui.ctx(), 11.0);
    let pct_text = format!("{:.0}%", vol * 100.0);
    let pct_galley = ui
        .painter()
        .layout_no_wrap(pct_text.clone(), pct_font, palette.on_surface_variant);
    let mut full_rect = Rect::NOTHING;
    let mut tip_anchor = Rect::NOTHING;
    let mut hovered_or_dragged = false;

    let inner = ui.allocate_ui_with_layout(
        vec2(layout.total_w, 36.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = VOLUME_GAP;

            let speaker_key = if vol <= 0.01 {
                IconKey::SpeakerMuted
            } else if vol < 0.5 {
                IconKey::SpeakerLow
            } else {
                IconKey::SpeakerHigh
            };
            let (sp_rect, mut sp_resp) =
                ui.allocate_exact_size(vec2(VOLUME_SPEAKER_W, 36.0), Sense::click());
            sp_resp = sp_resp.on_hover_cursor(CursorIcon::PointingHand);
            hovered_or_dragged |= sp_resp.hovered();
            if ui.is_rect_visible(sp_rect) {
                let sp_alpha = m3e_state_layer_alpha(&sp_resp);
                if sp_alpha > 0.0 {
                    ui.painter().circle_filled(
                        sp_rect.center(),
                        18.0,
                        unorm_tint(palette.on_surface, sp_alpha),
                    );
                }
                paint_icon(
                    ui.painter(),
                    speaker_key,
                    sp_rect.center(),
                    16.0,
                    palette.on_surface_variant,
                );
            }
            if sp_resp.clicked() {
                next_volume = Some(if vol <= 0.01 { 0.8 } else { 0.0 });
            }
            full_rect = sp_rect;

            if layout.bar_w > 0.0 {
                let (track_hit, mut track_resp) =
                    ui.allocate_exact_size(vec2(layout.bar_w, 24.0), Sense::click_and_drag());
                track_resp = track_resp.on_hover_cursor(CursorIcon::PointingHand);
                hovered_or_dragged |= track_resp.hovered() || track_resp.dragged();
                if (track_resp.dragged() || track_resp.clicked()) && track_hit.width() > 1.0 {
                    if let Some(pos) = track_resp.interact_pointer_pos() {
                        next_volume =
                            Some(((pos.x - track_hit.left()) / track_hit.width()).clamp(0.0, 1.0));
                    }
                }
                if ui.is_rect_visible(track_hit) {
                    // M3E expressive slider: active | gap | 4x20 handle | gap | inactive.
                    const HANDLE_W: f32 = 4.0;
                    const HANDLE_H: f32 = 20.0;
                    const TRACK_GAP: f32 = 3.0;
                    let bar_rect =
                        Rect::from_center_size(track_hit.center(), vec2(track_hit.width(), 7.0));
                    let hx = (bar_rect.left() + bar_rect.width() * vol)
                        .clamp(bar_rect.left() + HANDLE_W * 0.5, bar_rect.right() - HANDLE_W * 0.5);
                    // Tooltip sits centered over the thumb, not the speaker+track union.
                    tip_anchor = Rect::from_center_size(
                        pos2(hx, track_hit.center().y),
                        vec2(HANDLE_W, HANDLE_H),
                    );
                    let cut = HANDLE_W * 0.5 + TRACK_GAP;
                    let (cy0, cy1) = (bar_rect.top(), bar_rect.bottom());
                    let active = Rect::from_min_max(pos2(bar_rect.left(), cy0), pos2(hx - cut, cy1));
                    let inactive =
                        Rect::from_min_max(pos2(hx + cut, cy0), pos2(bar_rect.right(), cy1));
                    if active.width() > 0.5 {
                        ui.painter().rect_filled(active, CornerRadius::same(4), palette.primary);
                    }
                    if inactive.width() > 0.5 {
                        ui.painter().rect_filled(
                            inactive,
                            CornerRadius::same(4),
                            palette.surface_container_highest,
                        );
                    }
                    ui.painter().rect_filled(
                        Rect::from_center_size(pos2(hx, bar_rect.center().y), vec2(HANDLE_W, HANDLE_H)),
                        CornerRadius::same(2),
                        palette.primary,
                    );
                    // M3E 4px stop indicator dot at trailing end of inactive track.
                    if vol < 0.98 && inactive.width() >= 8.0 {
                        ui.painter().circle_filled(
                            pos2(bar_rect.right() - 4.0, bar_rect.center().y),
                            2.0,
                            palette.primary,
                        );
                    }
                }
                full_rect = full_rect.union(track_hit);
            }

            if layout.show_pct {
                let (lbl_rect, _) = ui.allocate_exact_size(vec2(max_pct_w, 20.0), Sense::hover());
                if ui.is_rect_visible(lbl_rect) {
                    ui.painter().galley(
                        pos2(
                            lbl_rect.left(),
                            lbl_rect.center().y - pct_galley.size().y * 0.5,
                        ),
                        pct_galley,
                        palette.on_surface_variant,
                    );
                }
                full_rect = full_rect.union(lbl_rect);
            }
        },
    );
    let allocated = full_rect.union(inner.response.rect);
    let now = ui.input(|i| i.time);
    let badge_id = egui::Id::new(("m3e_vol_pct_badge", ui.id()));
    let (last_vol, mut wheel_until) = ui
        .ctx()
        .data(|d| d.get_temp::<(f32, f64)>(badge_id))
        .unwrap_or((vol, f64::NEG_INFINITY));
    let pointer_inside = ui.rect_contains_pointer(allocated);
    if (vol - last_vol).abs() > 0.001 && (pointer_inside || hovered_or_dragged) {
        wheel_until = now + 0.9;
    }
    ui.ctx()
        .data_mut(|d| d.insert_temp(badge_id, (vol, wheel_until)));
    if !layout.show_pct && (hovered_or_dragged || now < wheel_until) {
        let anchor = if tip_anchor.is_positive() { tip_anchor } else { allocated };
        m3e_upward_tooltip_styled(ui.ctx(), anchor, &pct_text, palette, true);
        if now < wheel_until && !hovered_or_dragged {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs_f64((wheel_until - now).max(0.016)));
        }
    }
    if let Some(vw) = volume_wheel {
        vw.rect_target(ui, allocated);
    }
    (next_volume, allocated)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Id, LayerId, Order};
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
    fn upward_tooltip_uses_borderless_dark_tonal_surface() {
        let ctx = egui::Context::default();
        let pal = test_palette();
        let anchor = Rect::from_min_size(pos2(120.0, 200.0), vec2(40.0, 32.0));
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(600.0, 400.0))),
                ..Default::default()
            },
            |ctx| {
                let _ = m3e_upward_tooltip_styled(ctx, anchor, "Focus View (F)", &pal, false);
            },
        );
        let has_tonal_bg = out.shapes.iter().any(|cs| {
            matches!(&cs.shape, Shape::Rect(r) if r.fill == pal.surface_container_highest)
        });
        let has_outline = out.shapes.iter().any(|cs| {
            matches!(&cs.shape, Shape::Rect(r) if !r.stroke.is_empty())
        });
        let has_inverse_flash = out.shapes.iter().any(|cs| {
            matches!(&cs.shape, Shape::Rect(r) if r.fill == pal.inverse_surface)
        });
        assert!(has_tonal_bg, "tooltip must use surface_container_highest background");
        assert!(!has_outline, "tooltip must have zero border stroke");
        assert!(!has_inverse_flash, "tooltip must not flash inverse_surface");
    }

    #[test]
    fn squircle_button_uses_one_opaque_state_fill() {
        let ctx = egui::Context::default();
        let palette = test_palette();
        let mut state = SquircleToggleState::default();
        let mut step = |events| {
            let mut rect = Rect::NOTHING;
            let mut alpha = 0.0;
            let frame = ctx.run(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let (response, _) = m3e_squircle_icon_button(
                            ui,
                            false,
                            vec2(40.0, 40.0),
                            &palette,
                            M3eMotionPreset::Expressive,
                            &mut state,
                            |_, _, _| {},
                        );
                        rect = response.rect;
                        alpha = m3e_state_layer_alpha(&response);
                    });
                },
            );
            let fills: Vec<_> = frame
                .shapes
                .iter()
                .filter_map(|entry| match &entry.shape {
                    Shape::Rect(shape) if shape.rect == rect => Some(shape.fill),
                    _ => None,
                })
                .collect();
            assert_eq!(
                fills,
                [mix_rgb(
                    palette.surface_container_high,
                    palette.on_surface_variant,
                    alpha
                )]
            );
            assert!(fills[0].is_opaque());
            (rect.center(), alpha)
        };
        let (center, rest) = step(Vec::new());
        assert_eq!(rest, 0.0);
        let (_, hover) = step(vec![egui::Event::PointerMoved(center)]);
        assert_eq!(hover, 0.08);
        let (_, press) = step(vec![egui::Event::PointerButton {
            pos: center,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        }]);
        assert_eq!(press, 0.10);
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
            active_out.shapes.iter().any(|cs| matches!(
                cs.shape,
                Shape::Circle(ref c) if (c.radius - 16.0).abs() < 0.1 && c.fill == palette.primary_container
            )),
            "active buffer loader must draw contained primary_container circle"
        );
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
                    false,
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
                        false,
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
    fn wavy_seekbar_activates_during_playback_and_settles_to_zero_when_paused() {
        let mut state = SeekbarSpringState::new();
        for _ in 0..45 {
            state.step(false, false, true, 1.0 / 60.0);
        }
        assert!(state.wave_amp_spring.value > 0.9);
        assert!(state.wave_phase > 0.0);

        let mut settled = false;
        for _ in 0..120 {
            if !state.step(false, false, false, 1.0 / 60.0) {
                settled = true;
                break;
            }
        }
        assert!(settled, "wave_amp_spring must settle when paused");
        assert_eq!(state.wave_amp_spring.value, 0.0);
        assert!(!state.step(false, false, false, 1.0 / 60.0));

        // Render playing seekbar with active wave -> emits Path/Line shape.
        let ctx = egui::Context::default();
        let palette = test_palette();
        let mut playing_state = SeekbarSpringState::new();
        playing_state.wave_amp_spring.snap(1.0);
        let out = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let res = m3e_expressive_seekbar(
                    ui,
                    0.5,
                    180.0,
                    true,
                    &palette,
                    M3eMotionPreset::Expressive,
                    &mut playing_state,
                );
                assert!(!res.needs_repaint || playing_state.wave_amp_spring.value > 0.9);
            });
        });
        assert!(
            out.shapes.iter().any(|cs| matches!(cs.shape, Shape::Path(_))),
            "playing wavy seekbar must emit a sinusoidal Path shape"
        );
    }

    #[test]
    fn seekbar_wave_coasts_smoothly_on_pause_and_settles_to_zero_repaint() {
        let mut state = SeekbarSpringState::new();
        state.wave_amp_spring.snap(1.0);
        let dt = 1.0 / 60.0;

        let p0 = state.wave_phase;
        let rep_early = state.step(false, false, false, dt);
        assert!(rep_early);
        let early_delta = state.wave_phase - p0;
        let early_amp = state.wave_amp_spring.value;
        assert!(early_delta > 0.0, "wave_phase must coast forward immediately on pause");
        assert!(early_amp < 1.0 && early_amp > 0.85, "expected smooth coast-down, got {early_amp}");

        for _ in 0..14 {
            state.step(false, false, false, dt);
        }
        let p_mid = state.wave_phase;
        state.step(false, false, false, dt);
        let late_delta = (state.wave_phase - p_mid).rem_euclid(TAU);
        assert!(
            late_delta > 0.0 && late_delta < early_delta,
            "coast velocity must decelerate smoothly: early={early_delta}, late={late_delta}"
        );

        let mut settled = false;
        for _ in 0..120 {
            if !state.step(false, false, false, dt) {
                settled = true;
                break;
            }
        }
        assert!(settled, "paused coasting seekbar must settle to needs_repaint == false");
        assert_eq!(state.wave_amp_spring.value, 0.0);
        let settled_phase = state.wave_phase;
        assert!(!state.step(false, false, false, dt));
        assert_eq!(state.wave_phase, settled_phase, "phase must freeze once settled");
    }

    #[test]
    fn button_group_width_sum_invariant_and_zero_idle_settle() {
        let mut state: ButtonGroupState<4> = ButtonGroupState::default();
        // First step with !synced must snap select_springs and report false.
        assert!(!state.step(
            [false, false, false, false],
            [true, false, true, false],
            M3eMotionPreset::Expressive,
            1.0 / 60.0,
        ));
        let sum_settled: f32 = state.width_factors().iter().sum();
        assert!((sum_settled - 4.0).abs() < 1e-4, "sum={sum_settled}");

        // Press button 1 -> it expands, siblings compress, sum remains 4.0.
        for _ in 0..30 {
            state.step(
                [false, true, false, false],
                [true, false, true, false],
                M3eMotionPreset::Expressive,
                1.0 / 60.0,
            );
            let f = state.width_factors();
            let sum: f32 = f.iter().sum();
            assert!((sum - 4.0).abs() < 1e-4, "mid-spring sum={sum}");
        }
        let factors = state.width_factors();
        assert!(factors[1] > factors[3]);

        // Release -> settles cleanly to false.
        let mut settled = false;
        for _ in 0..180 {
            if !state.step(
                [false, false, false, false],
                [true, false, true, false],
                M3eMotionPreset::Expressive,
                1.0 / 60.0,
            ) {
                settled = true;
                break;
            }
        }
        assert!(settled);
        assert!(!state.step(
            [false, false, false, false],
            [true, false, true, false],
            M3eMotionPreset::Expressive,
            1.0 / 60.0,
        ));

        let ctx = egui::Context::default();
        let palette = test_palette();
        let mut t_state = TransportGroupState::new([false, true, false], M3eMotionPreset::Expressive);
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let t_out = m3e_transport_button_group(
                    ui,
                    true,
                    40.0,
                    &palette,
                    M3eMotionPreset::Expressive,
                    &mut t_state,
                );
                assert!(!t_out.needs_repaint);
            });
        });
    }

    #[test]
    fn expressive_switch_settles_to_zero_repaint() {
        let mut sw_init = ExpressiveSwitchState::new(true, M3eMotionPreset::Standard);
        assert!(!sw_init.step(true, false, M3eMotionPreset::Standard, 1.0 / 60.0));
        assert_eq!(sw_init.toggle_spring.value, 1.0);

        let mut sw = ExpressiveSwitchState::default();
        assert!(!sw.step(true, false, M3eMotionPreset::Expressive, 1.0 / 60.0));
        assert_eq!(sw.toggle_spring.value, 1.0);

        let mut sw_settled = false;
        for _ in 0..180 {
            if !sw.step(false, false, M3eMotionPreset::Expressive, 1.0 / 60.0) {
                sw_settled = true;
                break;
            }
        }
        assert!(sw_settled);
        assert_eq!(sw.toggle_spring.value, 0.0);

        let ctx = egui::Context::default();
        let palette = test_palette();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let (_, sw_repaint) = m3e_expressive_switch(
                    ui,
                    false,
                    &palette,
                    M3eMotionPreset::Expressive,
                    &mut sw,
                );
                assert!(!sw_repaint);
            });
        });
    }

    #[test]
    fn skeleton_rect_strict_idle_gate() {
        let ctx = egui::Context::default();
        let palette = test_palette();
        let rect = Rect::from_min_size(pos2(16.0, 16.0), vec2(120.0, 18.0));

        let idle_out = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                assert!(!m3e_skeleton_rect(
                    ui,
                    rect,
                    CornerRadius::same(8),
                    false,
                    &palette,
                ));
            });
        });
        assert!(!idle_out
            .shapes
            .iter()
            .any(|cs| matches!(cs.shape, Shape::Rect(ref r) if r.rect == rect)));

        let active_out = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                assert!(m3e_skeleton_rect(
                    ui,
                    rect,
                    CornerRadius::same(8),
                    true,
                    &palette,
                ));
            });
        });
        assert!(active_out
            .shapes
            .iter()
            .any(|cs| matches!(cs.shape, Shape::Rect(ref r) if r.rect == rect)));
    }

    #[test]
    fn nav_pill_tab_label_and_corner_radius_chips_settle_cleanly() {
        let ctx = egui::Context::default();
        let palette = test_palette();
        let mut tab = NavPillTabState::default();
        let mut picked_radius = None;

        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let rep = tab.step(true, M3eMotionPreset::Expressive, 1.0 / 60.0);
                let _r = m3e_nav_pill_tab_label(
                    ui,
                    IconKey::NavHomeOutline,
                    IconKey::NavHomeFilled,
                    "Đang phát",
                    None,
                    true,
                    tab.active_spring.value,
                    &palette,
                );
                assert!(!rep, "first synced frame must be settled");
                picked_radius = m3e_corner_radius_chips(ui, 28.0, &palette);
            });
        });
        assert!(picked_radius.is_none());
        assert!((tab.active_spring.value - 1.0).abs() < 1e-4);
    }

    #[test]
    fn upward_tooltip_rect_stays_above_anchor_and_clamped_inside_screen_rect() {
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));
        let anchor = Rect::from_min_size(pos2(1228.0, 740.0), vec2(40.0, 40.0));
        let tip = upward_tooltip_rect(screen, anchor, vec2(140.0, 28.0));
        assert!(tip.bottom() <= anchor.top() - 7.5);
        assert!(screen.shrink(8.0).contains_rect(tip), "tip {tip:?} leaked outside screen");
    }

    #[test]
    fn volume_slider_shows_floating_pct_badge_when_narrow_and_hovered() {
        let ctx = egui::Context::default();
        let palette = test_palette();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0));
        let run = |events| {
            let mut r = Rect::NOTHING;
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        ui.add_space(200.0);
                        let (_, rect) = m3e_pill_volume_slider_fit(ui, 0.72, &palette, 140.0, None);
                        r = rect;
                    });
                },
            );
            (out, r)
        };
        let (first, vol_rect) = run(Vec::new());
        let (out, _) = run(vec![egui::Event::PointerMoved(vol_rect.center())]);
        let has_badge = out.shapes.iter().any(|cs| {
            matches!(&cs.shape, Shape::Text(t) if t.galley.text() == "72%" && t.pos.y < vol_rect.top())
        });
        assert!(has_badge, "hovered volume slider must render 72% floating badge above slider");
        // Tooltip is centered on the thumb (past the 36+6 speaker), not the speaker+track union.
        let thumb_x = vol_rect.left() + 42.0 + 64.0 * 0.72;
        let badge_x = out.shapes.iter().find_map(|cs| match &cs.shape {
            Shape::Text(t) if t.galley.text() == "72%" => Some(t.pos.x + t.galley.size().x * 0.5),
            _ => None,
        }).unwrap();
        assert!((badge_x - thumb_x).abs() < 3.0, "badge x {badge_x} vs thumb {thumb_x}");
        assert!(
            !first.shapes.iter().any(|cs| matches!(&cs.shape, Shape::Text(t) if t.galley.text() == "72%")),
            "idle volume slider must not paint an inline % readout"
        );
    }

    #[test]
    fn volume_slider_layout_never_overflows_and_hides_pct_first() {
        for avail in 0..=400 {
            let avail_w = avail as f32;
            if let Some(layout) = compute_volume_slider_layout(avail_w) {
                assert!(
                    layout.total_w <= avail_w + 0.01,
                    "layout {layout:?} overflowed avail_w={avail_w}"
                );
            }
        }
        // Below speaker + 64px bar the track hides; the bar never shrinks.
        let tight = compute_volume_slider_layout(100.0).unwrap();
        assert!(!tight.show_pct);
        assert_eq!(tight.bar_w, 0.0);
        // Ultra-tight width collapses to speaker mute toggle only.
        let tiny = compute_volume_slider_layout(40.0).unwrap();
        assert!(!tiny.show_pct);
        assert_eq!(tiny.bar_w, 0.0);
        // Any width >= 106 (Queue open or closed) yields the same 64px bar.
        for avail in [106.0, 140.0, 220.0, 400.0] {
            let wide = compute_volume_slider_layout(avail).unwrap();
            assert!(!wide.show_pct);
            assert_eq!(wide.bar_w, 64.0);
            assert_eq!(wide.total_w, 106.0);
        }
    }

    #[test]
    fn corner_radius_chips_render_distinct_ascending_preview_radii() {
        let ctx = egui::Context::default();
        let palette = test_palette();
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 120.0))),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = m3e_corner_radius_chips(ui, 28.0, &palette);
                });
            },
        );
        let mut fills: Vec<(f32, u8)> = out
            .shapes
            .iter()
            .filter_map(|cs| match &cs.shape {
                Shape::Rect(r) if (r.rect.height() - 44.0).abs() < 0.5 && r.stroke == Stroke::NONE => {
                    Some((r.rect.left(), r.corner_radius.nw))
                }
                _ => None,
            })
            .collect();
        fills.sort_by(|a, b| a.0.total_cmp(&b.0));
        assert_eq!(fills.len(), 3, "expected 3 chip fill rects");
        let [(_, r0), (_, r1), (_, r2)] = [fills[0], fills[1], fills[2]];
        assert!(r0 < r1 && r1 < r2 && r2 <= 22, "radii must strictly ascend <= 22: {r0}, {r1}, {r2}");
        assert_eq!((r0, r1, r2), (8, 14, 22));

        let selected_stroke_r = out
            .shapes
            .iter()
            .find_map(|cs| match &cs.shape {
                Shape::Rect(r) if (r.rect.height() - 44.0).abs() < 0.5 && r.stroke.width > 0.0 => {
                    Some(r.corner_radius.nw)
                }
                _ => None,
            })
            .expect("selected 28px chip must draw outline stroke");
        assert_eq!(selected_stroke_r, r1);
    }

    #[test]
    fn seekbar_and_volume_slider_register_wheel_targets() {
        use std::collections::VecDeque;
        use crate::ui::seek_wheel::SeekWheel;
        use crate::ui::volume_wheel::{DEFAULT_STEP, VolumeWheel, per_px};

        let ctx = egui::Context::default();
        let palette = test_palette();
        let mut seek_state = SeekbarSpringState::new();
        let mut seek_wheel = SeekWheel::default();
        let mut volume_wheel = VolumeWheel::default();
        let mut seek_rect = Rect::NOTHING;
        let mut vol_rect = Rect::NOTHING;

        let screen = Rect::from_min_size(Pos2::ZERO, vec2(600.0, 200.0));
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let s_out = m3e_expressive_seekbar(
                        ui,
                        0.4,
                        200.0,
                        false,
                        &palette,
                        M3eMotionPreset::Expressive,
                        &mut seek_state,
                    );
                    seek_rect = s_out.response.rect;
                    ui.horizontal(|ui| {
                        let start = ui.cursor().min;
                        let _ = m3e_pill_volume_slider(
                            ui,
                            0.5,
                            &palette,
                            80.0,
                            Some(&mut volume_wheel),
                        );
                        vol_rect = Rect::from_min_size(start, vec2(120.0, 26.0));
                    });
                });
            },
        );

        // Hover seekbar -> SeekWheel dispatches +5s on 1 wheel notch.
        let seek_pos = seek_rect.center();
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                events: vec![egui::Event::PointerMoved(seek_pos)],
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let s_out = m3e_expressive_seekbar(
                        ui,
                        0.4,
                        200.0,
                        false,
                        &palette,
                        M3eMotionPreset::Expressive,
                        &mut seek_state,
                    );
                    seek_wheel.hover(&s_out.response);
                });
            },
        );
        assert!(seek_wheel.is_over());
        let mut events = vec![egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: vec2(0.0, 1.0),
            modifiers: egui::Modifiers::NONE,
        }];
        let mut phases = VecDeque::from([egui::TouchPhase::Move]);
        assert!(seek_wheel.take(&mut events, &mut phases, 1.0, Some(seek_pos), 80.0, 200.0));
        assert_eq!(seek_wheel.target(), Some(85.0));

        // Hover volume slider -> VolumeWheel dispatches +5% on 1 wheel notch.
        let vol_pos = vol_rect.center();
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                events: vec![egui::Event::PointerMoved(vol_pos)],
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = m3e_expressive_seekbar(
                        ui,
                        0.4,
                        200.0,
                        false,
                        &palette,
                        M3eMotionPreset::Expressive,
                        &mut seek_state,
                    );
                    ui.horizontal(|ui| {
                        let _ = m3e_pill_volume_slider(
                            ui,
                            0.5,
                            &palette,
                            80.0,
                            Some(&mut volume_wheel),
                        );
                    });
                });
            },
        );
        let mut v_events = vec![egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: vec2(0.0, 1.0),
            modifiers: egui::Modifiers::NONE,
        }];
        let mut v_phases = VecDeque::from([egui::TouchPhase::Move]);
        let (delta, consumed) = volume_wheel.take(
            &mut v_events,
            &mut v_phases,
            1.0,
            Some(vol_pos),
            &[],
            per_px(DEFAULT_STEP),
        );
        assert!(consumed);
        assert!((delta - 0.05).abs() < 1e-4, "expected +0.05 volume delta, got {delta}");
    }

    #[test]
    fn concentric_radius_subtracts_padding_and_clamps_to_zero() {
        assert!((concentric_radius(30.0, 8.0) - 22.0).abs() < f32::EPSILON);
        assert!((concentric_radius(22.0, 10.0) - 12.0).abs() < f32::EPSILON);
        assert!((concentric_radius(8.0, 14.0) - 0.0).abs() < f32::EPSILON);
        assert_eq!(concentric_corner_radius(24.0, 8.0), CornerRadius::same(16));
    }

    #[test]
    fn seekbar_bubble_clears_transport_and_screen_edges() {
        let screen = Rect::from_min_size(pos2(4.0, 3.0), vec2(400.0, 160.0));
        let size = vec2(48.0, 44.0);
        for (row_top, expect_above) in [(78.0, true), (12.0, false)] {
            let transport = Rect::from_min_size(pos2(54.0, row_top), vec2(244.0, 44.0));
            let handle_y = transport.bottom() + 16.0;
            for x in [screen.left(), transport.center().x, screen.right()] {
                let handle = Rect::from_center_size(pos2(x, handle_y), vec2(0.0, 20.0));
                for prefer_below in [false, true] {
                    let bubble = seekbar_bubble_rect(
                        screen,
                        handle,
                        size,
                        Some(transport.top()),
                        prefer_below,
                        0.0,
                    )
                    .expect("one side of the seekbar has room for a preview");
                    assert_eq!(bubble.size(), size);
                    assert!(screen.contains_rect(bubble));
                    assert!(!bubble.intersects(transport));
                    if expect_above {
                        assert!(bubble.bottom() < transport.top());
                    } else if x == transport.center().x {
                        assert!(bubble.top() > handle.bottom());
                    }
                }
            }
        }
        let tiny = Rect::from_min_size(Pos2::ZERO, vec2(47.0, 43.0));
        assert!(seekbar_bubble_rect(tiny, tiny, size, None, false, 0.0).is_none());
    }

    #[test]
    fn seekbar_with_timestamps_reserves_unclipped_width_for_hmmss() {
        let ctx = egui::Context::default();
        let palette = test_palette();
        let mut state = SeekbarSpringState::new();
        let mut seek_wheel = crate::ui::seek_wheel::SeekWheel::default();
        let mut player_actions = crate::ui::state::PlayerBarActions::default();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(600.0, 120.0));
        let mut host_rect = Rect::NOTHING;

        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.allocate_ui_with_layout(
                        vec2(460.0, 32.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            host_rect = ui.available_rect_before_wrap();
                            let _ = m3e_seekbar_with_timestamps(
                                ui,
                                4_325_000,
                                41_616_000,
                                true,
                                &palette,
                                M3eMotionPreset::Expressive,
                                &mut state,
                                &mut seek_wheel,
                                &mut player_actions,
                            );
                        },
                    );
                });
            },
        );

        fn find_text_rect(shape: &Shape, needle: &str) -> Option<(Rect, usize)> {
            match shape {
                Shape::Text(ts) if ts.galley.job.text == needle => Some((
                    Rect::from_min_size(ts.pos, ts.galley.size()),
                    ts.galley.rows.len(),
                )),
                Shape::Vec(children) => children.iter().find_map(|c| find_text_rect(c, needle)),
                _ => None,
            }
        }
        let (pos_r, pos_rows) = out
            .shapes
            .iter()
            .find_map(|cs| find_text_rect(&cs.shape, "1:12:05"))
            .expect("1:12:05 timestamp must render");
        let (dur_r, dur_rows) = out
            .shapes
            .iter()
            .find_map(|cs| find_text_rect(&cs.shape, "11:33:36"))
            .expect("11:33:36 timestamp must render");
        assert_eq!(pos_rows, 1);
        assert_eq!(dur_rows, 1);
        assert!(pos_r.left() >= host_rect.left() - 1.0);
        assert!(dur_r.right() <= host_rect.right() + 1.0);
        assert!(pos_r.right() + 20.0 < dur_r.left());
    }

    #[test]
    fn nav_indicator_spring_stretches_during_slide_and_settles() {
        let mut ind = NavIndicatorSpring::default();
        // First frame snaps to initial tab bounds with alpha == 1.0 and zero repaint.
        assert!(!ind.step(Some((100.0, 180.0)), M3eMotionPreset::Expressive, 0.016));
        assert!((ind.left.value - 100.0).abs() < 0.01);
        assert!((ind.right.value - 180.0).abs() < 0.01);
        assert!((ind.alpha.value - 1.0).abs() < 0.01);

        // Slide right to a same-width tab (220..300): leading right edge outpaces trailing left edge.
        let mut max_width = 80.0_f32;
        let mut settled = false;
        for _ in 0..120 {
            let needs = ind.step(Some((220.0, 300.0)), M3eMotionPreset::Expressive, 0.016);
            max_width = max_width.max(ind.right.value - ind.left.value);
            if !needs {
                settled = true;
                break;
            }
        }
        assert!(
            max_width > 82.0,
            "expected liquid stretch > 82.0 during slide, got {max_width}"
        );
        assert!(settled, "NavIndicatorSpring must settle to step() == false");
        assert!((ind.left.value - 220.0).abs() < 0.01);
        assert!((ind.right.value - 300.0).abs() < 0.01);
        assert!(!ind.step(Some((220.0, 300.0)), M3eMotionPreset::Expressive, 0.016));

        // Passing None fades alpha to 0.0 while keeping left/right in place, then settles.
        let mut alpha_settled = false;
        for _ in 0..120 {
            if !ind.step(None, M3eMotionPreset::Expressive, 0.016) {
                alpha_settled = true;
                break;
            }
        }
        assert!(alpha_settled);
        assert!((ind.alpha.value - 0.0).abs() < 0.01);
        assert!((ind.left.value - 220.0).abs() < 0.01);
        assert!((ind.right.value - 300.0).abs() < 0.01);
    }

    #[test]
    fn pill_volume_slider_keeps_ltr_order_inside_rtl_container() {
        let ctx = egui::Context::default();
        let palette = test_palette();
        let mut vw = crate::ui::volume_wheel::VolumeWheel::default();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(400.0, 80.0));
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let _ = m3e_pill_volume_slider(ui, 0.5, &palette, 80.0, Some(&mut vw));
                    });
                });
            },
        );
        fn find_pct_x(shape: &Shape) -> Option<f32> {
            match shape {
                Shape::Text(ts) if ts.galley.job.text == "50%" => Some(ts.pos.x),
                Shape::Vec(v) => v.iter().find_map(find_pct_x),
                _ => None,
            }
        }
        let pct_x = out
            .shapes
            .iter()
            .find_map(|cs| find_pct_x(&cs.shape))
            .expect("50% label must render");
        // In RTL container on 400px screen, '%' label must still be rightmost inside the slider.
        assert!(pct_x > 340.0, "expected '%' on the right in LTR order, got {pct_x}");
    }

    #[test]
    fn skeleton_repaint_is_gated_by_viewport_minimization() {
        use std::time::Duration;

        let palette = test_palette();
        for minimized in [None, Some(false), Some(true)] {
            let ctx = egui::Context::default();
            let mut input = egui::RawInput { predicted_dt: 0.0, ..Default::default() };
            input.viewports.get_mut(&egui::ViewportId::ROOT).unwrap().minimized = minimized;
            // Warm up egui's own initial repaints before checking the widget's request.
            for _ in 0..3 {
                let _ = ctx.run(input.clone(), draw_test_panel);
            }
            let output = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let rect = Rect::from_min_size(ui.cursor().min, vec2(64.0, 24.0));
                    assert!(m3e_skeleton_rect_alpha(
                        ui, rect, CornerRadius::same(4), true, &palette, 1.0,
                    ));
                });
            });
            let expected = if minimized == Some(true) {
                Duration::MAX
            } else {
                Duration::from_millis(66)
            };
            assert_eq!(output.viewport_output[&egui::ViewportId::ROOT].repaint_delay, expected);
            assert!(ctx.data(|data| data
                .get_temp::<u64>(crate::ui::classic::widgets::skeleton_id())
                .is_some()));
        }
    }

    fn draw_test_panel(ctx: &egui::Context) {
        egui::CentralPanel::default().show(ctx, |_| {});
    }

    #[test]
    fn dynamic_button_groups_reuse_steady_state_buffers() {
        let options = [(0, "Alpha"), (1, "Bravo"), (2, "Charlie"), (3, "Delta")];
        let palette = test_palette();
        for draw_group in [m3e_standard_button_group::<u8>, m3e_connected_button_group::<u8>] {
            let ctx = egui::Context::default();
            let mut state = DynamicButtonGroupState::default();
            let frame = |state: &mut DynamicButtonGroupState, active| {
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(180.0, 300.0))),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            draw_group(
                                ui, "buffers", &options, active, 32.0, &palette,
                                M3eMotionPreset::Expressive, state,
                            );
                        });
                    },
                );
            };
            let buffers = |state: &DynamicButtonGroupState| {
                [
                    (state.press_springs.as_ptr() as usize, state.press_springs.capacity()),
                    (state.select_springs.as_ptr() as usize, state.select_springs.capacity()),
                    (state.last_pressed.as_ptr() as usize, state.last_pressed.capacity()),
                    (state.selected_buf.as_ptr() as usize, state.selected_buf.capacity()),
                    (state.now_pressed_buf.as_ptr() as usize, state.now_pressed_buf.capacity()),
                    (state.factors_buf.as_ptr() as usize, state.factors_buf.capacity()),
                    (state.galleys.as_ptr() as usize, state.galleys.capacity()),
                    (state.base_widths.as_ptr() as usize, state.base_widths.capacity()),
                    (state.rows.as_ptr() as usize, state.rows.capacity()),
                    (state.widths.as_ptr() as usize, state.widths.capacity()),
                ]
            };
            frame(&mut state, 0);
            let warm = buffers(&state);
            for active in 0..4 {
                state.last_pressed[0] = true;
                frame(&mut state, active);
                assert!(!state.last_pressed[0]);
                assert_eq!(buffers(&state), warm);
            }
        }
    }

    #[test]
    fn standard_button_group_widens_active_by_15_percent_and_squishes_neighbors() {
        let widths = |base: &[f32], factors: &[f32]| {
            let mut widths = Vec::new();
            standard_button_group_widths(base, factors, &mut widths);
            widths
        };
        let mid = widths(&[100.0, 100.0, 100.0], &[0.0, 1.0, 0.0]);
        assert!((mid[1] - 115.0).abs() < 1e-4);
        assert!((mid[0] - 92.5).abs() < 1e-4);
        assert!((mid[2] - 92.5).abs() < 1e-4);
        assert!((mid.iter().sum::<f32>() - 300.0).abs() < 1e-4);

        let edge = widths(&[100.0, 100.0, 100.0], &[1.0, 0.0, 0.0]);
        assert!((edge[0] - 115.0).abs() < 1e-4);
        assert!((edge[1] - 85.0).abs() < 1e-4);
        assert!((edge[2] - 100.0).abs() < 1e-4);
        assert!((edge.iter().sum::<f32>() - 300.0).abs() < 1e-4);

        let clamped = widths(&[200.0, 30.0, 100.0], &[1.0, 0.0, 0.0]);
        assert!((clamped[1] - 21.6).abs() < 1e-3);
        assert!((clamped[0] - 208.4).abs() < 1e-3);
        assert!((clamped.iter().sum::<f32>() - 330.0).abs() < 1e-3);

        let ctx = egui::Context::default();
        let palette = test_palette();
        let options = [(0_u8, "Alpha"), (1_u8, "Bravo"), (2_u8, "Charlie"), (3_u8, "Delta")];
        let mut state = DynamicButtonGroupState::default();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(720.0, 120.0));

        let collect_pill_rects = |shapes: &[egui::epaint::ClippedShape]| -> Vec<(Rect, CornerRadius, Color32)> {
            shapes
                .iter()
                .filter_map(|cs| match &cs.shape {
                    Shape::Rect(r)
                        if (r.rect.height() - 32.0).abs() < 0.5
                            && (r.fill == palette.primary || r.fill == palette.surface_container_high) =>
                    {
                        Some((r.rect, r.corner_radius, r.fill))
                    }
                    _ => None,
                })
                .collect()
        };

        let out_first = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let (picked, rep) = m3e_standard_button_group(
                        ui,
                        "std_test",
                        &options,
                        0_u8,
                        32.0,
                        &palette,
                        M3eMotionPreset::Expressive,
                        &mut state,
                    );
                    assert!(picked.is_none());
                    assert!(!rep, "first synced frame must settle immediately");
                });
            },
        );
        let rects_0 = collect_pill_rects(&out_first.shapes);
        assert_eq!(rects_0.len(), 4);
        let base_delta_w = rects_0[3].0.width();
        let base_charlie_w = rects_0[2].0.width();
        let sum_0: f32 = rects_0.iter().map(|(r, _, _)| r.width()).sum();
        assert!((rects_0[1].0.left() - rects_0[0].0.right() - STANDARD_BUTTON_GROUP_GAP).abs() < 0.1);
        assert!((rects_0[2].0.left() - rects_0[1].0.right() - STANDARD_BUTTON_GROUP_GAP).abs() < 0.1);

        // Switch active to option 3 ("Delta") -> animates, then settles +15% wider while squishing "Charlie".
        let mut saw_repaint = false;
        let mut last_shapes = Vec::new();
        for _ in 0..180 {
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    predicted_dt: 1.0 / 60.0,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let (_, rep) = m3e_standard_button_group(
                            ui,
                            "std_test",
                            &options,
                            3_u8,
                            32.0,
                            &palette,
                            M3eMotionPreset::Expressive,
                            &mut state,
                        );
                        saw_repaint |= rep;
                    });
                },
            );
            last_shapes = out.shapes;
            if state.select_springs.iter().all(|s| s.is_settled()) {
                break;
            }
        }
        assert!(saw_repaint);
        let rects_3 = collect_pill_rects(&last_shapes);
        assert_eq!(rects_3.len(), 4);
        let sum_3: f32 = rects_3.iter().map(|(r, _, _)| r.width()).sum();
        assert!((sum_3 - sum_0).abs() < 0.1, "row width sum must remain constant: {sum_0} vs {sum_3}");
        assert!(
            ((rects_3[3].0.width() / base_delta_w) - 1.15).abs() < 0.01,
            "active pill must widen by +15% ({} -> {})",
            base_delta_w,
            rects_3[3].0.width()
        );
        assert!(
            rects_3[2].0.width() < base_charlie_w - 1.0,
            "adjacent neighbor must squish ({} -> {})",
            base_charlie_w,
            rects_3[2].0.width()
        );
        assert_eq!(rects_3[3].2, palette.primary);
        assert_eq!(rects_3[2].2, palette.surface_container_high);
        assert_eq!(rects_3[3].1, CornerRadius::same(9));
        assert_eq!(rects_3[2].1, CornerRadius::same(16));
    }

    #[test]
    fn connected_button_group_has_2px_gaps_and_morphs_active_corners_to_full_pill() {
        let ctx = egui::Context::default();
        let palette = test_palette();
        let options = [(0_u8, "Warm"), (1_u8, "Tonal"), (2_u8, "Rice")];
        let mut state = DynamicButtonGroupState::default();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(440.0, 100.0));
        let mut avail_w = 0.0_f32;

        let extract_segments = |shapes: &[egui::epaint::ClippedShape]| -> Vec<(Rect, CornerRadius, Color32)> {
            shapes
                .iter()
                .filter_map(|cs| match &cs.shape {
                    Shape::Rect(r)
                        if (r.rect.height() - 36.0).abs() < 0.5
                            && (r.fill == palette.primary || r.fill == palette.surface_container_high) =>
                    {
                        Some((r.rect, r.corner_radius, r.fill))
                    }
                    _ => None,
                })
                .collect()
        };

        let out_1 = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    avail_w = ui.available_width();
                    let (picked, rep) = m3e_connected_button_group(
                        ui,
                        "conn_test",
                        &options,
                        1_u8,
                        36.0,
                        &palette,
                        M3eMotionPreset::Expressive,
                        &mut state,
                    );
                    assert!(picked.is_none());
                    assert!(!rep);
                });
            },
        );
        let segs = extract_segments(&out_1.shapes);
        assert_eq!(segs.len(), 3);
        assert!((segs[1].0.left() - segs[0].0.right() - CONNECTED_BUTTON_GROUP_GAP).abs() < 0.1);
        assert!((segs[2].0.left() - segs[1].0.right() - CONNECTED_BUTTON_GROUP_GAP).abs() < 0.1);
        assert!((segs[2].0.right() - segs[0].0.left() - avail_w).abs() < 0.5);
        assert_eq!(
            segs[0].1,
            CornerRadius {
                nw: 18,
                sw: 18,
                ne: 8,
                se: 8
            }
        );
        assert_eq!(segs[1].1, CornerRadius::same(18));
        assert_eq!(
            segs[2].1,
            CornerRadius {
                nw: 8,
                sw: 8,
                ne: 18,
                se: 18
            }
        );
        assert!(
            (segs[1].0.width() - segs[0].0.width()).abs() < 0.1
                && (segs[2].0.width() - segs[0].0.width()).abs() < 0.1,
            "connected button group must have zero neighbor squish: {:?}",
            segs.iter().map(|s| s.0.width()).collect::<Vec<_>>()
        );

        // Switch to segment 2 and verify the first selection returns to 8 px,
        // with zero width displacement across all neighbors.
        let mut last_shapes = Vec::new();
        for _ in 0..180 {
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    predicted_dt: 1.0 / 60.0,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let _ = m3e_connected_button_group(
                            ui,
                            "conn_test",
                            &options,
                            2_u8,
                            36.0,
                            &palette,
                            M3eMotionPreset::Expressive,
                            &mut state,
                        );
                    });
                },
            );
            last_shapes = out.shapes;
            if state.select_springs.iter().all(|s| s.is_settled()) {
                break;
            }
        }
        let segs_2 = extract_segments(&last_shapes);
        assert_eq!(segs_2.len(), 3);
        assert_eq!(segs_2[1].1, CornerRadius::same(8));
        assert_eq!(segs_2[2].1, CornerRadius::same(18));
        assert!(
            (segs_2[2].0.width() - segs[0].0.width()).abs() < 0.1
                && (segs_2[1].0.width() - segs[1].0.width()).abs() < 0.1,
            "connected button group widths must stay unchanged after active switch"
        );
    }

    #[test]
    fn filter_chips_and_stationary_tabs_morph_selection_without_moving_neighbors() {
        for (chips, is_dark) in [(true, true), (true, false), (false, true), (false, false)] {
            let height = 34.0;
            let ctx = egui::Context::default();
            let palette = super::super::color::palette_for_preset(
                super::super::color::M3eColorPreset::Emerald,
                bong::config::M3eColorScheme::Expressive,
                bong::config::M3eContrast::Standard,
                is_dark,
            );
            assert!(super::super::color::contrast_ratio(palette.on_primary, palette.primary) >= 4.5);
            let mut state = DynamicButtonGroupState::default();
            let options = [(0, "Pop"), (1, "Rock"), (2, "Electronic")];
            let mut render = |active| {
                let mut repaint = false;
                let frame = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(150.0, 120.0))),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            let motion = M3eMotionPreset::Expressive;
                            let (_, moving) = if chips {
                                m3e_filter_chips(ui, "test", &options, active, &palette, motion, &mut state)
                            } else {
                                m3e_stationary_pill_tabs(
                                    ui, "test", &options, active, height, &palette, motion, &mut state,
                                )
                            };
                            repaint = moving;
                        });
                    },
                );
                let buttons: Vec<_> = frame.shapes.into_iter().filter_map(|entry| match entry.shape {
                    Shape::Rect(r) if r.rect.height() == height => {
                        assert_eq!(r.fill.a(), 255);
                        assert!(r.stroke.is_empty());
                        Some((r.rect, r.corner_radius.nw, r.fill))
                    }
                    _ => None,
                }).collect();
                (buttons, repaint)
            };

            let (initial, moving) = render(0);
            let full = (height * 0.5) as u8;
            assert!(!moving);
            assert_eq!(initial.len(), 3);
            // Row 1 = [Pop, Rock] connected (inner seam 5px), row 2 = [Electronic] full pill.
            assert_eq!([initial[0].1, initial[1].1, initial[2].1], [full, 5, full]);
            assert_eq!(initial[0].2, palette.primary);
            assert_eq!(initial[1].2, palette.surface_container_high);
            assert_eq!(initial[1].0.left() - initial[0].0.right(), 2.0);
            assert_eq!(initial[2].0.top() - initial[0].0.bottom(), 6.0);
            let mut saw_intermediate = false;
            for _ in 0..120 {
                let (buttons, moving) = render(1);
                assert!(buttons.iter().zip(&initial).all(|(current, original)| current.0 == original.0));
                saw_intermediate |= (6..full).contains(&buttons[1].1)
                    && buttons[1].2 != palette.primary
                    && buttons[1].2 != palette.surface_container_high;
                if !moving {
                    break;
                }
            }
            assert!(saw_intermediate);
            let (settled, moving) = render(1);
            assert!(!moving);
            assert_eq!([settled[0].1, settled[1].1, settled[2].1], [full, full, full]);
            assert_eq!(settled[1].2, palette.primary);
        }
    }

    #[test]
    fn standard_button_group_wraps_into_two_balanced_rows_at_narrow_drawer_width_with_parity() {
        let ctx = egui::Context::default();
        crate::ui::fonts::install_m3e_fonts(&ctx, false, bong::config::M3eFontPairing::Rounded);
        let palette = test_palette();
        let options = [
            (0_u8, "Editorial"),
            (1_u8, "Tension"),
            (2_u8, "Gallery"),
            (3_u8, "Minimal"),
            (4_u8, "Flow"),
        ];
        let mut state = DynamicButtonGroupState::default();
        // Matches 310 px M3E Studio inner group width (~260 px).
        let narrow = Rect::from_min_size(Pos2::ZERO, vec2(276.0, 160.0));

        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(narrow),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = m3e_standard_button_group(
                        ui,
                        "std_two_rows",
                        &options,
                        0_u8,
                        30.0,
                        &palette,
                        M3eMotionPreset::Expressive,
                        &mut state,
                    );
                });
            },
        );
        let pill_rects: Vec<Rect> = out
            .shapes
            .iter()
            .filter_map(|cs| match &cs.shape {
                Shape::Rect(r)
                    if (r.rect.height() - 30.0).abs() < 0.5
                        && (r.fill == palette.primary || r.fill == palette.surface_container_high) =>
                {
                    Some(r.rect)
                }
                _ => None,
            })
            .collect();
        assert_eq!(pill_rects.len(), 5);
        let mut row_tops: Vec<f32> = Vec::new();
        for r in &pill_rects {
            assert!(
                r.left() >= narrow.left() && r.right() <= narrow.right() + 0.5,
                "wrapped pill {r:?} overflowed narrow drawer {narrow:?}"
            );
            if !row_tops.iter().any(|&y| (y - r.top()).abs() < 0.5) {
                row_tops.push(r.top());
            }
        }
        assert_eq!(
            row_tops.len(),
            2,
            "expected 5 Backdrop Composition pills to wrap cleanly into 2 balanced rows, got {row_tops:?}"
        );

        // Same-frame hit/draw parity on click:
        let wide = Rect::from_min_size(Pos2::ZERO, vec2(600.0, 120.0));
        let mut click_state = DynamicButtonGroupState::default();
        let mut target_pt = Pos2::ZERO;
        let out0 = ctx.run(
            egui::RawInput {
                screen_rect: Some(wide),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = m3e_connected_button_group(
                        ui,
                        "conn_parity",
                        &[(0_u8, "Left"), (1_u8, "Right")],
                        0_u8,
                        36.0,
                        &palette,
                        M3eMotionPreset::Expressive,
                        &mut click_state,
                    );
                });
            },
        );
        for cs in &out0.shapes {
            if let Shape::Rect(r) = &cs.shape {
                if (r.rect.height() - 36.0).abs() < 0.5 && r.fill == palette.surface_container_high {
                    target_pt = r.rect.center();
                }
            }
        }
        assert_ne!(target_pt, Pos2::ZERO);
        let mut picked_click = None;
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(wide),
                events: vec![
                    egui::Event::PointerMoved(target_pt),
                    egui::Event::PointerButton {
                        pos: target_pt,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                    egui::Event::PointerButton {
                        pos: target_pt,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let (p, _) = m3e_connected_button_group(
                        ui,
                        "conn_parity",
                        &[(0_u8, "Left"), (1_u8, "Right")],
                        0_u8,
                        36.0,
                        &palette,
                        M3eMotionPreset::Expressive,
                        &mut click_state,
                    );
                    picked_click = p;
                });
            },
        );
        assert_eq!(picked_click, Some(1_u8));
    }

    #[test]
    fn connected_button_group_clips_and_truncates_narrow_labels_inside_bounds() {
        let ctx = egui::Context::default();
        let palette = test_palette();
        let mut state = DynamicButtonGroupState::default();
        let tight = Rect::from_min_size(Pos2::ZERO, vec2(146.0, 80.0));
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(tight),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        ui.set_max_width(130.0);
                        let _ = m3e_connected_button_group(
                            ui,
                            "conn_tight",
                            &[(0_u8, "Up Next (999)"), (1_u8, "Liked (999)")],
                            0_u8,
                            36.0,
                            &palette,
                            M3eMotionPreset::Expressive,
                            &mut state,
                        );
                    });
            },
        );

        let mut seg_rects = Vec::new();
        let mut text_rects = Vec::new();
        fn collect(shape: &Shape, segs: &mut Vec<Rect>, texts: &mut Vec<Rect>) {
            match shape {
                Shape::Rect(r) if (r.rect.height() - 36.0).abs() < 0.5 => segs.push(r.rect),
                Shape::Text(t) => texts.push(Rect::from_min_size(t.pos, t.galley.size())),
                Shape::Vec(v) => {
                    for s in v {
                        collect(s, segs, texts);
                    }
                }
                _ => {}
            }
        }
        for cs in &out.shapes {
            collect(&cs.shape, &mut seg_rects, &mut text_rects);
        }
        seg_rects.sort_by(|a, b| a.left().total_cmp(&b.left()));
        text_rects.sort_by(|a, b| a.left().total_cmp(&b.left()));
        assert_eq!(seg_rects.len(), 2);
        assert_eq!(text_rects.len(), 2);
        for (seg, txt) in seg_rects.iter().zip(text_rects.iter()) {
            assert!(
                txt.left() >= seg.left() - 0.5 && txt.right() <= seg.right() + 0.5,
                "connected button group text {txt:?} overflowed segment {seg:?}"
            );
        }
    }

    #[test]
    fn m3e_v4_controls_match_exact_specs_for_loader_wavy_slider_and_chips() {
        assert!((LOADER_INNER_RATIO - (38.0 / 48.0)).abs() < 1e-6);
        assert_eq!(SEEKBAR_TRACK_HEIGHT, 4.5);
        assert_eq!(SEEKBAR_HANDLE_DRAG_W, 2.0);
        assert_eq!(WAVY_AMPLITUDE_PX, 3.0);
        assert_eq!(WAVY_WAVELENGTH_PX, 40.0);

        // Wavy progress edge envelope ramps smoothly outside 0.1..=0.95 and zeroes at endpoints.
        assert_eq!(wavy_progress_edge_envelope(0.0), 0.0);
        assert_eq!(wavy_progress_edge_envelope(1.0), 0.0);
        assert!(wavy_progress_edge_envelope(0.05) > 0.1 && wavy_progress_edge_envelope(0.05) < 0.9);
        assert_eq!(wavy_progress_edge_envelope(0.1), 1.0);
        assert_eq!(wavy_progress_edge_envelope(0.5), 1.0);
        assert_eq!(wavy_progress_edge_envelope(0.95), 1.0);
        assert!(wavy_progress_edge_envelope(0.975) > 0.1 && wavy_progress_edge_envelope(0.975) < 0.9);

        let ctx = egui::Context::default();
        let palette = test_palette();
        let mut seek_state = SeekbarSpringState::new();
        seek_state.bubble_spring.snap(1.0);
        let mut seek_rect = Rect::NOTHING;
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                seek_rect = m3e_expressive_seekbar(
                    ui,
                    0.5,
                    180.0,
                    false,
                    &palette,
                    M3eMotionPreset::Expressive,
                    &mut seek_state,
                )
                .response
                .rect;
            });
        });
        seek_state.bubble_spring.snap(1.0);
        let out = ctx.run(
            egui::RawInput {
                events: vec![egui::Event::PointerMoved(seek_rect.center())],
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = m3e_expressive_seekbar(
                        ui,
                        0.5,
                        180.0,
                        false,
                        &palette,
                        M3eMotionPreset::Expressive,
                        &mut seek_state,
                    );
                    let _ = m3e_corner_radius_chips(ui, 28.0, &palette);
                });
            },
        );

        let has_48x44_bubble = out.shapes.iter().any(|cs| match &cs.shape {
            Shape::Rect(r) => {
                r.fill == palette.inverse_surface
                    && r.rect.width() >= 47.5
                    && (r.rect.height() - 44.0).abs() < 0.5
            }
            _ => false,
        });
        assert!(has_48x44_bubble, "seekbar value bubble must be at least 48x44");

        let mut chip_rects: Vec<_> = out
            .shapes
            .iter()
            .filter_map(|cs| match &cs.shape {
                Shape::Rect(r)
                    if (r.rect.height() - 44.0).abs() < 0.5
                        && r.fill != Color32::TRANSPARENT
                        && r.fill != palette.inverse_surface =>
                {
                    Some(r)
                }
                _ => None,
            })
            .collect();
        chip_rects.sort_by(|a, b| a.rect.left().partial_cmp(&b.rect.left()).unwrap());
        assert_eq!(chip_rects.len(), 3, "expected 3 compact corner-radius pills");
        assert!(
            ((chip_rects[1].rect.left() - chip_rects[0].rect.right()) - 8.0).abs() < 0.5,
            "corner radius pills must have 8px gap"
        );
        assert_eq!(chip_rects[0].corner_radius, CornerRadius::same(8));
        assert_eq!(chip_rects[1].corner_radius, CornerRadius::same(14));
        assert_eq!(chip_rects[2].corner_radius, CornerRadius::same(22));
        let selected_chip = chip_rects
            .iter()
            .find(|r| r.fill == palette.primary_container)
            .expect("selected 28px chip");
        assert_eq!(selected_chip.corner_radius, CornerRadius::same(14));
        assert!(
            out.shapes.iter().any(|cs| matches!(
                &cs.shape,
                Shape::Rect(r)
                    if r.rect == selected_chip.rect
                        && r.corner_radius == CornerRadius::same(14)
                        && r.stroke == Stroke::new(2.0_f32, palette.primary)
            )),
            "selected 28px chip must draw 2px primary border"
        );
        let first_unselected = chip_rects[0];
        assert_eq!(first_unselected.fill, palette.surface_container_high);
        assert_eq!(first_unselected.stroke, Stroke::NONE);
        let mini_previews = out
            .shapes
            .iter()
            .filter(|cs| {
                matches!(
                    &cs.shape,
                    Shape::Rect(r) if (r.rect.width() - 28.0).abs() < 0.5 && (r.rect.height() - 20.0).abs() < 0.5
                )
            })
            .count();
        assert_eq!(mini_previews, 0, "compact corner-radius pills must not draw inner mini-boxes");
    }

    #[test]
    fn optical_safe_pad_x_and_corner_radius_tokens_match_m3e_spec() {
        assert!((optical_safe_pad_x(20.0) - 18.0).abs() < 0.01);
        assert!((optical_safe_pad_x(28.0) - 19.04).abs() < 0.01);
        assert!((optical_safe_pad_x(32.0) - 21.76).abs() < 0.01);
        assert!((optical_safe_pad_x(36.0) - 24.48).abs() < 0.01);
        assert!((optical_safe_pad_x(18.0) - 18.0).abs() < 0.01);
        assert_eq!(optical_safe_pad_y(20.0), 10.0);
        assert!((optical_safe_pad_y(32.0) - 14.4).abs() < 0.01);

        assert_eq!(concentric_tile_corner_radius(28.0, 18.0), CornerRadius::same(10));
        assert_eq!(concentric_tile_corner_radius(20.0, 18.0), CornerRadius::same(8));
        assert_eq!(concentric_tile_corner_radius(32.0, 20.0), CornerRadius::same(12));
    }

    #[test]
    fn wavy_seekbar_keeps_its_stroke_width_and_settles_idle() {
        let ctx = egui::Context::default();
        let palette = test_palette();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(400.0, 80.0));

        for amp in [0.5_f32, 1.0] {
            let mut state = SeekbarSpringState::new();
            state.wave_amp_spring.snap(amp);
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(0.016),
                    predicted_dt: 0.0,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let _ = m3e_expressive_seekbar(
                            ui,
                            0.5,
                            180.0,
                            true,
                            &palette,
                            M3eMotionPreset::Expressive,
                            &mut state,
                        );
                    });
                },
            );
            let wave_stroke = out.shapes.iter().find_map(|cs| match &cs.shape {
                Shape::Path(p)
                    if p.points.len() >= 10
                        && p.stroke.color == egui::epaint::ColorMode::Solid(palette.primary) =>
                {
                    Some(p.stroke.width)
                }
                _ => None,
            });
            let got = wave_stroke.unwrap_or_else(|| panic!("expected wavy path at amp={amp}"));
            assert_eq!(got, 4.5, "amp={amp}");
        }

        // At amp = 0.0 the paused bar stays 4.5px high and settles without repainting.
        let mut paused_state = SeekbarSpringState::new();
        paused_state.wave_amp_spring.snap(0.0);
        let mut paused_repaint = true;
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.5),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    paused_repaint = m3e_expressive_seekbar(
                        ui,
                        0.5,
                        180.0,
                        false,
                        &palette,
                        M3eMotionPreset::Expressive,
                        &mut paused_state,
                    )
                    .needs_repaint;
                });
            },
        );
        assert!(!paused_repaint, "paused settled seekbar must report needs_repaint == false");
        let flat_active = out.shapes.iter().any(|cs| match &cs.shape {
            Shape::Path(p) => p.points.len() == 2
                && p.points[0].y == p.points[1].y
                && p.stroke.width == 4.5
                && p.stroke.color == egui::epaint::ColorMode::Solid(palette.primary),
            _ => false,
        });
        assert!(flat_active, "paused seekbar must render a flat 4.5px active bar");
    }

    #[test]
    fn slider_stop_dots_show_below_98_pct_and_hide_at_or_above() {
        let ctx = egui::Context::default();
        let palette = generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(400.0, 80.0));
        let has_stop_dot = |out: &egui::FullOutput| {
            out.shapes.iter().any(|cs| {
                matches!(
                    &cs.shape,
                    Shape::Circle(c) if (c.radius - 2.0).abs() < 0.01 && c.fill == palette.primary
                )
            })
        };

        for (progress, expected) in [(0.5_f32, true), (0.98_f32, false)] {
            let mut sb = SeekbarSpringState::new();
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(0.1),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let _ = m3e_expressive_seekbar(
                            ui,
                            progress,
                            180.0,
                            false,
                            &palette,
                            M3eMotionPreset::Expressive,
                            &mut sb,
                        );
                    });
                },
            );
            assert_eq!(has_stop_dot(&out), expected, "seekbar progress={progress}");
        }

        for (vol, expected) in [(0.5_f32, true), (0.98_f32, false)] {
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(0.2),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let _ = m3e_pill_volume_slider(ui, vol, &palette, 120.0, None);
                    });
                },
            );
            assert_eq!(has_stop_dot(&out), expected, "volume={vol}");
        }
    }
}
