use std::collections::VecDeque;
use std::time::{Duration, Instant};

use egui::{Event, Modifiers, MouseWheelUnit, Vec2};

pub const NOTCH_PX: f32 = 70.0;
pub const GLIDE_TAU_SECS: f32 = 0.06;
pub const COAST_TAU_SECS: f32 = 0.25;
pub const SPEED_WINDOW_SECS: f32 = 0.15;
pub const STOP_EPSILON: f32 = 0.25;

/// Smooth mouse-wheel exponential glide + touchpad pixel momentum coast filter.
#[derive(Debug, Default)]
pub struct Glide {
    pending: Vec2,
    last_step_at: Option<Instant>,
    modifiers: Modifiers,
    point_samples: VecDeque<(Instant, Vec2)>,
    coast_velocity: Vec2,
    coast_modifiers: Modifiers,
    last_point_at: Option<Instant>,
}

impl Glide {
    pub fn is_active(&self) -> bool {
        self.pending.length() >= STOP_EPSILON
            || (self.coast_velocity.length() * (1.0 / 60.0)) >= STOP_EPSILON
    }

    pub fn clear(&mut self) {
        self.pending = Vec2::ZERO;
        self.last_step_at = None;
        self.point_samples.clear();
        self.coast_velocity = Vec2::ZERO;
        self.last_point_at = None;
    }

    /// Converts discrete line-wheel events into smooth exponential `Point` deltas (or applies
    /// them immediately when `smooth_scroll == false`), and coasts touchpad pixel momentum.
    /// Returns `true` only while remaining motion is `>= STOP_EPSILON` (zero idle wakeups once settled).
    pub fn filter_with_mode(
        &mut self,
        events: &mut Vec<Event>,
        now: Instant,
        smooth_scroll: bool,
    ) -> bool {
        if !smooth_scroll {
            self.clear();
            let mut out = Vec::with_capacity(events.len());
            for ev in std::mem::take(events) {
                match ev {
                    Event::MouseWheel {
                        unit: MouseWheelUnit::Line,
                        delta,
                        modifiers,
                    } if !(modifiers.ctrl || modifiers.command) => {
                        out.push(Event::MouseWheel {
                            unit: MouseWheelUnit::Point,
                            delta: delta * NOTCH_PX,
                            modifiers,
                        });
                    }
                    other => out.push(other),
                }
            }
            *events = out;
            return false;
        }

        let dt = self
            .last_step_at
            .map(|prev| {
                now.saturating_duration_since(prev)
                    .as_secs_f32()
                    .clamp(0.001, 0.05)
            })
            .unwrap_or(1.0 / 60.0);

        let mut saw_point_this_frame = false;
        let mut out = Vec::with_capacity(events.len() + 2);
        for ev in std::mem::take(events) {
            match ev {
                Event::MouseWheel {
                    unit,
                    delta,
                    modifiers,
                } => {
                    if modifiers.ctrl || modifiers.command {
                        out.push(Event::MouseWheel {
                            unit,
                            delta,
                            modifiers,
                        });
                    } else if unit == MouseWheelUnit::Line {
                        self.point_samples.clear();
                        self.coast_velocity = Vec2::ZERO;
                        self.last_point_at = None;

                        let px = delta * NOTCH_PX;
                        if px.x != 0.0
                            && self.pending.x != 0.0
                            && px.x.signum() != self.pending.x.signum()
                        {
                            self.pending.x = 0.0;
                        }
                        if px.y != 0.0
                            && self.pending.y != 0.0
                            && px.y.signum() != self.pending.y.signum()
                        {
                            self.pending.y = 0.0;
                        }
                        self.pending += px;
                        self.modifiers = modifiers;
                    } else {
                        self.pending = Vec2::ZERO;
                        if unit == MouseWheelUnit::Point {
                            saw_point_this_frame = true;
                            if delta.x != 0.0
                                && self.coast_velocity.x != 0.0
                                && delta.x.signum() != self.coast_velocity.x.signum()
                            {
                                self.coast_velocity.x = 0.0;
                                self.point_samples.clear();
                            }
                            if delta.y != 0.0
                                && self.coast_velocity.y != 0.0
                                && delta.y.signum() != self.coast_velocity.y.signum()
                            {
                                self.coast_velocity.y = 0.0;
                                self.point_samples.clear();
                            }
                            self.point_samples.push_back((now, delta));
                            let cutoff = Duration::from_secs_f32(SPEED_WINDOW_SECS);
                            while let Some(&(ts, _)) = self.point_samples.front() {
                                if now.saturating_duration_since(ts) > cutoff {
                                    self.point_samples.pop_front();
                                } else {
                                    break;
                                }
                            }
                            if self.point_samples.len() >= 2 {
                                let first_ts = self.point_samples.front().map(|(t, _)| *t).unwrap_or(now);
                                let span = now.saturating_duration_since(first_ts).as_secs_f32();
                                if span >= 0.008 {
                                    let sum: Vec2 = self
                                        .point_samples
                                        .iter()
                                        .fold(Vec2::ZERO, |acc, &(_, d)| acc + d);
                                    let vel = sum / span;
                                    let len = vel.length();
                                    self.coast_velocity = if len > 4000.0 {
                                        vel * (4000.0 / len)
                                    } else {
                                        vel
                                    };
                                    self.coast_modifiers = modifiers;
                                }
                            }
                            self.last_point_at = Some(now);
                            self.last_step_at = Some(now);
                        } else {
                            self.point_samples.clear();
                            self.coast_velocity = Vec2::ZERO;
                            self.last_point_at = None;
                            self.last_step_at = None;
                        }
                        out.push(Event::MouseWheel {
                            unit,
                            delta,
                            modifiers,
                        });
                    }
                }
                other => out.push(other),
            }
        }

        if self.pending.length() >= STOP_EPSILON {
            let factor = 1.0 - (-dt / GLIDE_TAU_SECS).exp();
            let mut step = self.pending * factor;
            self.pending -= step;

            if self.pending.length() < STOP_EPSILON {
                step += self.pending;
                self.pending = Vec2::ZERO;
                self.last_step_at = None;
            } else {
                self.last_step_at = Some(now);
            }

            out.push(Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta: step,
                modifiers: self.modifiers,
            });
        } else {
            self.pending = Vec2::ZERO;
            if !saw_point_this_frame {
                let can_coast = self.last_point_at.is_some_and(|t| {
                    now.saturating_duration_since(t) >= Duration::from_millis(12)
                });
                if can_coast {
                    let step = self.coast_velocity * dt;
                    if step.length() >= STOP_EPSILON {
                        out.push(Event::MouseWheel {
                            unit: MouseWheelUnit::Point,
                            delta: step,
                            modifiers: self.coast_modifiers,
                        });
                        self.coast_velocity *= (-dt / COAST_TAU_SECS).exp();
                        self.last_step_at = Some(now);
                        if (self.coast_velocity * (1.0 / 60.0)).length() < STOP_EPSILON {
                            self.coast_velocity = Vec2::ZERO;
                            self.last_point_at = None;
                            self.last_step_at = None;
                            self.point_samples.clear();
                        }
                    } else {
                        self.coast_velocity = Vec2::ZERO;
                        self.last_point_at = None;
                        self.last_step_at = None;
                        self.point_samples.clear();
                    }
                }
            }
        }

        *events = out;
        self.is_active()
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn filter(&mut self, events: &mut Vec<Event>, now: Instant) -> bool {
        self.filter_with_mode(events, now, true)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use egui::vec2;

    use super::*;

    #[test]
    fn single_notch_glides_to_exact_notch_px_distance() {
        let mut glide = Glide::default();
        let mut now = Instant::now();
        let mut events = vec![Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: vec2(0.0, -1.0),
            modifiers: Modifiers::NONE,
        }];

        let mut total_y = 0.0_f32;
        let mut frames = 0;
        loop {
            let active = glide.filter(&mut events, now);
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
            assert!(frames < 120, "glide did not settle in reasonable frames");
            now += Duration::from_millis(16);
        }

        assert!(frames > 1);
        assert!((total_y + NOTCH_PX).abs() < 0.01);
        assert!(!glide.is_active());
    }

    #[test]
    fn smooth_scroll_disabled_applies_immediate_notch_with_zero_glide() {
        let mut glide = Glide::default();
        let mut events = vec![Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: vec2(0.0, -1.0),
            modifiers: Modifiers::NONE,
        }];
        let active = glide.filter_with_mode(&mut events, Instant::now(), false);
        assert!(!active);
        assert!(!glide.is_active());
        assert_eq!(events.len(), 1);
        match &events[0] {
            Event::MouseWheel { unit, delta, .. } => {
                assert_eq!(*unit, MouseWheelUnit::Point);
                assert_eq!(*delta, vec2(0.0, -NOTCH_PX));
            }
            other => panic!("unexpected event: {other:?}"),
        }
    }

    #[test]
    fn touchpad_point_momentum_coasts_and_settles_to_zero() {
        let mut glide = Glide::default();
        let mut now = Instant::now();
        for _ in 0..4 {
            let mut evs = vec![Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta: vec2(0.0, -18.0),
                modifiers: Modifiers::NONE,
            }];
            glide.filter_with_mode(&mut evs, now, true);
            now += Duration::from_millis(16);
        }

        let mut coast_y = 0.0_f32;
        let mut coast_frames = 0;
        loop {
            let mut evs = Vec::new();
            let active = glide.filter_with_mode(&mut evs, now, true);
            for ev in evs {
                if let Event::MouseWheel { unit, delta, .. } = ev {
                    assert_eq!(unit, MouseWheelUnit::Point);
                    coast_y += delta.y;
                }
            }
            coast_frames += 1;
            if !active {
                break;
            }
            assert!(coast_frames < 180, "touchpad coast did not settle");
            now += Duration::from_millis(16);
        }
        assert!(coast_frames > 1);
        assert!(coast_y < -5.0);
        assert!(!glide.is_active());
    }

    #[test]
    fn reversing_direction_cancels_remaining_pending_glide() {
        let mut glide = Glide::default();
        let t0 = Instant::now();
        let mut events = vec![Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: vec2(0.0, -2.0),
            modifiers: Modifiers::NONE,
        }];
        assert!(glide.filter(&mut events, t0));
        assert!(glide.pending.y < -80.0);

        let mut reverse_events = vec![Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: vec2(0.0, 1.0),
            modifiers: Modifiers::NONE,
        }];
        glide.filter(&mut reverse_events, t0 + Duration::from_millis(16));
        assert!(glide.pending.y > 0.0 && glide.pending.y < NOTCH_PX);
    }

    #[test]
    fn ctrl_wheel_passes_through_untouched() {
        let mut glide = Glide::default();
        let mut events = vec![Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: vec2(0.0, 1.0),
            modifiers: Modifiers::CTRL,
        }];
        let active = glide.filter(&mut events, Instant::now());
        assert!(!active);
        assert_eq!(events.len(), 1);
        match &events[0] {
            Event::MouseWheel {
                unit,
                delta,
                modifiers,
            } => {
                assert_eq!(*unit, MouseWheelUnit::Line);
                assert_eq!(*delta, vec2(0.0, 1.0));
                assert!(modifiers.ctrl);
            }
            other => panic!("unexpected event: {other:?}"),
        }
    }
}
