use egui::scroll_area::ScrollBarVisibility;
use egui::{Align, CursorIcon, Id, Layout, Rect, Sense, Ui, Vec2, vec2};

use crate::ui::classic::icons;
use crate::ui::classic::theme::BongTheme;
use crate::ui::color::{unorm_ink, unorm_tint};

pub const SHELF_GLIDE_SPEED: f32 = 8.8;
pub const SHELF_COAST_FRICTION: f32 = 4.7;
pub const SHELF_SETTLE_POS_EPS: f32 = 0.35;
pub const SHELF_SETTLE_VEL_EPS: f32 = 8.0;
pub const SHELF_DRAG_THRESHOLD_PX: f32 = 6.0;
pub const SHELF_FLING_MAX_VEL: f32 = 3800.0;
pub const SHELF_VEL_WINDOW_SECS: f64 = 0.075;

const DRAG_SAMPLE_CAP: usize = 24;
/// Stale animation cutoff (e.g. shelf was off-screen under Now Playing); snap instead of resuming later.
const STALE_ANIM_SECS: f64 = 0.25;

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

/// Returns `true` if any `SmoothShelf` is actively gliding, coasting, or horizontally dragged this frame.
pub fn is_active(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<ShelfActivity>(activity_id()).is_some_and(|a| a.0))
}

pub(crate) fn mark_active(ctx: &egui::Context) {
    ctx.data_mut(|d| {
        d.insert_temp(activity_id(), ShelfActivity(true));
    });
}

#[derive(Debug, Clone, Copy, Default)]
struct DragSample {
    t: f64,
    x: f32,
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
    pub coasting: bool,
    pub drag_accum: Vec2,
    /// `None` before threshold, `Some(true)` horizontal locked, `Some(false)` vertical/ignored.
    pub drag_axis_locked: Option<bool>,
    pub last_time: Option<f64>,
    pub last_input_time: Option<f64>,
    pub last_rect: Option<Rect>,
    pub scroll_id: Option<Id>,
    drag_clock: f64,
    last_scroll_dx: f32,
    ema_vel_x: f32,
    samples: [DragSample; DRAG_SAMPLE_CAP],
    sample_head: usize,
    sample_len: usize,
}

impl SmoothShelfState {
    pub fn is_overflowing(&self) -> bool {
        self.max_scroll > 0.5
    }

    pub fn can_scroll_left(&self) -> bool {
        let ref_x = if self.coasting { self.current_x } else { self.target_x };
        self.is_overflowing() && ref_x > 0.5
    }

    pub fn can_scroll_right(&self) -> bool {
        let ref_x = if self.coasting { self.current_x } else { self.target_x };
        self.is_overflowing() && ref_x < self.max_scroll - 0.5
    }

    /// True only while autonomous motion (inertia coasting or target glide) needs next-frame repaints.
    pub fn is_animating(&self) -> bool {
        self.coasting
            || (self.target_x - self.current_x).abs() > SHELF_SETTLE_POS_EPS
            || self.velocity_x.abs() > SHELF_SETTLE_VEL_EPS
    }

    fn reset_samples(&mut self, t: f64, x: f32) {
        self.sample_head = 0;
        self.sample_len = 1;
        self.samples[0] = DragSample { t, x };
    }

    fn push_sample(&mut self, t: f64, x: f32) {
        if self.sample_len < DRAG_SAMPLE_CAP {
            let idx = (self.sample_head + self.sample_len) % DRAG_SAMPLE_CAP;
            self.samples[idx] = DragSample { t, x };
            self.sample_len += 1;
        } else {
            self.samples[self.sample_head] = DragSample { t, x };
            self.sample_head = (self.sample_head + 1) % DRAG_SAMPLE_CAP;
        }
    }

    fn sample_at(&self, i: usize) -> DragSample {
        self.samples[(self.sample_head + i) % DRAG_SAMPLE_CAP]
    }

    fn rolling_release_velocity(&self) -> f32 {
        if self.sample_len < 2 {
            return 0.0;
        }
        let newest = self.sample_at(self.sample_len - 1);
        // If user held finger stationary longer than the ~75ms flick window before lifting, do not fling.
        if self.drag_clock - newest.t > SHELF_VEL_WINDOW_SECS {
            return 0.0;
        }
        let cutoff = self.drag_clock - SHELF_VEL_WINDOW_SECS;
        let mut oldest = newest;
        for i in 0..self.sample_len - 1 {
            let s = self.sample_at(i);
            if s.t >= cutoff {
                oldest = s;
                break;
            }
        }
        let span = newest.t - oldest.t;
        if span >= 0.0025 {
            ((newest.x - oldest.x) / span as f32).clamp(-SHELF_FLING_MAX_VEL, SHELF_FLING_MAX_VEL)
        } else {
            self.ema_vel_x.clamp(-SHELF_FLING_MAX_VEL, SHELF_FLING_MAX_VEL)
        }
    }

    /// Computes page step distance (~78% of visible width) snapped to `card_stride` when positive.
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
        if self.coasting {
            self.target_x = self.current_x;
            self.coasting = false;
            self.velocity_x = 0.0;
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
        if !self.is_overflowing() || delta_x.abs() <= 0.01 {
            return;
        }
        if self.coasting {
            self.target_x = self.current_x;
            self.coasting = false;
            self.velocity_x = 0.0;
        }
        self.target_x = (self.target_x - delta_x).clamp(0.0, self.max_scroll);
    }

    pub fn begin_drag(&mut self) {
        self.dragging = true;
        self.coasting = false;
        self.drag_accum = Vec2::ZERO;
        self.drag_axis_locked = None;
        self.velocity_x = 0.0;
        self.target_x = self.current_x;
        self.drag_clock = 0.0;
        self.last_scroll_dx = 0.0;
        self.ema_vel_x = 0.0;
        self.reset_samples(0.0, self.current_x);
    }

    /// Updates click-drag state; returns `true` only once horizontal drag exceeds `SHELF_DRAG_THRESHOLD_PX`.
    pub fn update_drag(&mut self, delta: Vec2, dt: f32) -> bool {
        let step_dt = dt.clamp(0.0005, 0.1);
        self.drag_clock += f64::from(step_dt);
        if delta == Vec2::ZERO {
            if self.drag_axis_locked.is_none() && self.drag_accum == Vec2::ZERO {
                self.reset_samples(self.drag_clock, self.current_x);
            }
            return self.drag_axis_locked == Some(true);
        }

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
            let prev_t = (self.drag_clock - f64::from(step_dt)).max(0.0);
            let next_x = (self.current_x - move_dx).clamp(0.0, self.max_scroll);
            let scroll_dx = next_x - prev_x;
            self.current_x = next_x;
            self.target_x = next_x;

            if scroll_dx.abs() > 1e-4 {
                if self.last_scroll_dx != 0.0 && scroll_dx.signum() != self.last_scroll_dx.signum()
                {
                    self.reset_samples(prev_t, prev_x);
                    self.ema_vel_x = scroll_dx / step_dt;
                } else {
                    let inst = scroll_dx / step_dt;
                    self.ema_vel_x = if self.ema_vel_x == 0.0 {
                        inst
                    } else {
                        self.ema_vel_x * 0.55 + inst * 0.45
                    };
                }
                self.last_scroll_dx = scroll_dx;
                self.push_sample(self.drag_clock, next_x);
            }
            true
        } else {
            false
        }
    }

    /// Completes drag and launches free exponential-friction inertia coasting when horizontally locked.
    /// `release_dt` is elapsed seconds since the last `update_drag` frame (`0.0` if same frame).
    pub fn end_drag(&mut self, release_dt: f32) {
        let locked_h = self.drag_axis_locked == Some(true);
        if release_dt > 0.0 {
            self.drag_clock += f64::from(release_dt);
        }
        let vel = if locked_h && self.is_overflowing() {
            self.rolling_release_velocity()
        } else {
            0.0
        };

        self.dragging = false;
        self.drag_accum = Vec2::ZERO;
        self.drag_axis_locked = None;
        self.last_input_time = None;
        self.target_x = self.current_x;

        if vel.abs() > SHELF_SETTLE_VEL_EPS {
            let at_left_wall = self.current_x <= 0.0 && vel < 0.0;
            let at_right_wall = self.current_x >= self.max_scroll && vel > 0.0;
            if at_left_wall || at_right_wall {
                self.velocity_x = 0.0;
                self.coasting = false;
            } else {
                self.velocity_x = vel;
                self.coasting = true;
            }
        } else {
            self.velocity_x = 0.0;
            self.coasting = false;
        }
    }

    /// Snaps any in-flight coasting or glide immediately (used when shelf was off-screen >250ms).
    pub fn settle_now(&mut self) {
        if self.coasting {
            self.target_x = self.current_x;
        } else {
            self.current_x = self.target_x;
        }
        self.velocity_x = 0.0;
        self.coasting = false;
    }

    /// Advances free exponential-friction coasting or softened target glide frame-rate-independently.
    /// Returns `true` ONLY while autonomous motion remains above strict auto-sleep thresholds.
    pub fn advance(&mut self, dt: f32) -> bool {
        self.current_x = self.current_x.clamp(0.0, self.max_scroll);
        self.target_x = self.target_x.clamp(0.0, self.max_scroll);
        if self.dragging {
            return false;
        }

        let dt = dt.clamp(0.001, 0.05);
        if self.coasting {
            let decay = (-dt * SHELF_COAST_FRICTION).exp();
            let dx = self.velocity_x * (1.0 - decay) / SHELF_COAST_FRICTION;
            let unclamped = self.current_x + dx;
            let clamped = unclamped.clamp(0.0, self.max_scroll);
            self.current_x = clamped;
            self.target_x = clamped;

            // Boundary hit -> clamp cleanly and zero velocity immediately.
            if (clamped - unclamped).abs() > 1e-4 {
                self.velocity_x = 0.0;
                self.coasting = false;
                return false;
            }

            self.velocity_x *= decay;
            if self.velocity_x.abs() <= SHELF_SETTLE_VEL_EPS {
                self.velocity_x = 0.0;
                self.coasting = false;
                false
            } else {
                true
            }
        } else {
            let rem = self.target_x - self.current_x;
            if rem.abs() <= SHELF_SETTLE_POS_EPS && self.velocity_x.abs() <= SHELF_SETTLE_VEL_EPS {
                self.current_x = self.target_x;
                self.velocity_x = 0.0;
                return false;
            }
            let alpha = 1.0 - (-dt * SHELF_GLIDE_SPEED).exp();
            let next_x = (self.current_x + rem * alpha).clamp(0.0, self.max_scroll);
            self.current_x = next_x;
            self.velocity_x = (self.target_x - self.current_x) * SHELF_GLIDE_SPEED;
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

    ui.spacing_mut().item_spacing.x = 6.0;
    let mut stepped = false;
    if stepper_circle_button(
        ui,
        theme,
        true,
        can_right,
        theme.tr("Cuộn sang phải", "Scroll right"),
    ) {
        state.step_page(1);
        stepped = true;
    }
    if stepper_circle_button(
        ui,
        theme,
        false,
        can_left,
        theme.tr("Cuộn sang trái", "Scroll left"),
    ) {
        state.step_page(-1);
        stepped = true;
    }
    if stepped {
        let needs_anim = state.is_animating();
        ui.ctx().data_mut(|d| d.insert_temp(state_id, state));
        if needs_anim {
            mark_active(ui.ctx());
            ui.ctx().request_repaint();
        }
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

/// Reusable 144 Hz horizontal smooth-scrolling shelf with rolling-window pointer drag inertia,
/// wheel/touchpad glide, card-stride-snapped header steppers, clean viewport clipping (no edge-fade bands),
/// `is_rect_visible` card culling, and strict 0% idle GPU sleep once settled.
pub struct SmoothShelf<'a> {
    shelf_id: &'a str,
    card_stride: f32,
    reset_scroll: bool,
    drag_scroll: bool,
}

impl<'a> SmoothShelf<'a> {
    pub fn new(shelf_id: &'a str, _theme: &'a BongTheme) -> Self {
        Self {
            shelf_id,
            card_stride: 0.0,
            reset_scroll: false,
            drag_scroll: true,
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

    /// Enables or disables horizontal mouse click-drag scrolling on the shelf.
    /// Shift+wheel, horizontal touchpad scrolling, and stepper buttons remain active either way.
    pub fn drag_scroll(mut self, enabled: bool) -> Self {
        self.drag_scroll = enabled;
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

        let (now, primary_down) = ui.input(|i| (i.time, i.pointer.primary_down()));
        let raw_elapsed = state.last_time.map(|prev| (now - prev).max(0.0));
        if raw_elapsed.is_some_and(|e| e > STALE_ANIM_SECS) && !state.dragging {
            state.settle_now();
        }
        let dt = raw_elapsed
            .map(|e| e.clamp(0.001, 0.05) as f32)
            .unwrap_or(1.0 / 60.0);

        let mut drag_moved_h = false;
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

            if !self.drag_scroll {
                if state.dragging {
                    state.end_drag(1.0);
                }
            } else if let Some(drag_rect) = state.last_rect {
                let drag_id = Id::new(("bong_smooth_shelf_drag", self.shelf_id));
                let drag_resp = ui.interact(drag_rect, drag_id, Sense::drag());
                let started_now = drag_resp.drag_started_by(egui::PointerButton::Primary);
                let mut vertical_step_dt = dt;
                if started_now {
                    state.begin_drag();
                    state.last_input_time = Some(now);
                    let delta = ui
                        .input(|i| i.pointer.latest_pos().zip(i.pointer.press_origin()))
                        .map_or_else(|| drag_resp.drag_delta(), |(p, o)| p - o);
                    if delta != Vec2::ZERO {
                        let prev_x = state.current_x;
                        if state.update_drag(delta, dt) {
                            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                            drag_moved_h = (state.current_x - prev_x).abs() > 0.001;
                        }
                    }
                } else if drag_resp.dragged_by(egui::PointerButton::Primary) {
                    if !state.dragging {
                        state.begin_drag();
                        state.last_input_time = Some(now);
                    }
                    if state.last_input_time != Some(now) {
                        let step_dt = state
                            .last_input_time
                            .map(|prev| (now - prev).clamp(0.001, 0.1) as f32)
                            .unwrap_or(dt);
                        vertical_step_dt = step_dt;
                        state.last_input_time = Some(now);
                        let delta = drag_resp.drag_delta();
                        let prev_x = state.current_x;
                        if state.update_drag(delta, step_dt) {
                            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                            drag_moved_h = (state.current_x - prev_x).abs() > 0.001;
                        }
                    } else if state.drag_axis_locked == Some(true) {
                        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                    }
                }

                if state.dragging
                    && state.drag_axis_locked == Some(false)
                    && crate::ui::classic::widgets::handoff_vertical_scroll_drag(
                        ui.ctx(),
                        state.drag_accum.y,
                        vertical_step_dt,
                    )
                {
                    state.end_drag(1.0);
                } else if drag_resp.drag_stopped() {
                    if drag_resp.drag_stopped_by(egui::PointerButton::Primary) {
                        let step_dt = state
                            .last_input_time
                            .map(|prev| (now - prev).clamp(0.0, 0.5) as f32)
                            .unwrap_or(0.0);
                        let delta = drag_resp.drag_delta();
                        if delta != Vec2::ZERO && state.last_input_time != Some(now) {
                            let _ = state.update_drag(delta, step_dt.max(0.001));
                            state.end_drag(0.0);
                        } else {
                            state.end_drag(step_dt);
                        }
                    } else {
                        state.end_drag(1.0);
                    }
                }
            }
        }

        // Safety liveness guard: if `drag_stopped()` was missed (view/vibe reload, Now Playing,
        // popup menu, or Alt-Tab focus loss), never leave `state.dragging` latched in `ctx.data`.
        if state.dragging && !primary_down && !self.reset_scroll {
            let release_dt = state
                .last_input_time
                .map(|prev| (now - prev).clamp(0.0, 0.5) as f32)
                .unwrap_or(1.0);
            state.end_drag(release_dt);
        }

        let still_anim = if self.reset_scroll {
            state = SmoothShelfState {
                card_stride: self.card_stride,
                ..Default::default()
            };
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

        let raw_max = (out.content_size.x - out.inner_rect.width()).max(0.0);
        let was_overflowing = state.is_overflowing();
        let new_max = if was_overflowing {
            if raw_max < 0.25 { 0.0 } else { raw_max }
        } else if raw_max <= 1.0 {
            0.0
        } else {
            raw_max
        };
        state.max_scroll = new_max;
        state.viewport_w = out.inner_rect.width().max(1.0);
        state.current_x = state.current_x.clamp(0.0, new_max);
        state.target_x = state.target_x.clamp(0.0, new_max);
        if new_max <= 0.25 {
            state.velocity_x = 0.0;
            state.coasting = false;
        }
        // `egui 0.31` returns pre-content `prepared.inner_rect` from `ScrollArea::show`, whose
        // height is clamped to `ui.available_height()` (0.0 for shelves below an outer vertical
        // `ScrollArea`'s initial viewport fold, and over-tall for top shelves). Use `content_size.y`
        // to match `Prepared::end` for horizontal `auto_shrink([false, true])`.
        let shelf_rect = Rect::from_min_size(
            out.inner_rect.min,
            vec2(out.inner_rect.width(), out.content_size.y.max(0.0)),
        );
        state.last_rect = Some(shelf_rect);
        state.scroll_id = Some(out.id);
        let now_overflowing = state.is_overflowing();

        let autonomous_anim = !state.dragging && (still_anim || state.is_animating());
        let scroll_pace_now = drag_moved_h || autonomous_anim;
        state.last_time = if autonomous_anim { Some(now) } else { None };
        ui.ctx().data_mut(|d| d.insert_temp(state_id, state));

        if scroll_pace_now {
            mark_active(ui.ctx());
        }
        if autonomous_anim || was_overflowing != now_overflowing {
            ui.ctx().request_repaint();
        }

        out.inner
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::ui::classic::preset::{AppearanceConfig, PresetId, ThemeMode};
    use crate::ui::classic::theme::ThemePreset;
    use crate::ui::fonts::configure_vietnamese_fonts;
    use egui::{ Color32, Frame, Pos2 };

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
    fn softened_stepper_glide_converges_frame_rate_independently_and_auto_sleeps() {
        assert!((8.5..=9.0).contains(&SHELF_GLIDE_SPEED));
        let run_for = |dt: f32, total_secs: f32| -> f32 {
            let mut s = SmoothShelfState {
                current_x: 0.0,
                target_x: 624.0,
                max_scroll: 1200.0,
                viewport_w: 800.0,
                card_stride: 156.0,
                ..Default::default()
            };
            let steps = (total_secs / dt).round() as usize;
            for _ in 0..steps {
                let _ = s.advance(dt);
            }
            s.current_x
        };

        let x144 = run_for(1.0 / 144.0, 0.25);
        let x60 = run_for(1.0 / 60.0, 0.25);
        assert!(
            (x144 - x60).abs() < 2.0,
            "144Hz ({x144}) and 60Hz ({x60}) glide diverged"
        );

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
            assert!(frames < 240, "SmoothShelf did not settle in finite frames");
        }
        assert!(frames > 20, "softened ~8.8 glide should ease smoothly, got {frames} frames");
        assert_eq!(s.current_x, 624.0);
        assert_eq!(s.velocity_x, 0.0);
        assert!(!s.is_animating());
    }

    #[test]
    fn rolling_window_drag_inertia_coasts_proportionally_and_ignores_zero_delta_release() {
        assert!((4.5..=5.0).contains(&SHELF_COAST_FRICTION));
        let card_stride = 154.0_f32;
        let dt = 1.0 / 144.0;

        let run_flick = |px_per_frame: f32, coast_dt: f32| -> (f32, usize) {
            let mut s = SmoothShelfState {
                max_scroll: 2400.0,
                viewport_w: 800.0,
                card_stride,
                ..Default::default()
            };
            s.begin_drag();
            // 9 frames (~62.5ms) of steady flick movement
            for _ in 0..9 {
                let _ = s.update_drag(vec2(-px_per_frame, 0.5), dt);
            }
            let release_x = s.current_x;
            // Zero-delta pause frame right before finger lift must NOT kill flick momentum
            let _ = s.update_drag(Vec2::ZERO, dt);
            s.end_drag(dt);
            assert!(s.coasting, "flick must enter free momentum coasting");

            let mut coast_frames = 0;
            while s.advance(coast_dt) {
                coast_frames += 1;
                assert!(coast_frames < 300, "inertia coast failed to auto-sleep");
            }
            assert_eq!(s.velocity_x, 0.0);
            assert!(!s.coasting);
            assert!(!s.is_animating());
            (s.current_x - release_x, coast_frames)
        };

        // Light flick (~1150 px/s -> ~8px/frame at 144 Hz) glides ~1-2 cards
        let (light_dist, _) = run_flick(8.0, 1.0 / 144.0);
        assert!(
            (card_stride * 0.9..=card_stride * 2.5).contains(&light_dist),
            "light flick should coast ~1-2 cards, got {light_dist}px"
        );

        // Strong flick (~3170 px/s -> ~22px/frame at 144 Hz) coasts ~4-5 cards
        let (strong_144, frames_144) = run_flick(22.0, 1.0 / 144.0);
        let (strong_60, _) = run_flick(22.0, 1.0 / 60.0);
        assert!(
            (card_stride * 3.5..=card_stride * 5.8).contains(&strong_144),
            "strong flick should coast ~4-5 cards, got {strong_144}px"
        );
        assert!(frames_144 > 30);
        assert!(
            (strong_144 - strong_60).abs() < 2.0,
            "144Hz ({strong_144}) vs 60Hz ({strong_60}) coast distance diverged"
        );

        // Drag + hold stationary > 80ms before release -> ages out rolling window, zero fling
        let mut held = SmoothShelfState {
            max_scroll: 2400.0,
            viewport_w: 800.0,
            ..Default::default()
        };
        held.begin_drag();
        for _ in 0..8 {
            let _ = held.update_drag(vec2(-18.0, 0.0), dt);
        }
        let stopped_x = held.current_x;
        for _ in 0..15 {
            let _ = held.update_drag(Vec2::ZERO, dt); // > 100ms stationary hold
        }
        held.end_drag(dt);
        assert!(!held.coasting);
        assert_eq!(held.velocity_x, 0.0);
        assert_eq!(held.current_x, stopped_x);
        assert!(!held.advance(dt));
    }

    #[test]
    fn inertia_coasting_clamps_and_zeroes_velocity_immediately_on_boundary_hit() {
        let dt = 1.0 / 144.0;
        // Right boundary (`max_scroll`) stop
        let mut right = SmoothShelfState {
            current_x: 920.0,
            target_x: 920.0,
            max_scroll: 1000.0,
            viewport_w: 800.0,
            ..Default::default()
        };
        right.begin_drag();
        for _ in 0..6 {
            let _ = right.update_drag(vec2(-10.0, 0.0), dt); // moves 920 -> 980 at ~1440 px/s
        }
        right.end_drag(0.0);
        assert!(right.coasting);
        let mut steps = 0;
        while right.advance(dt) {
            steps += 1;
            assert!(steps < 30);
        }
        assert_eq!(right.current_x, 1000.0);
        assert_eq!(right.target_x, 1000.0);
        assert_eq!(right.velocity_x, 0.0, "right boundary hit must zero velocity immediately");
        assert!(!right.coasting);
        assert!(!right.is_animating());

        // Left boundary (`0.0`) stop
        let mut left = SmoothShelfState {
            current_x: 80.0,
            target_x: 80.0,
            max_scroll: 1000.0,
            viewport_w: 800.0,
            ..Default::default()
        };
        left.begin_drag();
        for _ in 0..6 {
            let _ = left.update_drag(vec2(10.0, 0.0), dt); // moves 80 -> 20 at ~-1440 px/s
        }
        left.end_drag(0.0);
        assert!(left.coasting);
        let mut left_steps = 0;
        while left.advance(dt) {
            left_steps += 1;
            assert!(left_steps < 30);
        }
        assert_eq!(left.current_x, 0.0);
        assert_eq!(left.target_x, 0.0);
        assert_eq!(left.velocity_x, 0.0, "left boundary hit must zero velocity immediately");
        assert!(!left.coasting);
        assert!(!left.is_animating());
    }

    #[test]
    fn drag_threshold_preserves_clicks_and_ignores_vertical_swipes() {
        let mut s = SmoothShelfState {
            max_scroll: 1200.0,
            viewport_w: 800.0,
            ..Default::default()
        };
        s.begin_drag();
        assert!(!s.update_drag(vec2(-4.0, 1.0), 1.0 / 144.0));
        assert_eq!(s.current_x, 0.0);
        assert!(!s.is_animating(), "sub-threshold drag must not mark animating");

        // Vertical swipe once threshold crossed must NOT lock horizontal drag
        assert!(!s.update_drag(vec2(-2.0, 12.0), 1.0 / 144.0));
        assert_eq!(s.drag_axis_locked, Some(false));
        assert_eq!(s.current_x, 0.0);
        assert!(!s.is_animating(), "vertical drag must not mark shelf animating");
        s.end_drag(0.0);
        assert_eq!(s.target_x, 0.0);
        assert_eq!(s.velocity_x, 0.0);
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
    fn zero_drift_idle_state_has_no_edge_fade_mesh_and_recovers_from_missed_drag_release() {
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

        // 1. Non-overflowing shelf: hides chevrons, emits 0 edge-fade meshes, `is_active == false`.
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
        assert!(!is_active(&ctx), "untouched non-overflowing shelf must have active == false");

        // 2. Overflowing shelf: untouched frames must have zero drift, `is_active == false`,
        //    0 edge-fade meshes at start/mid/end, and settle to 0 Hz (`Duration::MAX`).
        let render_ov = |time: f64, events: Vec<egui::Event>, render_shelf: bool| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    begin_frame(ctx);
                    egui::CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                        if render_shelf {
                            render_shelf_header(ui, &theme, "Overflow", "test_ov", true);
                            SmoothShelf::new("test_ov", &theme)
                                .card_stride(156.0)
                                .show(ui, |ui| {
                                    ui.allocate_exact_size(vec2(1400.0, 120.0), Sense::hover());
                                });
                        }
                    });
                },
            )
        };
        let _ = render_ov(0.0, Vec::new(), true);
        assert!(!is_active(&ctx), "frame 1 overflow discovery must keep active == false");
        let f2 = render_ov(0.016, Vec::new(), true);
        assert!(!is_active(&ctx), "frame 2 settled shelf must keep active == false");
        let f3 = render_ov(0.032, Vec::new(), true);
        assert!(!is_active(&ctx), "frame 3 untouched shelf must keep active == false");
        assert_eq!(
            f3.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
            Duration::MAX,
            "untouched SmoothShelf must sleep at 0 Hz (Duration::MAX)"
        );
        assert_eq!(shelf_scroll_offset_and_id(&ctx, "test_ov").0, 0.0);

        // Verify 0 edge-fade quad meshes across start, mid-scroll, and max_scroll
        // (untextured gradient meshes use TextureId::default(), distinct from SVG IconAtlas quads).
        let count_fade_meshes = |out: &egui::FullOutput| {
            out.shapes
                .iter()
                .filter(|cs| {
                    matches!(
                        &cs.shape,
                        egui::Shape::Mesh(m)
                            if m.texture_id == egui::TextureId::default()
                                && (m.vertices.len() == 4 || m.vertices.len() == 8)
                    )
                })
                .count()
        };
        assert_eq!(count_fade_meshes(&f2), 0, "edge-fade mesh must be completely removed at x=0");

        ctx.data_mut(|d| {
            let mut st = d.get_temp::<SmoothShelfState>(shelf_state_id("test_ov")).expect("state");
            st.current_x = 200.0;
            st.target_x = 200.0;
            d.insert_temp(shelf_state_id("test_ov"), st);
        });
        let mid_out = render_ov(0.048, Vec::new(), true);
        assert_eq!(count_fade_meshes(&mid_out), 0, "edge-fade mesh must be completely removed mid-scroll");
        assert!(!is_active(&ctx));

        // 3. Regression test for 18-21% GPU latch: press inside shelf, then release while shelf is
        //    unmounted (e.g. Now Playing fullscreen / Explore vibe reload), then return to shelf.
        let shelf_pt = Pos2::new(220.0, 90.0);
        let _ = render_ov(
            0.064,
            vec![
                egui::Event::PointerMoved(shelf_pt),
                egui::Event::PointerButton {
                    pos: shelf_pt,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            true,
        );
        assert!(!is_active(&ctx), "0px pointer-down must not activate PaceMode::Scroll");

        // Release occurs while shelf is culled (render_shelf = false)
        let _ = render_ov(
            0.080,
            vec![egui::Event::PointerButton {
                pos: shelf_pt,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
            false,
        );

        // Returning to shelf must auto-clear `dragging` and sleep at 0 Hz!
        let _ = render_ov(0.096, Vec::new(), true);
        let settled_after = render_ov(0.112, Vec::new(), true);
        let st_after = ctx
            .data(|d| d.get_temp::<SmoothShelfState>(shelf_state_id("test_ov")))
            .expect("state");
        assert!(!st_after.dragging, "missed drag_stopped must auto-clear dragging");
        assert!(!is_active(&ctx), "returning from Now Playing/reload must not lock Scroll pacer");
        assert_eq!(
            settled_after.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
            Duration::MAX,
            "shelf must return strictly to 0 Hz idle after missed release"
        );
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

    #[test]
    fn live_egui_pointer_flick_coasts_with_scroll_pacing_and_auto_sleeps() {
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let theme = BongTheme::from_preset(ThemePreset::BongWarm);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(600.0, 220.0));
        let run_frame = |events: Vec<egui::Event>, t: f64| -> egui::FullOutput {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(t),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    begin_frame(ctx);
                    egui::CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                        SmoothShelf::new("live_flick", &theme)
                            .card_stride(154.0)
                            .show(ui, |ui| {
                                ui.allocate_exact_size(vec2(2600.0, 140.0), Sense::hover());
                            });
                    });
                },
            )
        };

        let _ = run_frame(Vec::new(), 0.0);
        let _ = run_frame(Vec::new(), 0.01);
        let start = Pos2::new(420.0, 80.0);
        let _ = run_frame(
            vec![
                egui::Event::PointerMoved(start),
                egui::Event::PointerButton {
                    pos: start,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            0.02,
        );

        let dt = 1.0 / 144.0;
        let mut t = 0.02;
        let mut x = start.x;
        for _ in 0..8 {
            t += dt;
            x -= 20.0;
            let _ = run_frame(vec![egui::Event::PointerMoved(Pos2::new(x, 80.0))], t);
            assert!(is_active(&ctx), "active horizontal drag must mark PaceMode::Scroll");
        }

        // Release pointer after a 1-frame zero-delta lift pause
        t += dt;
        let _ = run_frame(Vec::new(), t);
        t += dt;
        let rel_out = run_frame(
            vec![egui::Event::PointerButton {
                pos: Pos2::new(x, 80.0),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
            t,
        );
        let x_at_release = shelf_scroll_offset_and_id(&ctx, "live_flick").0;
        assert!(is_active(&ctx), "release frame must enter autonomous coasting");
        assert_eq!(
            rel_out.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
            Duration::ZERO
        );

        let mut coast_frames = 0;
        let mut last_out = rel_out;
        while is_active(&ctx) {
            t += dt;
            last_out = run_frame(Vec::new(), t);
            coast_frames += 1;
            assert!(coast_frames < 300, "live coasting failed to auto-sleep");
        }
        let x_final = shelf_scroll_offset_and_id(&ctx, "live_flick").0;
        assert!(
            x_final - x_at_release > 400.0,
            "live flick must coast across multiple cards, got {} -> {}",
            x_at_release,
            x_final
        );
        assert!(!is_active(&ctx));
        // Drain egui's 1-frame `outstanding` post-animation settle pass, then verify strict 0 Hz idle.
        let idle_out = run_frame(Vec::new(), t + dt);
        assert!(!is_active(&ctx));
        assert_eq!(shelf_scroll_offset_and_id(&ctx, "live_flick").0, x_final);
        assert_eq!(
            idle_out.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
            Duration::MAX,
            "settled shelf must strictly stop repainting"
        );
        let _ = last_out;
    }

    #[test]
    fn drag_scroll_disabled_yields_mouse_drag_to_row_drag_while_wheel_still_scrolls() {
        use crate::ui::row_drag::{self, RowDrag};
        use bong::models::Track;

        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let theme = BongTheme::from_preset(ThemePreset::BongWarm);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(480.0, 260.0));
        let list_id = Id::new("shelf_row_drag_test");
        let track = Track {
            id: 77,
            title: "Shelf Track".into(),
            artist: "Shelf Artist".into(),
            duration_ms: 180_000,
            artwork_url: None,
            waveform_url: None,
            permalink_url: "https://soundcloud.com/test/shelf-track".into(),
            transcodings: Vec::new(),
        };
        let mut drag: Option<RowDrag> = None;

        let run = |drag: &mut Option<RowDrag>, events: Vec<egui::Event>, time: f64| {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    begin_frame(ctx);
                    egui::CentralPanel::default()
                        .frame(Frame::NONE)
                        .show(ctx, |ui| {
                            SmoothShelf::new("queue_open_shelf", &theme)
                                .card_stride(156.0)
                                .drag_scroll(false)
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 12.0;
                                        for i in 0..10 {
                                            let card_rect =
                                                Rect::from_min_size(ui.cursor().min, vec2(144.0, 180.0));
                                            row_drag::grip_rect(
                                                ui,
                                                drag,
                                                list_id,
                                                i,
                                                &track,
                                                card_rect,
                                            );
                                            let _ = ui.allocate_exact_size(
                                                vec2(144.0, 180.0),
                                                Sense::click(),
                                            );
                                        }
                                    });
                                });
                        });
                },
            );
        };

        // Prime layout so shelf knows it overflows.
        run(&mut drag, vec![], 0.0);
        assert!(shelf_is_overflowing(&ctx, "queue_open_shelf"));

        // Drag card 0 horizontally while drag_scroll(false) -> row_drag picks it up, shelf stays at x=0.
        let p0 = Pos2::new(60.0, 80.0);
        run(&mut drag, vec![egui::Event::PointerMoved(p0)], 0.02);
        run(
            &mut drag,
            vec![egui::Event::PointerButton {
                pos: p0,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
            0.04,
        );
        run(&mut drag, vec![egui::Event::PointerMoved(Pos2::new(140.0, 80.0))], 0.06);
        run(&mut drag, vec![egui::Event::PointerMoved(Pos2::new(220.0, 80.0))], 0.08);
        assert!(
            row_drag::is_dragging(&drag),
            "with drag_scroll(false), dragging a shelf card must engage row_drag"
        );
        assert_eq!(
            shelf_scroll_offset_and_id(&ctx, "queue_open_shelf").0,
            0.0,
            "with drag_scroll(false), mouse drag must not horizontally scroll the shelf"
        );

        // Release and confirm Shift+wheel still scrolls the shelf horizontally.
        drag = None;
        run(
            &mut drag,
            vec![egui::Event::PointerButton {
                pos: Pos2::new(220.0, 80.0),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
            0.10,
        );
        run(
            &mut drag,
            vec![
                egui::Event::PointerMoved(p0),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: vec2(0.0, -120.0),
                    modifiers: egui::Modifiers::SHIFT,
                },
            ],
            0.12,
        );
        run(&mut drag, vec![], 0.14);
        assert!(
            shelf_scroll_offset_and_id(&ctx, "queue_open_shelf").0 > 5.0,
            "Shift+wheel must still scroll SmoothShelf when drag_scroll is disabled"
        );
    }
}
