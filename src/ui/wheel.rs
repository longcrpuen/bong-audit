//! Smooth scrolling, between the window's wheel events and egui.
//! Ported 1:1 from `ytm-rs-ref/src/ui/wheel.rs` and adapted to `egui 0.31`.

use std::collections::VecDeque;

use egui::{Event, Modifiers, MouseWheelUnit, TouchPhase, Vec2};

/// How far one wheel notch scrolls, in points.
pub const NOTCH_PX: f32 = 70.0;
/// A wheel glide's time constant, seconds (settles in ~0.18 s).
pub const GLIDE: f32 = 0.06;
/// A touchpad coast's time constant, seconds: it goes the lift-off speed × this far.
/// GTK 4's kinetic scrolling slows the same way (friction 4/s).
pub const COAST: f32 = 0.25;
/// How much of a swipe's end sets its lift-off speed, seconds (GTK 4 uses 150 ms too).
const SPEED_WINDOW: f64 = 0.15;

/// How far a touchpad's pixel delta scrolls, in points (`MAGIC_SCROLL_FACTOR`).
pub const TOUCHPAD_SCALE: f32 = 1.5;
/// The fastest a lift-off can coast at, points per second: a hard flick, 6000 touchpad
/// units a second.
const MAX_SPEED: f32 = 6000.0 * TOUCHPAD_SCALE;
/// How long a pause ends a scroll, seconds, as egui's own timeout does.
pub const PAUSE: f64 = 0.15;

pub struct Glide {
    /// Points still to scroll, handed out a frame's share at a time.
    pending: Vec2,
    /// The current glide's time constant, seconds.
    tau: f32,
    mods: Modifiers,
    /// Whether `pending` is a touchpad coast, rather than a wheel glide.
    coasting: bool,
    /// The touchpad swipe's last moves (frame time, time since the frame before, points),
    /// for its lift-off speed.
    swipe: Vec<(f64, f32, Vec2)>,
    /// The last frame's time.
    last_time: f64,
    /// Whether the scroll going on is a mouse wheel's.
    wheel_spin: bool,
    /// The last scroll event's frame time.
    last_scroll: f64,
    /// Whether a touchpad swipe scales up and coasts on after the fingers lift.
    kinetic: bool,
    /// The last part line's frame time: a touchpad's (or a high-res wheel's), so whole
    /// lines glide too until a pause, whatever the setting.
    last_part: f64,
    /// Queued `TouchPhase` metadata per incoming `MouseWheel` window event (`egui 0.31`
    /// `Event::MouseWheel` omits `phase`).
    pending_phases: VecDeque<TouchPhase>,
    /// Whether a mouse wheel's notches glide (Settings › Appearance › Cuộn mượt).
    pub smooth: bool,
}

impl Default for Glide {
    fn default() -> Self {
        Self {
            pending: Vec2::ZERO,
            tau: GLIDE,
            mods: Modifiers::NONE,
            coasting: false,
            swipe: Vec::new(),
            last_time: f64::NEG_INFINITY,
            wheel_spin: false,
            last_scroll: f64::NEG_INFINITY,
            kinetic: !cfg!(target_os = "macos"),
            last_part: f64::NEG_INFINITY,
            pending_phases: VecDeque::new(),
            smooth: true,
        }
    }
}

impl Glide {
    /// Records the OS `TouchPhase` for the next `Event::MouseWheel` passed into `egui`.
    pub fn push_phase(&mut self, phase: TouchPhase) {
        self.pending_phases.push_back(phase);
    }

    /// Takes the queued `TouchPhase` metadata for pre-glide wheel consumers.
    pub fn take_phases(&mut self) -> VecDeque<TouchPhase> {
        std::mem::take(&mut self.pending_phases)
    }

    /// Restores unconsumed `TouchPhase` metadata back to the glide filter.
    pub fn restore_phases(&mut self, phases: VecDeque<TouchPhase>) {
        self.pending_phases = phases;
    }

    /// Rewrites one frame's `events`, at frame time `time` (seconds). `predicted_dt` paces
    /// a wheel glide, as it always has. Returns whether a glide is still going, which
    /// needs another frame.
    pub fn filter(
        &mut self,
        events: &mut Vec<Event>,
        time: f64,
        predicted_dt: f32,
        viewport_h: f32,
    ) -> bool {
        // How long this frame's events took to come in. A swipe's first frame is woken by
        // its first event, so however long the window sat idle before, it counts one frame.
        let gap = ((time - self.last_time) as f32).clamp(0.001, SPEED_WINDOW as f32);
        let first_gap = gap.min(predicted_dt.max(0.001));
        self.last_time = time;

        // A notch anywhere in the frame makes it the wheel's, whatever order its events are in.
        let notched = events.iter().any(|e| {
            matches!(
                e,
                Event::MouseWheel {
                    unit: MouseWheelUnit::Line | MouseWheelUnit::Page,
                    modifiers,
                    ..
                } if !(modifiers.command || modifiers.ctrl)
            )
        });

        // A part line anywhere in the frame makes its whole lines a touchpad's too, and the
        // ones after it until a pause.
        if !cfg!(target_os = "macos")
            && events.iter().any(|e| {
                matches!(
                    e,
                    Event::MouseWheel {
                        unit: MouseWheelUnit::Line,
                        delta,
                        modifiers,
                    } if !(modifiers.command || modifiers.ctrl)
                        && (delta.x.fract() != 0.0 || delta.y.fract() != 0.0)
                )
            })
        {
            self.last_part = time;
        }

        // With smoothing off, the wheel's scroll this frame, all of it, by the modifiers
        // held for it.
        let mut at_once: Vec<(Vec2, Modifiers)> = Vec::new();
        for e in std::mem::take(events) {
            let Event::MouseWheel {
                unit,
                delta,
                modifiers,
            } = e
            else {
                // A click or a key press stops a coast (a wheel glide plays out).
                if matches!(
                    e,
                    Event::PointerButton { pressed: true, .. } | Event::Key { pressed: true, .. }
                ) {
                    self.stop_coast();
                }
                events.push(e);
                continue;
            };

            let phase = self
                .pending_phases
                .pop_front()
                .unwrap_or(TouchPhase::Move);

            if modifiers.command || modifiers.ctrl {
                // Zooming stops a coast, which would otherwise pick up the Ctrl and zoom on.
                self.stop_coast();
                events.push(e);
                continue;
            }

            let new_scroll = time - self.last_scroll > PAUSE || phase == TouchPhase::Start;
            self.wheel_spin = notched || (self.wheel_spin && !new_scroll);
            self.last_scroll = time;

            let px = match unit {
                MouseWheelUnit::Line => delta * NOTCH_PX,
                MouseWheelUnit::Page => delta * viewport_h * 0.8,
                MouseWheelUnit::Point if !self.kinetic => {
                    events.push(e);
                    continue;
                }
                // A wheel's part notch: pass unscaled, suppressing End.
                MouseWheelUnit::Point if self.wheel_spin => {
                    if phase != TouchPhase::End {
                        events.push(e);
                    }
                    continue;
                }
                MouseWheelUnit::Point => {
                    let delta = delta * TOUCHPAD_SCALE;
                    let scaled_ev = Event::MouseWheel {
                        unit,
                        delta,
                        modifiers,
                    };
                    match phase {
                        TouchPhase::Start => {
                            // Fingers on the touchpad stop a coast (a wheel glide plays out).
                            self.stop_coast();
                            self.swipe.clear();
                            self.swipe.push((time, first_gap, delta));
                            events.push(scaled_ev);
                        }
                        TouchPhase::Move => {
                            self.swipe.retain(|(t, ..)| *t > time - SPEED_WINDOW);
                            let move_gap = if self.swipe.is_empty() {
                                self.stop_coast();
                                first_gap
                            } else {
                                gap
                            };
                            self.swipe.push((time, move_gap, delta));
                            events.push(scaled_ev);
                        }
                        TouchPhase::End => {
                            let coast = delta + lift_off_speed(&self.swipe, time) * COAST;
                            if coast.length() >= 0.5 {
                                self.pending += coast;
                                self.tau = COAST;
                                self.coasting = true;
                                self.mods = modifiers;
                            }
                            self.swipe.clear();
                        }
                        TouchPhase::Cancel => {
                            self.swipe.clear();
                            events.push(scaled_ev);
                        }
                    }
                    continue;
                }
            };

            // A notch stops a coast rather than speeding up the rest of it. Reversing
            // direction cancels the remaining glide instead of fighting it.
            self.stop_coast();
            self.swipe.clear();
            let part_line = unit == MouseWheelUnit::Line && time - self.last_part <= PAUSE;
            if self.pending.y * px.y < 0.0 || self.pending.x * px.x < 0.0 {
                self.pending = Vec2::ZERO;
            }
            if !self.smooth && !part_line {
                add(&mut at_once, px, modifiers);
                continue;
            }
            self.pending += px;
            self.tau = GLIDE;
            self.coasting = false;
            self.mods = modifiers;
        }
        self.pending_phases.clear();

        // egui smooths a move of 8 points or more, Shift folding x and y into one, so this
        // goes in steps under that, after the frame's other events.
        for (delta, modifiers) in at_once {
            let n = ((delta.x.abs() + delta.y.abs()) / 7.5).ceil();
            for _ in 0..n as usize {
                events.push(Event::MouseWheel {
                    unit: MouseWheelUnit::Point,
                    delta: delta / n,
                    modifiers,
                });
            }
        }

        if self.pending.length() < 0.5 {
            self.coasting = false;
            self.pending = Vec2::ZERO;
            return false;
        }

        // A coast slows down in real time, however fast the frames come.
        let dt = if self.coasting {
            gap.min(0.05)
        } else {
            predicted_dt.clamp(0.001, 0.05)
        };
        let step = self.pending * (1.0 - (-dt / self.tau).exp());
        self.pending -= step;
        events.push(Event::MouseWheel {
            unit: MouseWheelUnit::Point,
            delta: step,
            modifiers: self.mods,
        });
        true
    }

    /// Drops whatever is still to glide, the wheel's or a coast, and a swipe's coast to come.
    pub fn stop(&mut self) {
        self.pending = Vec2::ZERO;
        self.coasting = false;
        self.swipe.clear();
        self.pending_phases.clear();
    }

    pub fn stop_coast(&mut self) {
        if self.coasting {
            self.pending = Vec2::ZERO;
            self.coasting = false;
        }
    }
}

/// Adds `delta` to the scroll held with `mods`, after any held with others.
fn add(at_once: &mut Vec<(Vec2, Modifiers)>, delta: Vec2, mods: Modifiers) {
    match at_once.last_mut() {
        Some((d, m)) if *m == mods => *d += delta,
        _ if delta != Vec2::ZERO => at_once.push((delta, mods)),
        _ => {}
    }
}

/// A swipe's speed at lift-off at `time`, points per second: its moves over the last
/// [`SPEED_WINDOW`], so fingers that stopped before lifting don't coast, over the time
/// they took to come in (the oldest one over the frame gap before it). `swipe` is in time
/// order.
fn lift_off_speed(swipe: &[(f64, f32, Vec2)], time: f64) -> Vec2 {
    let Some(i) = swipe.iter().position(|(t, ..)| *t > time - SPEED_WINDOW) else {
        return Vec2::ZERO;
    };
    let (first, gap, _) = swipe[i];
    let speed = swipe[i..]
        .iter()
        .fold(Vec2::ZERO, |sum, (.., d)| sum + *d)
        / ((time - first) as f32 + gap);
    if speed.length() > MAX_SPEED {
        speed * (MAX_SPEED / speed.length())
    } else {
        speed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Key, PointerButton, Pos2, vec2};

    const FRAME_144: f32 = 1.0 / 144.0;

    fn wheel_ev(unit: MouseWheelUnit, y: f32, modifiers: Modifiers) -> Event {
        Event::MouseWheel {
            unit,
            delta: vec2(0.0, y),
            modifiers,
        }
    }

    fn kinetic_glide() -> Glide {
        let mut g = Glide {
            kinetic: true,
            ..Glide::default()
        };
        g.filter(&mut Vec::new(), 0.0, FRAME_144, 800.0);
        g
    }

    #[test]
    fn line_notch_glides_with_exponential_ease_out_and_settles() {
        let mut g = kinetic_glide();
        let mut events = vec![wheel_ev(MouseWheelUnit::Line, -1.0, Modifiers::NONE)];
        let mut total_y = 0.0_f32;
        let mut t = 1.0 / 144.0;
        let mut frames = 0;

        loop {
            let active = g.filter(&mut events, t, FRAME_144, 800.0);
            for ev in &events {
                if let Event::MouseWheel { unit, delta, .. } = ev {
                    assert_eq!(*unit, MouseWheelUnit::Point);
                    total_y += delta.y;
                }
            }
            events.clear();
            frames += 1;
            if !active {
                break;
            }
            assert!(frames < 200, "glide failed to settle");
            t += FRAME_144 as f64;
        }

        assert!(frames > 10);
        assert!((total_y + NOTCH_PX).abs() < 0.6);
        assert!(!g.filter(&mut events, t + FRAME_144 as f64, FRAME_144, 800.0));
    }

    #[test]
    fn touchpad_swipe_scales_and_coasts_on_end() {
        assert!(std::hint::black_box(TOUCHPAD_SCALE) <= 1.6);
        let mut g = kinetic_glide();
        let mut t = 0.016_f64;

        g.push_phase(TouchPhase::Start);
        let mut evs = vec![wheel_ev(MouseWheelUnit::Point, -10.0, Modifiers::NONE)];
        assert!(!g.filter(&mut evs, t, 1.0 / 60.0, 800.0));
        assert_eq!(evs.len(), 1);
        assert!(matches!(
            evs[0],
            Event::MouseWheel { delta, .. } if (delta.y + 15.0).abs() < 1e-4
        ));

        t += 0.016;
        g.push_phase(TouchPhase::Move);
        evs = vec![wheel_ev(MouseWheelUnit::Point, -10.0, Modifiers::NONE)];
        assert!(!g.filter(&mut evs, t, 1.0 / 60.0, 800.0));

        t += 0.016;
        g.push_phase(TouchPhase::End);
        evs = vec![wheel_ev(MouseWheelUnit::Point, 0.0, Modifiers::NONE)];
        assert!(g.filter(&mut evs, t, 1.0 / 60.0, 800.0));

        let mut coast_y = 0.0_f32;
        for _ in 0..200 {
            for ev in &evs {
                if let Event::MouseWheel { delta, .. } = ev {
                    coast_y += delta.y;
                }
            }
            evs.clear();
            t += 0.016;
            if !g.filter(&mut evs, t, 1.0 / 60.0, 800.0) {
                break;
            }
        }
        assert!(coast_y < -50.0, "expected coast distance, got {coast_y}");
    }

    #[test]
    fn ctrl_wheel_passes_through_untouched_and_stops_coast() {
        let mut g = kinetic_glide();
        let mut t = 0.016_f64;
        g.push_phase(TouchPhase::Start);
        let mut evs = vec![wheel_ev(MouseWheelUnit::Point, -10.0, Modifiers::NONE)];
        g.filter(&mut evs, t, 1.0 / 60.0, 800.0);
        t += 0.016;
        g.push_phase(TouchPhase::End);
        evs = vec![wheel_ev(MouseWheelUnit::Point, -2.0, Modifiers::NONE)];
        assert!(g.filter(&mut evs, t, 1.0 / 60.0, 800.0));

        t += 0.016;
        evs = vec![wheel_ev(MouseWheelUnit::Line, 1.0, Modifiers::CTRL)];
        assert!(!g.filter(&mut evs, t, 1.0 / 60.0, 800.0));
        assert_eq!(evs.len(), 1);
        assert!(matches!(
            evs[0],
            Event::MouseWheel {
                unit: MouseWheelUnit::Line,
                delta,
                modifiers,
            } if delta == vec2(0.0, 1.0) && modifiers.ctrl
        ));
    }

    #[test]
    fn click_stops_coast_but_preserves_wheel_glide() {
        let mut g = kinetic_glide();
        let mut t = 0.016_f64;

        // Start a touchpad coast, then click -> coast stops immediately.
        g.push_phase(TouchPhase::Start);
        let mut evs = vec![wheel_ev(MouseWheelUnit::Point, -12.0, Modifiers::NONE)];
        g.filter(&mut evs, t, 1.0 / 60.0, 800.0);
        t += 0.016;
        g.push_phase(TouchPhase::End);
        evs = vec![wheel_ev(MouseWheelUnit::Point, 0.0, Modifiers::NONE)];
        assert!(g.filter(&mut evs, t, 1.0 / 60.0, 800.0));

        t += 0.016;
        evs = vec![Event::PointerButton {
            pos: Pos2::ZERO,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        }];
        assert!(!g.filter(&mut evs, t, 1.0 / 60.0, 800.0));

        // Wheel glide stays active across a key press.
        t += 0.2;
        evs = vec![wheel_ev(MouseWheelUnit::Line, -1.0, Modifiers::NONE)];
        assert!(g.filter(&mut evs, t, FRAME_144, 800.0));
        t += FRAME_144 as f64;
        evs = vec![Event::Key {
            key: Key::ArrowDown,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }];
        assert!(g.filter(&mut evs, t, FRAME_144, 800.0));
    }

    #[test]
    fn smooth_false_scrolls_whole_notches_instantly_in_sub_8pt_chunks() {
        let mut g = Glide {
            smooth: false,
            ..kinetic_glide()
        };
        let mut evs = vec![wheel_ev(MouseWheelUnit::Line, -1.0, Modifiers::NONE)];
        let active = g.filter(&mut evs, 0.1, FRAME_144, 800.0);
        assert!(!active);
        assert!(evs.len() >= 10);
        let mut total = 0.0_f32;
        for ev in &evs {
            if let Event::MouseWheel { unit, delta, .. } = ev {
                assert_eq!(*unit, MouseWheelUnit::Point);
                assert!(delta.x.abs() + delta.y.abs() < 8.0);
                total += delta.y;
            }
        }
        assert!((total + NOTCH_PX).abs() < 1e-4);
    }
}
