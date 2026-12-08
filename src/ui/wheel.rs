use std::time::Instant;

use egui::{Event, Modifiers, MouseWheelUnit, Vec2};

pub const NOTCH_PX: f32 = 70.0;
pub const GLIDE_TAU_SECS: f32 = 0.06;
pub const STOP_EPSILON: f32 = 0.5;

/// Smooth exponential mouse-wheel scroll glide filter.
#[derive(Debug, Default)]
pub struct Glide {
    pending: Vec2,
    last_step_at: Option<Instant>,
    modifiers: Modifiers,
}

impl Glide {
    pub fn is_active(&self) -> bool {
        self.pending.length() >= STOP_EPSILON
    }

    /// Converts discrete line-wheel events into smooth exponential `Point` deltas.
    /// Returns `true` while remaining glide distance is still above `STOP_EPSILON`.
    pub fn filter(&mut self, events: &mut Vec<Event>, now: Instant) -> bool {
        let dt = self
            .last_step_at
            .map(|prev| {
                now.saturating_duration_since(prev)
                    .as_secs_f32()
                    .clamp(0.001, 0.05)
            })
            .unwrap_or(1.0 / 60.0);

        let mut out = Vec::with_capacity(events.len() + 1);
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
                        self.last_step_at = None;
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
            self.last_step_at = None;
        }

        *events = out;
        self.is_active()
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
