//! The mouse wheel over the cover, in Now playing and the mini player, sets the volume, as
//! over the volume itself.
//!
//! Ported from `ytm-rs-ref/src/ui/volume_wheel.rs` and adapted to `egui 0.31.1` (where
//! `Event::MouseWheel` omits `phase` and `source`, using `Glide`'s `TouchPhase` queue and
//! [`WheelMeta`]).

use std::collections::VecDeque;

use egui::{Event, MouseWheelUnit, Pos2, Rect, TouchPhase};

use super::wheel::{NOTCH_PX, PAUSE, TOUCHPAD_SCALE};

/// How far a notch of the wheel, or Volume up / down, can move the volume, in percent.
/// 5 by default, so the wheel can set it finely.
pub const STEPS: [u32; 5] = [1, 2, 3, 5, 10];
pub const DEFAULT_STEP: u32 = 5;

/// How much a point of scroll moves the volume at `step` percent a notch, here and over every
/// volume control.
pub const fn per_px(step: u32) -> f32 {
    step as f32 / 100.0 / NOTCH_PX
}

/// Per-wheel-event phase and momentum metadata (polyfill for `egui 0.31.1`, where
/// `Event::MouseWheel` omits `phase` and `source`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WheelMeta {
    pub phase: TouchPhase,
    pub momentum: bool,
}

impl Default for WheelMeta {
    fn default() -> Self {
        Self {
            phase: TouchPhase::Move,
            momentum: false,
        }
    }
}

/// A cover pointed at: its rect, and for a round one its centre and radius.
#[derive(Clone, Copy)]
struct Cover {
    rect: Rect,
    disc: Option<(Pos2, f32)>,
}

impl Cover {
    fn contains(&self, p: Pos2) -> bool {
        self.rect.contains(p) && self.disc.is_none_or(|(c, r)| p.distance(c) <= r)
    }
}

pub struct VolumeWheel {
    /// The cover pointed at, last frame (set while drawing them).
    over: Option<Cover>,
    /// Whether the scroll going on started on a cover.
    ours: bool,
    /// When the wheel last turned, and last turned a whole notch.
    last: f64,
    notched: f64,
}

impl Default for VolumeWheel {
    fn default() -> Self {
        Self {
            over: None,
            ours: false,
            last: f64::NEG_INFINITY,
            notched: f64::NEG_INFINITY,
        }
    }
}

impl VolumeWheel {
    /// A cover drawn at `rect` in `ui`, a disc if `round`: pointed at, the wheel over it
    /// sets the volume next frame. Not while it's disabled (fading in or out).
    pub fn cover(&mut self, ui: &egui::Ui, rect: Rect, round: bool) {
        if ui.is_enabled() && ui.rect_contains_pointer(rect) {
            self.pointed(
                rect,
                round.then(|| (rect.center(), rect.width().min(rect.height()) / 2.0)),
            );
        }
    }

    /// A rectangular wheel-volume target (e.g. a volume slider) drawn at `rect` in `ui`.
    pub fn rect_target(&mut self, ui: &egui::Ui, rect: Rect) {
        self.cover(ui, rect, false);
    }

    /// The same, for a cover whose hit area (`rect`) and disc are already known to be pointed at.
    pub fn pointed(&mut self, rect: Rect, disc: Option<(Pos2, f32)>) {
        self.over = Some(Cover { rect, disc });
    }

    /// Clears the active cover target and ownership (e.g. when a pointer button is held down).
    pub fn cancel_active(&mut self) {
        self.over = None;
        self.ours = false;
    }

    /// Takes wheel events belonging to a scroll that started on the cover pointed at last frame,
    /// syncing `phases` 1:1 with the retained `MouseWheel` events. Returns `(volume_delta, consumed_any)`.
    pub fn take(
        &mut self,
        events: &mut Vec<Event>,
        phases: &mut VecDeque<TouchPhase>,
        time: f64,
        pointer: Option<Pos2>,
        bars: &[Rect],
        per_px: f32,
    ) -> (f32, bool) {
        // Fast path during normal page scrolling: when no cover/volume target was hovered last
        // frame and we do not own an active scroll, update notch/last timestamps in-place with
        // zero heap allocations.
        if self.over.is_none() && !self.ours {
            for e in events.iter() {
                if let Event::MouseWheel {
                    unit, modifiers, ..
                } = e
                {
                    if matches!(unit, MouseWheelUnit::Line | MouseWheelUnit::Page)
                        && !(modifiers.command || modifiers.ctrl || modifiers.shift)
                    {
                        self.notched = time;
                    }
                    self.last = time;
                }
            }
            return (0.0, false);
        }
        let before = events.len();
        let mut metas: VecDeque<WheelMeta> = events
            .iter()
            .filter(|e| matches!(e, Event::MouseWheel { .. }))
            .map(|_| WheelMeta {
                phase: phases.pop_front().unwrap_or(TouchPhase::Move),
                momentum: false,
            })
            .collect();
        let delta = self.take_with_meta(events, &mut metas, time, pointer, bars, per_px);
        *phases = metas.into_iter().map(|m| m.phase).collect();
        (delta, events.len() != before)
    }

    /// Takes the wheel events of a scroll that started on the cover pointed at last frame out
    /// of one frame's `events`, at `time`, the pointer starting at `pointer`; a scroll starting
    /// on one of `bars` (the seek bars drawn last frame) isn't the cover's. Ctrl+wheel zoom
    /// and Shift+wheel stay, but never start one, nor take one from the cover. A button
    /// pressed (a drag, or autoscroll) ends it. Keeps `metas` 1:1 synced with retained
    /// `MouseWheel` events. Returns how far to move the volume, at `per_px` a point.
    pub fn take_with_meta(
        &mut self,
        events: &mut Vec<Event>,
        metas: &mut VecDeque<WheelMeta>,
        time: f64,
        mut pointer: Option<Pos2>,
        bars: &[Rect],
        per_px: f32,
    ) -> f32 {
        let mut over = self.over.take();
        // A notch anywhere in the frame makes it the wheel's, whatever order its events are in.
        if events.iter().any(|e| {
            matches!(
                e,
                Event::MouseWheel {
                    unit: MouseWheelUnit::Line | MouseWheelUnit::Page,
                    modifiers,
                    ..
                } if !(modifiers.command || modifiers.ctrl || modifiers.shift)
            )
        }) {
            self.notched = time;
        }
        let mut volume = 0.0;
        let mut kept_metas = VecDeque::with_capacity(metas.len());
        events.retain(|e| {
            match e {
                Event::PointerMoved(p) => pointer = Some(*p),
                Event::PointerGone => pointer = None,
                Event::PointerButton { pressed: true, .. } => {
                    over = None;
                    self.ours = false;
                }
                _ => {}
            }
            let Event::MouseWheel {
                unit,
                delta,
                modifiers,
            } = e
            else {
                return true;
            };
            let meta = metas.pop_front().unwrap_or_default();
            if modifiers.command || modifiers.ctrl || modifiers.shift {
                // Swallowed amid the cover's scroll, so it never goes on somewhere else; let go
                // of the key, and one started with it doesn't come to the cover either.
                if time - self.last > PAUSE {
                    self.ours = false;
                }
                self.last = time;
                let keep = !self.ours;
                if keep {
                    kept_metas.push_back(meta);
                }
                return keep;
            }
            let coast = meta.momentum;
            // A new scroll is the cover's if it starts on it. macOS's coast after a flick
            // belongs to the flick, and is never the cover's on its own.
            if time - self.last > PAUSE || (!coast && meta.phase == TouchPhase::Start) {
                self.ours = !coast
                    && pointer.is_some_and(|p| {
                        over.is_some_and(|c| c.contains(p)) && !bars.iter().any(|b| b.contains(p))
                    });
            }
            self.last = time;
            if !self.ours {
                kept_metas.push_back(meta);
                return true;
            }
            volume += per_px
                * match unit {
                    _ if coast => 0.0,
                    MouseWheelUnit::Line | MouseWheelUnit::Page => delta.y * NOTCH_PX,
                    // A high-resolution wheel's part notches, between its whole ones (see
                    // `wheel::Glide`): the notches count already.
                    MouseWheelUnit::Point if time - self.notched <= PAUSE => 0.0,
                    // Scaled as smooth scrolling scales a touchpad's (not on macOS, which
                    // scales its own).
                    MouseWheelUnit::Point if cfg!(target_os = "macos") => delta.y,
                    MouseWheelUnit::Point => delta.y * TOUCHPAD_SCALE,
                };
            false
        });
        *metas = kept_metas;
        volume
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Modifiers, PointerButton, pos2, vec2};

    const COVER: Rect = Rect {
        min: pos2(0.0, 0.0),
        max: pos2(100.0, 100.0),
    };
    const IN: Option<Pos2> = Some(pos2(50.0, 50.0));
    const OUT: Pos2 = pos2(300.0, 50.0);
    const PER_PX: f32 = per_px(DEFAULT_STEP);
    const NOTCH: f32 = NOTCH_PX * PER_PX;

    fn wheel(unit: MouseWheelUnit, y: f32) -> Event {
        Event::MouseWheel {
            unit,
            delta: vec2(0.0, y),
            modifiers: Modifiers::NONE,
        }
    }

    fn notch(n: f32) -> Event {
        wheel(MouseWheelUnit::Line, n)
    }

    fn pad(y: f32) -> Event {
        wheel(MouseWheelUnit::Point, y)
    }

    fn phases_for(events: &[Event], phase: TouchPhase) -> VecDeque<TouchPhase> {
        events
            .iter()
            .filter(|e| matches!(e, Event::MouseWheel { .. }))
            .map(|_| phase)
            .collect()
    }

    /// One frame with the cover pointed at last frame, the pointer at `pointer`; returns how
    /// far the volume moves and the events left for smooth scrolling.
    fn frame(
        w: &mut VolumeWheel,
        mut events: Vec<Event>,
        time: f64,
        pointer: Option<Pos2>,
    ) -> (f32, Vec<Event>) {
        w.pointed(COVER, None);
        let mut phases = phases_for(&events, TouchPhase::Move);
        let (v, _) = w.take(&mut events, &mut phases, time, pointer, &[], PER_PX);
        assert_eq!(
            phases.len(),
            events
                .iter()
                .filter(|e| matches!(e, Event::MouseWheel { .. }))
                .count()
        );
        (v, events)
    }

    fn frame_with_meta(
        w: &mut VolumeWheel,
        mut events: Vec<Event>,
        mut metas: VecDeque<WheelMeta>,
        time: f64,
        pointer: Option<Pos2>,
    ) -> (f32, Vec<Event>, VecDeque<WheelMeta>) {
        w.pointed(COVER, None);
        let v = w.take_with_meta(&mut events, &mut metas, time, pointer, &[], PER_PX);
        assert_eq!(
            metas.len(),
            events
                .iter()
                .filter(|e| matches!(e, Event::MouseWheel { .. }))
                .count()
        );
        (v, events, metas)
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    #[test]
    fn a_notch_on_the_cover_moves_the_volume_5_percent_as_over_the_slider() {
        let mut w = VolumeWheel::default();
        let (v, left) = frame(&mut w, vec![notch(1.0), notch(1.0)], 1.0, IN);
        assert!(close(v, 0.10) && left.is_empty(), "{v} {left:?}");
        let (v, _) = frame(&mut w, vec![notch(-1.0)], 1.05, IN);
        assert!(close(v, -NOTCH), "{v}");
    }

    #[test]
    fn a_notch_moves_the_volume_by_the_step_chosen() {
        for step in STEPS {
            let mut w = VolumeWheel::default();
            w.pointed(COVER, None);
            let mut events = vec![notch(1.0)];
            let mut phases = VecDeque::from([TouchPhase::Move]);
            let (v, consumed) =
                w.take(&mut events, &mut phases, 1.0, IN, &[], per_px(step));
            assert!(consumed);
            assert!(phases.is_empty());
            assert!(close(v, step as f32 / 100.0), "{step}: {v}");
        }
    }

    #[test]
    fn the_wheel_elsewhere_scrolls_on() {
        let mut w = VolumeWheel::default();
        let (v, left) = frame(&mut w, vec![notch(1.0)], 1.0, Some(OUT));
        assert_eq!((v, left.len()), (0.0, 1));
        // Nor with no cover pointed at last frame.
        let mut events = vec![notch(1.0)];
        let mut phases = VecDeque::from([TouchPhase::Move]);
        let (v, consumed) = w.take(&mut events, &mut phases, 5.0, IN, &[], PER_PX);
        assert_eq!((v, consumed), (0.0, false));
        assert_eq!(events.len(), 1);
        assert_eq!(phases.len(), 1);
    }

    #[test]
    fn a_seek_bar_on_the_cover_keeps_the_wheel() {
        // The pointer moved onto it this frame: the cover was pointed at last frame, the bar wasn't.
        let mut w = VolumeWheel::default();
        w.pointed(COVER, None);
        let bar = Rect::from_min_max(pos2(10.0, 80.0), pos2(90.0, 90.0));
        let mut events = vec![Event::PointerMoved(pos2(50.0, 85.0)), notch(1.0)];
        let mut phases = VecDeque::from([TouchPhase::Move]);
        let (v, consumed) = w.take(&mut events, &mut phases, 1.0, IN, &[bar], PER_PX);
        assert_eq!((v, consumed), (0.0, false));
        assert_eq!(events.len(), 2);
        assert_eq!(phases.len(), 1);
    }

    #[test]
    fn a_scroll_started_elsewhere_never_sets_the_volume() {
        // Scrolling elsewhere, then onto the cover without a pause: still elsewhere's.
        let mut w = VolumeWheel::default();
        let mut events = vec![pad(-10.0)];
        let mut phases = VecDeque::from([TouchPhase::Start]);
        w.pointed(COVER, None);
        w.take(&mut events, &mut phases, 1.0, Some(OUT), &[], PER_PX);

        let (v, left) = frame(
            &mut w,
            vec![Event::PointerMoved(pos2(50.0, 50.0)), pad(-10.0)],
            1.02,
            Some(OUT),
        );
        assert_eq!((v, left.len()), (0.0, 2));
        // After a pause, a new one on the cover is the cover's.
        let (v, _) = frame(&mut w, vec![notch(1.0)], 1.02 + PAUSE + 0.01, IN);
        assert!(close(v, NOTCH), "{v}");
    }

    #[test]
    fn a_scroll_started_on_the_cover_stays_the_covers() {
        let mut w = VolumeWheel::default();
        frame(&mut w, vec![notch(1.0)], 1.0, IN);
        // Off the cover mid-spin: it neither scrolls nor seeks what's there.
        let mut events = vec![notch(1.0)];
        let mut phases = VecDeque::from([TouchPhase::Move]);
        let (v, consumed) =
            w.take(&mut events, &mut phases, 1.05, Some(OUT), &[COVER], PER_PX);
        assert!(consumed && close(v, NOTCH) && events.is_empty(), "{v} {events:?}");
        assert!(phases.is_empty());
    }

    #[test]
    fn a_touchpad_moves_it_while_the_fingers_do_and_not_as_it_coasts() {
        let scale = if cfg!(target_os = "macos") {
            1.0
        } else {
            TOUCHPAD_SCALE
        };
        let mut w = VolumeWheel::default();
        let mut events = vec![pad(4.0), pad(6.0)];
        let mut phases = VecDeque::from([TouchPhase::Start, TouchPhase::Move]);
        w.pointed(COVER, None);
        let (v, consumed) = w.take(&mut events, &mut phases, 1.0, IN, &[], PER_PX);
        assert!(consumed && close(v, 10.0 * scale * PER_PX) && events.is_empty(), "{v}");
        assert!(phases.is_empty());

        // Lifting off: the End is taken too, so no coast starts from it.
        let mut events = vec![pad(0.0)];
        let mut phases = VecDeque::from([TouchPhase::End]);
        w.pointed(COVER, None);
        let (v, consumed) = w.take(&mut events, &mut phases, 1.02, IN, &[], PER_PX);
        assert!(consumed && v == 0.0 && events.is_empty());

        // Momentum coast while ours: taken, and nothing set.
        let coast = pad(30.0);
        let coast_meta = WheelMeta {
            phase: TouchPhase::Move,
            momentum: true,
        };
        let (v, left, left_metas) = frame_with_meta(
            &mut w,
            vec![coast.clone()],
            VecDeque::from([coast_meta]),
            1.04,
            IN,
        );
        assert!(v == 0.0 && left.is_empty() && left_metas.is_empty());

        // A coast from a flick elsewhere, reaching the cover after a pause, isn't the cover's.
        let (v, left, left_metas) = frame_with_meta(
            &mut w,
            vec![coast],
            VecDeque::from([coast_meta]),
            3.0,
            IN,
        );
        assert_eq!((v, left.len(), left_metas.len()), (0.0, 1, 1));
    }

    #[test]
    fn a_high_res_wheels_part_notches_dont_count_twice() {
        let mut w = VolumeWheel::default();
        let part = pad(1.25);
        let (v, _) = frame(&mut w, vec![part.clone(), notch(1.0)], 1.0, IN);
        assert!(close(v, NOTCH), "{v}");
        let (v, left) = frame(&mut w, vec![part], 1.1, IN);
        assert!(v == 0.0 && left.is_empty());
    }

    #[test]
    fn a_round_cover_answers_on_the_disc_only() {
        let mut w = VolumeWheel::default();
        w.pointed(COVER, Some((COVER.center(), 50.0)));
        let mut events = vec![notch(1.0)];
        let mut phases = VecDeque::from([TouchPhase::Move]);
        let (v, consumed) =
            w.take(&mut events, &mut phases, 1.0, Some(pos2(3.0, 3.0)), &[], PER_PX);
        assert_eq!((v, consumed), (0.0, false));
        assert_eq!(events.len(), 1);
        assert_eq!(phases.len(), 1);
    }

    #[test]
    fn a_key_held_or_let_go_mid_scroll_never_hands_it_on() {
        let shift = |y: f32| Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: vec2(0.0, y),
            modifiers: Modifiers::SHIFT,
        };
        // Shift+wheel elsewhere, onto the cover, Shift let go: still not the cover's.
        let mut w = VolumeWheel::default();
        frame(&mut w, vec![shift(1.0)], 1.0, Some(OUT));
        let (v, left) = frame(&mut w, vec![shift(1.0), notch(1.0)], 1.05, IN);
        assert_eq!((v, left.len()), (0.0, 2));
        // The cover's scroll, then Shift held on: swallowed, nothing seeks or scrolls.
        let mut w = VolumeWheel::default();
        frame(&mut w, vec![notch(1.0)], 1.0, IN);
        let mut events = vec![shift(1.0)];
        let mut phases = VecDeque::from([TouchPhase::Move]);
        let (v, consumed) =
            w.take(&mut events, &mut phases, 1.05, Some(OUT), &[], PER_PX);
        assert_eq!((v, consumed), (0.0, true));
        assert!(events.is_empty());
        assert!(phases.is_empty());
    }

    #[test]
    fn a_button_pressed_ends_the_covers_scroll() {
        let mut w = VolumeWheel::default();
        frame(&mut w, vec![notch(1.0)], 1.0, IN);
        let press = Event::PointerButton {
            pos: pos2(50.0, 50.0),
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        };
        let (v, left) = frame(&mut w, vec![press, notch(1.0)], 1.05, IN);
        assert_eq!((v, left.len()), (0.0, 2));
    }

    #[test]
    fn zooming_and_shift_pass_through() {
        let mut w = VolumeWheel::default();
        for modifiers in [Modifiers::CTRL, Modifiers::SHIFT] {
            let e = Event::MouseWheel {
                unit: MouseWheelUnit::Line,
                delta: vec2(0.0, 1.0),
                modifiers,
            };
            let (v, left) = frame(&mut w, vec![e.clone()], 1.0, IN);
            assert_eq!((v, left), (0.0, vec![e]));
        }
    }

    #[test]
    fn phases_stay_synced_one_to_one_with_retained_wheel_events() {
        let mut w = VolumeWheel::default();
        w.pointed(COVER, None);
        // 1st wheel starts outside cover (kept), 2nd moves pointer onto cover with Start (swallowed),
        // 3rd is Ctrl-modified while ours (swallowed), 4th is after a button press outside cover (kept).
        let zoom = Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: vec2(0.0, 1.0),
            modifiers: Modifiers::CTRL,
        };
        let press = Event::PointerButton {
            pos: OUT,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        };
        let mut events = vec![
            pad(-3.0),
            Event::PointerMoved(pos2(50.0, 50.0)),
            pad(4.0),
            zoom,
            press,
            Event::PointerMoved(OUT),
            pad(2.0),
        ];
        let mut phases = VecDeque::from([
            TouchPhase::Start,
            TouchPhase::Start,
            TouchPhase::Move,
            TouchPhase::End,
        ]);

        let (v, consumed) = w.take(&mut events, &mut phases, 1.0, Some(OUT), &[], PER_PX);
        assert!(consumed);
        let scale = if cfg!(target_os = "macos") {
            1.0
        } else {
            TOUCHPAD_SCALE
        };
        assert!(close(v, 4.0 * scale * PER_PX), "{v}");

        let retained_wheels = events
            .iter()
            .filter(|e| matches!(e, Event::MouseWheel { .. }))
            .count();
        assert_eq!(retained_wheels, 2);
        assert_eq!(phases, VecDeque::from([TouchPhase::Start, TouchPhase::End]));
    }
}
