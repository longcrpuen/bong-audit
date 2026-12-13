use egui::scroll_area::ScrollBarVisibility;
use egui::{
    Align, Color32, CursorIcon, Id, Layout, Mesh, Rect, Sense, Ui, Vec2, pos2, vec2,
};

use crate::ui::classic::icons;
use crate::ui::classic::theme::BongTheme;
use crate::ui::color::{unorm_ink, unorm_tint};

pub const SHELF_GLIDE_SPEED: f32 = 14.0;
pub const SHELF_SETTLE_POS_EPS: f32 = 0.25;
pub const SHELF_SETTLE_VEL_EPS: f32 = 1.0;
pub const SHELF_DRAG_THRESHOLD_PX: f32 = 6.0;
pub const SHELF_FLING_FACTOR: f32 = 0.26;
pub const SHELF_FLING_MAX_PX: f32 = 1800.0;
pub const SHELF_EDGE_FADE_PX: f32 = 32.0;

#[derive(Clone, Copy, Default)]
struct ShelfActivity(bool);

fn activity_id() -> Id {
    Id::new("bong_smooth_shelf_active")
}

/// Resets the per-frame horizontal shelf animation flag before UI rendering begins.
pub fn begin_frame(ctx: &egui::Context) {
    ctx.data_mut(|d| {
        d.insert_temp(activity_id(), ShelfActivity(false));
    });
}

/// Returns `true` if any `SmoothShelf` is actively gliding or being dragged this frame.
pub fn is_active(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<ShelfActivity>(activity_id()).is_some_and(|a| a.0))
}

fn mark_active(ctx: &egui::Context) {
    ctx.data_mut(|d| {
        d.insert_temp(activity_id(), ShelfActivity(true));
    });
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SmoothShelfState {
    pub current_x: f32,
    pub target_x: f32,
    pub velocity_x: f32,
    pub max_scroll: f32,
    pub viewport_w: f32,
    pub card_stride: f32,
    pub dragging: bool,
    pub drag_accum: Vec2,
    /// `None` before threshold, `Some(true)` horizontal locked, `Some(false)` vertical/ignored.
    pub drag_axis_locked: Option<bool>,
    pub last_time: Option<f64>,
    pub last_rect: Option<Rect>,
    pub scroll_id: Option<Id>,
}

impl SmoothShelfState {
    pub fn is_overflowing(&self) -> bool {
        self.max_scroll > 0.5
    }

    pub fn can_scroll_left(&self) -> bool {
        self.is_overflowing() && self.target_x > 0.5
    }

    pub fn can_scroll_right(&self) -> bool {
        self.is_overflowing() && self.target_x < self.max_scroll - 0.5
    }

    pub fn is_animating(&self) -> bool {
        self.dragging
            || (self.target_x - self.current_x).abs() > SHELF_SETTLE_POS_EPS
            || self.velocity_x.abs() > SHELF_SETTLE_VEL_EPS
    }

    /// Computes page step distance (~75-80% of visible width) snapped to `card_stride` when positive.
    pub fn page_step_distance(viewport_w: f32, card_stride: f32) -> f32 {
        let vw = viewport_w.max(1.0);
        if card_stride > 1.0 {
            let cards = ((vw * 0.78).max(card_stride) / card_stride)
                .round()
                .max(1.0);
            cards * card_stride
        } else {
            (vw * 0.75).max(200.0)
        }
    }

    /// Steps `target_x` forward (`dir > 0`) or backward (`dir < 0`) snapped to leading `card_stride`.
    pub fn step_page(&mut self, dir: i32) {
        if dir == 0 || !self.is_overflowing() {
            return;
        }
        let next = if self.card_stride > 1.0 {
            let stride = self.card_stride;
            let cards_per_page = ((self.viewport_w.max(stride) * 0.78).max(stride) / stride)
                .round()
                .max(1.0);
            if dir > 0 {
                let cur_idx = (self.target_x / stride + 1e-3).floor();
                ((cur_idx + cards_per_page) * stride).clamp(0.0, self.max_scroll)
            } else {
                let cur_idx = (self.target_x / stride - 1e-3).ceil();
                ((cur_idx - cards_per_page).max(0.0) * stride).clamp(0.0, self.max_scroll)
            }
        } else {
            let step = Self::page_step_distance(self.viewport_w, 0.0);
            if dir > 0 {
                (self.target_x + step).clamp(0.0, self.max_scroll)
            } else {
                (self.target_x - step).clamp(0.0, self.max_scroll)
            }
        };
        self.target_x = next;
    }

    /// Feeds horizontal scroll wheel / touchpad delta into `target_x` (never bypassing smooth glide).
    pub fn apply_wheel_delta(&mut self, delta_x: f32) {
        if !self.is_overflowing() || delta_x.abs() <= 0.001 {
            return;
        }
        self.target_x = (self.target_x - delta_x).clamp(0.0, self.max_scroll);
    }

    pub fn begin_drag(&mut self) {
        self.dragging = true;
        self.drag_accum = Vec2::ZERO;
        self.drag_axis_locked = None;
        self.velocity_x = 0.0;
    }

    /// Updates click-drag state; returns `true` only once horizontal drag exceeds `SHELF_DRAG_THRESHOLD_PX`.
    pub fn update_drag(&mut self, delta: Vec2, dt: f32) -> bool {
        self.drag_accum += delta;
        let move_dx = match self.drag_axis_locked {
            Some(true) => delta.x,
            Some(false) => 0.0,
            None => {
                if self.drag_accum.length() >= SHELF_DRAG_THRESHOLD_PX {
                    let horizontal = self.drag_accum.x.abs() >= self.drag_accum.y.abs();
                    self.drag_axis_locked = Some(horizontal);
                    if horizontal { self.drag_accum.x } else { 0.0 }
                } else {
                    0.0
                }
            }
        };
        if self.drag_axis_locked == Some(true) {
            let prev_x = self.current_x;
            let next_x = (self.current_x - move_dx).clamp(0.0, self.max_scroll);
            self.current_x = next_x;
            self.target_x = next_x;
            if dt > 0.0001 {
                self.velocity_x = (next_x - prev_x) / dt;
            }
            true
        } else {
            false
        }
    }

    /// Completes drag and applies damped inertia fling into `target_x` when horizontally locked.
    pub fn end_drag(&mut self, pointer_vel_x: f32) {
        let locked_h = self.drag_axis_locked == Some(true);
        self.dragging = false;
        self.drag_accum = Vec2::ZERO;
        self.drag_axis_locked = None;
        if locked_h && self.is_overflowing() {
            let scroll_vel = (-pointer_vel_x).clamp(-SHELF_FLING_MAX_PX, SHELF_FLING_MAX_PX);
            let flung = (self.current_x + scroll_vel * SHELF_FLING_FACTOR)
                .clamp(0.0, self.max_scroll);
            self.target_x = flung;
            if (flung - self.current_x).abs() <= SHELF_SETTLE_POS_EPS {
                self.velocity_x = 0.0;
            } else {
                self.velocity_x = scroll_vel;
            }
        }
    }

    /// Advances exponential ease-out glide frame-rate-independently. Returns `true` while still animating.
    pub fn advance(&mut self, dt: f32) -> bool {
        self.current_x = self.current_x.clamp(0.0, self.max_scroll);
        self.target_x = self.target_x.clamp(0.0, self.max_scroll);
        if self.dragging {
            return true;
        }
        let dt = dt.clamp(0.001, 0.05);
        let alpha = 1.0 - (-dt * SHELF_GLIDE_SPEED).exp();
        let prev_x = self.current_x;
        let next_x = (self.current_x + (self.target_x - self.current_x) * alpha)
            .clamp(0.0, self.max_scroll);
        self.current_x = next_x;
        self.velocity_x = (next_x - prev_x) / dt;
        if (self.target_x - self.current_x).abs() <= SHELF_SETTLE_POS_EPS
            && self.velocity_x.abs() <= SHELF_SETTLE_VEL_EPS
        {
            self.current_x = self.target_x;
            self.velocity_x = 0.0;
            false
        } else {
            true
        }
    }
}

fn shelf_state_id(shelf_id: &str) -> Id {
    Id::new(("bong_smooth_shelf_state", shelf_id))
}

/// Clears horizontal shelf glide state AND its persisted `egui::scroll_area::State`.
pub fn reset_shelf_scroll(ui: &Ui, shelf_id: &str) {
    ui.ctx()
        .data_mut(|d| d.remove_temp::<SmoothShelfState>(shelf_state_id(shelf_id)));
    let scroll_id = ui.make_persistent_id(shelf_id);
    if egui::scroll_area::State::load(ui.ctx(), scroll_id).is_some() {
        egui::scroll_area::State::default().store(ui.ctx(), scroll_id);
    }
}

#[cfg(test)]
pub fn shelf_scroll_offset_and_id(ctx: &egui::Context, shelf_id: &str) -> (f32, Option<Id>) {
    ctx.data(|d| d.get_temp::<SmoothShelfState>(shelf_state_id(shelf_id)))
        .map_or((0.0, None), |s| (s.current_x, s.scroll_id))
}

pub fn shelf_is_overflowing(ctx: &egui::Context, shelf_id: &str) -> bool {
    ctx.data(|d| d.get_temp::<SmoothShelfState>(shelf_state_id(shelf_id)))
        .is_some_and(|s| s.is_overflowing())
}

pub fn render_shelf_steppers(ui: &mut Ui, theme: &BongTheme, shelf_id: &str) {
    let state_id = shelf_state_id(shelf_id);
    let mut state = ui
        .ctx()
        .data(|d| d.get_temp::<SmoothShelfState>(state_id))
        .unwrap_or_default();

    if !state.is_overflowing() {
        return;
    }

    let can_left = state.can_scroll_left();
    let can_right = state.can_scroll_right();
    let now = ui.input(|i| i.time);

    ui.spacing_mut().item_spacing.x = 6.0;
    if stepper_circle_button(ui, theme, true, can_right, "Cuộn sang phải") {
        state.step_page(1);
        state.last_time = Some(now);
        ui.ctx().data_mut(|d| d.insert_temp(state_id, state));
        mark_active(ui.ctx());
        ui.ctx().request_repaint();
    }
    if stepper_circle_button(ui, theme, false, can_left, "Cuộn sang trái") {
        state.step_page(-1);
        state.last_time = Some(now);
        ui.ctx().data_mut(|d| d.insert_temp(state_id, state));
        mark_active(ui.ctx());
        ui.ctx().request_repaint();
    }
}

fn stepper_circle_button(
    ui: &mut Ui,
    theme: &BongTheme,
    pointing_right: bool,
    enabled: bool,
    tooltip: &str,
) -> bool {
    let (rect, resp) = ui.allocate_exact_size(
        vec2(30.0, 30.0),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let hovered = enabled && resp.hovered();
    let pressed = enabled && resp.is_pointer_button_down_on();
    if hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        let fill_a = if pressed { 0.16 } else { 0.10 };
        ui.painter()
            .circle_filled(rect.center(), 15.0, unorm_ink(theme.is_light, fill_a));
    }

    let fg = if !enabled {
        unorm_tint(theme.on_surface_variant, 0.30)
    } else if hovered {
        theme.on_surface
    } else {
        theme.on_surface_variant
    };
    icons::paint_chevron_left_right_icon(ui.painter(), rect.center(), 18.0, pointing_right, fg);

    if enabled {
        resp.on_hover_text(tooltip).clicked()
    } else {
        false
    }
}

pub fn render_shelf_header(
    ui: &mut Ui,
    theme: &BongTheme,
    title: &str,
    shelf_id: &str,
    show_steppers: bool,
) {
    render_shelf_header_with_strap(ui, theme, None, title, shelf_id, show_steppers);
}

pub fn render_shelf_header_with_strap(
    ui: &mut Ui,
    theme: &BongTheme,
    strap: Option<&str>,
    title: &str,
    shelf_id: &str,
    show_steppers: bool,
) {
    ui.horizontal(|ui| {
        if let Some(s) = strap {
            let room = if show_steppers { 76.0 } else { 0.0 };
            ui.vertical(|ui| {
                ui.set_max_width((ui.available_width() - room).max(40.0));
                ui.label(
                    egui::RichText::new(s.to_uppercase())
                        .font(theme.semibold(12.0))
                        .color(theme.strap_color()),
                );
                ui.label(theme.heading_rich_text(title));
            });
        } else {
            ui.label(theme.heading_rich_text(title));
        }
        if show_steppers {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                render_shelf_steppers(ui, theme, shelf_id);
            });
        }
    });
}

fn edge_fade_surface_color(theme: &BongTheme) -> Color32 {
    if theme.is_light && theme.classic.cover_on_pages(theme.flat_bg) {
        crate::ui::artwork::LIGHT_BASE
    } else if !theme.is_light && theme.classic.cover_on_pages(theme.flat_bg) {
        unorm_tint(theme.surface, 0.78)
    } else {
        theme.surface
    }
}

fn append_h_fade_quad(mesh: &mut Mesh, rect: Rect, left_col: Color32, right_col: Color32) {
    let base = mesh.vertices.len() as u32;
    mesh.colored_vertex(rect.left_top(), left_col);
    mesh.colored_vertex(rect.right_top(), right_col);
    mesh.colored_vertex(rect.right_bottom(), right_col);
    mesh.colored_vertex(rect.left_bottom(), left_col);
    mesh.add_triangle(base, base + 1, base + 2);
    mesh.add_triangle(base, base + 2, base + 3);
}

fn paint_shelf_edge_fades(
    painter: &egui::Painter,
    rect: Rect,
    theme: &BongTheme,
    current_x: f32,
    max_scroll: f32,
) {
    let fade_left = current_x > 1.0;
    let fade_right = max_scroll > 1.0 && current_x < max_scroll - 1.0;
    if (!fade_left && !fade_right) || rect.width() <= 4.0 || rect.height() <= 1.0 {
        return;
    }
    let fade_w = SHELF_EDGE_FADE_PX.min(rect.width() * 0.25);
    let edge_col = edge_fade_surface_color(theme);
    let mut mesh = Mesh::default();
    if fade_left {
        let left_rect = Rect::from_min_max(
            rect.left_top(),
            pos2((rect.left() + fade_w).min(rect.right()), rect.bottom()),
        );
        append_h_fade_quad(&mut mesh, left_rect, edge_col, Color32::TRANSPARENT);
    }
    if fade_right {
        let right_rect = Rect::from_min_max(
            pos2((rect.right() - fade_w).max(rect.left()), rect.top()),
            rect.right_bottom(),
        );
        append_h_fade_quad(&mut mesh, right_rect, Color32::TRANSPARENT, edge_col);
    }
    if !mesh.vertices.is_empty() {
        painter.add(egui::Shape::mesh(mesh));
    }
}

/// Reusable 144 Hz horizontal smooth-scrolling shelf with pointer click-drag + inertia fling,
/// wheel/touchpad glide, card-stride-snapped header steppers, single-mesh edge fade mask,
/// `is_rect_visible` card culling, and strict 0% idle CPU sleep once settled.
pub struct SmoothShelf<'a> {
    shelf_id: &'a str,
    theme: &'a BongTheme,
    card_stride: f32,
    reset_scroll: bool,
}

impl<'a> SmoothShelf<'a> {
    pub fn new(shelf_id: &'a str, theme: &'a BongTheme) -> Self {
        Self {
            shelf_id,
            theme,
            card_stride: 0.0,
            reset_scroll: false,
        }
    }

    pub fn card_stride(mut self, stride: f32) -> Self {
        self.card_stride = stride.max(0.0);
        self
    }

    pub fn reset(mut self, reset_scroll: bool) -> Self {
        self.reset_scroll = reset_scroll;
        self
    }

    pub fn show<R>(
        self,
        ui: &mut Ui,
        add_contents: impl FnOnce(&mut Ui) -> R,
    ) -> R {
        let full_w = ui.available_width().max(1.0);
        ui.scope(|ui| {
            ui.set_min_width(full_w);
            ui.set_max_width(full_w);
            self.show_inner(ui, add_contents)
        })
        .inner
    }

    fn show_inner<R>(self, ui: &mut Ui, add_contents: impl FnOnce(&mut Ui) -> R) -> R {
        if self.reset_scroll {
            reset_shelf_scroll(ui, self.shelf_id);
        }

        let state_id = shelf_state_id(self.shelf_id);
        let mut state = ui
            .ctx()
            .data(|d| d.get_temp::<SmoothShelfState>(state_id))
            .unwrap_or_default();
        state.card_stride = self.card_stride;

        let now = ui.input(|i| i.time);
        let dt = state
            .last_time
            .map(|prev| (now - prev).clamp(0.001, 0.05) as f32)
            .unwrap_or(1.0 / 60.0);

        if !self.reset_scroll && state.is_overflowing() {
            if state.last_rect.is_some_and(|r| ui.rect_contains_pointer(r)) {
                let wheel_dx = ui.ctx().input_mut(|i| {
                    if i.smooth_scroll_delta.x.abs() > 0.01 {
                        let dx = i.smooth_scroll_delta.x;
                        i.smooth_scroll_delta.x = 0.0;
                        dx
                    } else if i.modifiers.shift && i.smooth_scroll_delta.y.abs() > 0.01 {
                        let dy = i.smooth_scroll_delta.y;
                        i.smooth_scroll_delta.y = 0.0;
                        dy
                    } else {
                        0.0
                    }
                });
                state.apply_wheel_delta(wheel_dx);
            }

            if let Some(drag_rect) = state.last_rect {
                let drag_id = Id::new(("bong_smooth_shelf_drag", self.shelf_id));
                let drag_resp = ui.interact(drag_rect, drag_id, Sense::drag());
                if drag_resp.drag_started_by(egui::PointerButton::Primary) {
                    state.begin_drag();
                }
                if drag_resp.dragged_by(egui::PointerButton::Primary) {
                    if !state.dragging {
                        state.begin_drag();
                    }
                    let delta = drag_resp.drag_delta();
                    if state.update_drag(delta, dt) {
                        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                    }
                }
                if drag_resp.drag_stopped() {
                    let vel_x = if drag_resp.drag_stopped_by(egui::PointerButton::Primary) {
                        ui.input(|i| i.pointer.velocity().x)
                    } else {
                        0.0
                    };
                    state.end_drag(vel_x);
                }
            }
        }

        let still_anim = if self.reset_scroll {
            state.current_x = 0.0;
            state.target_x = 0.0;
            state.velocity_x = 0.0;
            state.dragging = false;
            state.drag_accum = Vec2::ZERO;
            state.drag_axis_locked = None;
            false
        } else {
            state.advance(dt)
        };

        let out = egui::ScrollArea::horizontal()
            .id_salt(self.shelf_id)
            .scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden)
            .drag_to_scroll(false)
            .enable_scrolling(false)
            .animated(false)
            .auto_shrink([false, true])
            .horizontal_scroll_offset(state.current_x)
            .show(ui, add_contents);

        let new_max = (out.content_size.x - out.inner_rect.width()).max(0.0);
        let was_overflowing = state.is_overflowing();
        state.max_scroll = new_max;
        state.viewport_w = out.inner_rect.width().max(1.0);
        state.current_x = state.current_x.clamp(0.0, new_max);
        state.target_x = state.target_x.clamp(0.0, new_max);
        state.last_rect = Some(out.inner_rect);
        state.scroll_id = Some(out.id);
        let now_overflowing = state.is_overflowing();

        paint_shelf_edge_fades(
            ui.painter(),
            out.inner_rect,
            self.theme,
            state.current_x,
            state.max_scroll,
        );

        let animating_now = still_anim || state.is_animating();
        state.last_time = if animating_now { Some(now) } else { None };
        ui.ctx().data_mut(|d| d.insert_temp(state_id, state));

        if animating_now {
            mark_active(ui.ctx());
            ui.ctx().request_repaint();
        } else if was_overflowing != now_overflowing {
            ui.ctx().request_repaint();
        }

        out.inner
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::classic::preset::{AppearanceConfig, PresetId, ThemeMode};
    use crate::ui::classic::theme::ThemePreset;
    use crate::ui::fonts::configure_vietnamese_fonts;
    use egui::{Frame, Pos2};

    #[test]
    fn page_step_snaps_to_exact_card_stride_and_clamps_boundaries() {
        let mut s = SmoothShelfState {
            current_x: 0.0,
            target_x: 0.0,
            max_scroll: 1000.0,
            viewport_w: 800.0,
            card_stride: 156.0,
            ..Default::default()
        };
        // 800 * 0.78 = 624 -> 624 / 156 = 4 cards = 624.0
        s.step_page(1);
        assert_eq!(s.target_x, 624.0);
        assert_eq!(s.target_x % 156.0, 0.0);

        // Next page clamps cleanly to max_scroll
        s.step_page(1);
        assert_eq!(s.target_x, 1000.0);

        // Step backward from unaligned end snaps to exact card stride leading alignment
        s.step_page(-1);
        assert_eq!(s.target_x % 156.0, 0.0);
        assert_eq!(s.target_x, 468.0);

        s.step_page(-1);
        assert_eq!(s.target_x, 0.0);

        // Variable-width fallback (card_stride == 0.0)
        let mut var = SmoothShelfState {
            max_scroll: 900.0,
            viewport_w: 600.0,
            card_stride: 0.0,
            ..Default::default()
        };
        var.step_page(1);
        assert!((var.target_x - 450.0).abs() < 0.01);
        var.step_page(1);
        assert_eq!(var.target_x, 900.0);
    }

    #[test]
    fn exponential_glide_converges_frame_rate_independently_and_auto_sleeps() {
        let run_for = |dt: f32, total_secs: f32| -> (f32, usize, bool) {
            let mut s = SmoothShelfState {
                current_x: 0.0,
                target_x: 624.0,
                max_scroll: 1200.0,
                viewport_w: 800.0,
                card_stride: 156.0,
                ..Default::default()
            };
            let steps = (total_secs / dt).round() as usize;
            let mut active = true;
            for _ in 0..steps {
                active = s.advance(dt);
            }
            (s.current_x, steps, active)
        };

        // At 0.25s elapsed (exact multiple of 1/144 and 1/60), 144 Hz and 60 Hz must agree closely.
        let (x144, _, _) = run_for(1.0 / 144.0, 0.25);
        let (x60, _, _) = run_for(1.0 / 60.0, 0.25);
        assert!(
            (x144 - x60).abs() < 2.5,
            "144Hz ({x144}) and 60Hz ({x60}) glide diverged"
        );

        // Both settle completely in finite steps (<= 1.0s) and sleep with velocity == 0.
        let mut s = SmoothShelfState {
            current_x: 0.0,
            target_x: 624.0,
            max_scroll: 1200.0,
            viewport_w: 800.0,
            card_stride: 156.0,
            ..Default::default()
        };
        let mut frames = 0;
        while s.advance(1.0 / 144.0) {
            frames += 1;
            assert!(frames < 200, "SmoothShelf did not settle in finite frames");
        }
        assert!(frames > 10);
        assert_eq!(s.current_x, 624.0);
        assert_eq!(s.velocity_x, 0.0);
        assert!(!s.is_animating());
    }

    #[test]
    fn drag_threshold_preserves_clicks_ignores_vertical_and_flings_into_target() {
        let mut s = SmoothShelfState {
            max_scroll: 1200.0,
            viewport_w: 800.0,
            ..Default::default()
        };
        s.begin_drag();
        // Sub-threshold (< 6px) must NOT drag
        assert!(!s.update_drag(vec2(-4.0, 1.0), 1.0 / 144.0));
        assert_eq!(s.current_x, 0.0);

        // Vertical swipe once threshold crossed must NOT lock horizontal drag
        assert!(!s.update_drag(vec2(-2.0, 12.0), 1.0 / 144.0));
        assert_eq!(s.drag_axis_locked, Some(false));
        assert_eq!(s.current_x, 0.0);
        s.end_drag(-500.0);
        assert_eq!(s.target_x, 0.0);

        // Horizontal drag past threshold moves smoothly and flings on release
        s.begin_drag();
        assert!(s.update_drag(vec2(-20.0, 2.0), 1.0 / 144.0));
        assert!(s.update_drag(vec2(-80.0, 0.0), 1.0 / 144.0));
        assert_eq!(s.current_x, 100.0);
        s.end_drag(-1000.0);
        assert!(!s.dragging);
        assert!((s.target_x - 360.0).abs() < 0.01);
        while s.advance(1.0 / 144.0) {}
        assert!((s.current_x - 360.0).abs() < 0.01);
        assert!(!s.is_animating());
    }

    #[test]
    fn wheel_delta_feeds_smooth_target_and_clamps_to_bounds() {
        let mut s = SmoothShelfState {
            max_scroll: 500.0,
            viewport_w: 600.0,
            ..Default::default()
        };
        s.apply_wheel_delta(-120.0);
        assert_eq!(s.current_x, 0.0, "wheel must feed target_x, never jump current_x");
        assert_eq!(s.target_x, 120.0);
        s.apply_wheel_delta(-900.0);
        assert_eq!(s.target_x, 500.0);
        s.apply_wheel_delta(900.0);
        assert_eq!(s.target_x, 0.0);
    }

    #[test]
    fn edge_fade_mesh_and_chevron_visibility_follow_overflow_and_bounds() {
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let theme = BongTheme::from_appearance(
            &AppearanceConfig {
                preset: PresetId::Spicy,
                theme_mode: ThemeMode::Dark,
                ..Default::default()
            },
            None,
            Color32::WHITE,
            false,
        );
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(600.0, 240.0));

        // 1. Non-overflowing shelf: hides both chevrons and emits 0 edge-fade meshes.
        let fit_out = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.0),
                ..Default::default()
            },
            |ctx| {
                begin_frame(ctx);
                egui::CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                    render_shelf_header(ui, &theme, "Fit", "test_fit", true);
                    SmoothShelf::new("test_fit", &theme).show(ui, |ui| {
                        ui.allocate_exact_size(vec2(300.0, 120.0), Sense::hover());
                    });
                });
            },
        );
        let fit_chevrons = fit_out
            .shapes
            .iter()
            .filter(|cs| matches!(&cs.shape, egui::Shape::Path(p) if p.points.len() == 3))
            .count();
        assert_eq!(fit_chevrons, 0);
        assert!(!is_active(&ctx));

        // 2. Overflowing shelf at x=0 -> Frame 2 shows chevrons and ONLY right edge fade.
        let render_ov = |time: f64| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(time),
                    ..Default::default()
                },
                |ctx| {
                    begin_frame(ctx);
                    egui::CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                        render_shelf_header(ui, &theme, "Overflow", "test_ov", true);
                        SmoothShelf::new("test_ov", &theme)
                            .card_stride(156.0)
                            .show(ui, |ui| {
                                ui.allocate_exact_size(vec2(1400.0, 120.0), Sense::hover());
                            });
                    });
                },
            )
        };
        let _ = render_ov(0.0);
        let at_start = render_ov(0.016);
        let start_mesh = at_start
            .shapes
            .iter()
            .find_map(|cs| match &cs.shape {
                egui::Shape::Mesh(m) if m.vertices.len() == 4 => Some(m),
                _ => None,
            })
            .expect("x=0 overflowing shelf must emit 1 edge-fade quad");
        assert!(start_mesh.vertices[0].pos.x > 500.0, "x=0 must fade ONLY right edge");
        assert!(!is_active(&ctx), "settled overflowing shelf must sleep at 0 FPS");

        // 3. Mid-scroll -> emits BOTH left and right edge fades in 1 single mesh.
        ctx.data_mut(|d| {
            let mut st = d
                .get_temp::<SmoothShelfState>(shelf_state_id("test_ov"))
                .expect("state");
            st.current_x = 200.0;
            st.target_x = 200.0;
            d.insert_temp(shelf_state_id("test_ov"), st);
        });
        let mid_out = render_ov(0.032);
        let mid_mesh = mid_out
            .shapes
            .iter()
            .find_map(|cs| match &cs.shape {
                egui::Shape::Mesh(m) if m.vertices.len() == 8 => Some(m),
                _ => None,
            })
            .expect("mid-scroll shelf must emit both left and right fades in 1 single mesh");
        assert!(mid_mesh.vertices[0].pos.x < 5.0);
        assert!(mid_mesh.vertices[4].pos.x > 500.0);

        // 4. At max_scroll -> emits ONLY left edge fade.
        ctx.data_mut(|d| {
            let mut st = d
                .get_temp::<SmoothShelfState>(shelf_state_id("test_ov"))
                .expect("state");
            st.current_x = st.max_scroll;
            st.target_x = st.max_scroll;
            d.insert_temp(shelf_state_id("test_ov"), st);
        });
        let end_out = render_ov(0.048);
        let end_mesh = end_out
            .shapes
            .iter()
            .find_map(|cs| match &cs.shape {
                egui::Shape::Mesh(m) if m.vertices.len() == 4 => Some(m),
                _ => None,
            })
            .expect("end-scroll shelf must emit ONLY left edge fade");
        assert!(end_mesh.vertices[0].pos.x < 5.0);
    }

    #[test]
    fn click_inside_shelf_is_not_stolen_by_drag_handler() {
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let theme = BongTheme::from_preset(ThemePreset::BongWarm);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(500.0, 200.0));
        let frame = |events: Vec<egui::Event>, t: f64| -> (Pos2, bool) {
            let mut center = Pos2::ZERO;
            let mut hit = false;
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(t),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    begin_frame(ctx);
                    egui::CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                        SmoothShelf::new("test_click", &theme).show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let resp = ui.add_sized(vec2(140.0, 120.0), egui::Button::new("Card"));
                                center = resp.rect.center();
                                if resp.clicked() {
                                    hit = true;
                                }
                                ui.allocate_exact_size(vec2(1200.0, 120.0), Sense::hover());
                            });
                        });
                    });
                },
            );
            (center, hit)
        };

        let (btn_center, _) = frame(Vec::new(), 0.0);
        let (_, _) = frame(
            vec![
                egui::Event::PointerMoved(btn_center),
                egui::Event::PointerButton {
                    pos: btn_center,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            0.02,
        );
        let (_, clicked) = frame(
            vec![egui::Event::PointerButton {
                pos: btn_center,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
            0.04,
        );
        assert!(clicked, "click (< 6px drag) inside SmoothShelf must reach inner card");
    }
}
