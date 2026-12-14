//! The mouse wheel over a seek bar seeks, as it sets the volume over the volume, and so
//! do ← and →.
//!
//! Ported from `ytm-rs-ref/src/ui/seek_wheel.rs` and adapted to `egui 0.31.1` and Bông's
//! `u64` `Track::id`.

use std::collections::VecDeque;

use egui::{Event, MouseWheelUnit, Pos2, Rect, TouchPhase};

use super::volume_wheel::WheelMeta;
use super::wheel::{NOTCH_PX, PAUSE, TOUCHPAD_SCALE};

/// How far a wheel notch or an arrow key seeks, seconds: fine enough to hear a line again,
/// and ten notches go most of a minute.
pub const STEP: f32 = 5.0;
/// A touchpad's points per notch: a swipe that would scroll a page by a notch seeks a step.
pub const NOTCH_PT: f32 = NOTCH_PX / TOUCHPAD_SCALE;
/// Less than this, a touchpad's drift, moves nothing, seconds.
pub const MIN: f32 = 1.0;
/// How long the wheel rests before the seek goes, seconds.
pub const SETTLE: f64 = 0.3;
/// How long the position shown waits for a seek to land before giving up on it, seconds.
pub const HOLD: f64 = 2.0;
/// How near playback counts as there, seconds.
pub const NEAR: f32 = 1.0;
/// How far short of the end the wheel stops, seconds: a seek to the very end finishes the
/// song, which a notch too many near the end shouldn't.
pub const END: f32 = 1.0;

pub struct SeekWheel {
    /// The seek bar pointed at, last frame (set while drawing them).
    over: Option<Rect>,
    /// Every seek bar drawn last frame, pointed at or not: a scroll starting on one isn't
    /// the cover's under it (`volume_wheel`).
    pub drawn: Vec<Rect>,
    /// Seconds turned that haven't moved the position yet (under [`MIN`]).
    secs: f32,
    /// Where it's seeking to, shown until playback gets there; and the song it's in.
    target: Option<f32>,
    song: Option<u64>,
    /// When the seek went, if it has.
    sent: Option<f64>,
    /// When the wheel last turned, and last turned a whole notch.
    last: f64,
    notched: f64,
    /// The time of the frame last drawn, for a seek that goes from elsewhere (`hold`).
    pub now: f64,
}

impl Default for SeekWheel {
    fn default() -> Self {
        Self {
            over: None,
            drawn: Vec::new(),
            secs: 0.0,
            target: None,
            song: None,
            sent: None,
            last: f64::NEG_INFINITY,
            notched: f64::NEG_INFINITY,
            now: 0.0,
        }
    }
}

impl SeekWheel {
    /// A seek bar drawn: pointed at, the wheel over it seeks next frame.
    pub fn hover(&mut self, resp: &egui::Response) {
        self.drawn.push(resp.interact_rect);
        if resp.hovered() {
            self.over = Some(self.over.map_or(resp.interact_rect, |r| r.union(resp.interact_rect)));
        }
    }

    /// A seek to `at` sent from elsewhere (a click or drag on a bar): shown until playback
    /// gets there, as the wheel's, so the line doesn't go back to where it was meanwhile.
    /// Returns whether it's held. The wheel's own seek is already.
    pub fn hold(&mut self, at: f32, song: Option<u64>) -> bool {
        if self.target == Some(at) {
            return false;
        }
        (self.target, self.secs, self.sent, self.song) = (Some(at), 0.0, Some(self.now), song);
        true
    }

    /// Current seek target in seconds, if any.
    pub fn target(&self) -> Option<f32> {
        self.target
    }

    /// Current seek target rounded to milliseconds, if any.
    pub fn target_ms(&self) -> Option<u64> {
        self.target.map(|s| (s * 1000.0).round().max(0.0) as u64)
    }

    /// Returns `true` if a seek bar was hovered on the previous frame.
    pub fn is_over(&self) -> bool {
        self.over.is_some()
    }

    /// Returns `true` if a wheel/keyboard seek is currently pending or held awaiting playback.
    pub fn has_pending(&self) -> bool {
        self.target.is_some() || self.sent.is_some() || self.secs != 0.0
    }

    /// Clears the hovered seek bar rect (e.g. while a pointer button is held down).
    pub fn clear_over(&mut self) {
        self.over = None;
    }

    /// Sets the track ID associated with the seek wheel state.
    pub fn set_song(&mut self, song: Option<u64>) {
        self.song = song;
    }

    /// Takes the wheel events over the seek bar pointed at last frame out of one frame's
    /// `events`, syncing `phases` 1:1 with retained `MouseWheel` events. Returns whether it took any.
    pub fn take(
        &mut self,
        events: &mut Vec<Event>,
        phases: &mut VecDeque<TouchPhase>,
        time: f64,
        pointer: Option<Pos2>,
        pos: f32,
        total: f32,
    ) -> bool {
        if self.over.is_none() || total <= 0.0 {
            self.over = None;
            return false;
        }
        let mut metas: VecDeque<WheelMeta> = events
            .iter()
            .filter(|e| matches!(e, Event::MouseWheel { .. }))
            .map(|_| WheelMeta {
                phase: phases.pop_front().unwrap_or(TouchPhase::Move),
                momentum: false,
            })
            .collect();
        let taken = self.take_with_meta(events, &mut metas, time, pointer, pos, total);
        *phases = metas.into_iter().map(|m| m.phase).collect();
        taken
    }

    /// Takes the wheel events over the seek bar pointed at last frame out of one frame's
    /// `events`, at `time`, the pointer starting at `pointer`, and moves the target from `pos`
    /// within `0..=total`, short of its end (seconds). Ctrl+wheel zoom stays. Keeps `metas`
    /// 1:1 synced with retained `MouseWheel` events. Returns whether it took any.
    pub fn take_with_meta(
        &mut self,
        events: &mut Vec<Event>,
        metas: &mut VecDeque<WheelMeta>,
        time: f64,
        mut pointer: Option<Pos2>,
        pos: f32,
        total: f32,
    ) -> bool {
        let Some(over) = self.over.take().filter(|_| total > 0.0) else {
            return false;
        };
        // A notch anywhere in the frame makes it the wheel's, whatever order its events are in.
        if events.iter().any(|e| {
            matches!(
                e,
                Event::MouseWheel {
                    unit: MouseWheelUnit::Line | MouseWheelUnit::Page,
                    modifiers,
                    ..
                } if !(modifiers.command || modifiers.ctrl)
            )
        }) {
            self.notched = time;
        }
        // Drift from a turn that rested is gone, not added to the next.
        if time - self.last >= SETTLE {
            self.secs = 0.0;
        }
        let (before, mut turned) = (events.len(), false);
        let mut kept_metas = VecDeque::with_capacity(metas.len());
        events.retain(|e| {
            match e {
                Event::PointerMoved(p) => pointer = Some(*p),
                Event::PointerGone => pointer = None,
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
            if modifiers.command || modifiers.ctrl || !pointer.is_some_and(|p| over.contains(p)) {
                kept_metas.push_back(meta);
                return true;
            }
            // macOS's coast after a flick: nothing scrolls under the bar, and nothing seeks.
            if meta.momentum {
                return false;
            }
            let secs = STEP
                * match unit {
                    MouseWheelUnit::Line | MouseWheelUnit::Page => delta.y,
                    // A high-resolution wheel's part notches, between its whole ones (see
                    // `wheel::Glide`): the notches count already.
                    MouseWheelUnit::Point if time - self.notched <= PAUSE => 0.0,
                    MouseWheelUnit::Point => delta.y / NOTCH_PT,
                };
            // A sideways swipe turns nothing.
            if secs != 0.0 {
                self.secs += secs;
                turned = true;
            }
            false
        });
        *metas = kept_metas;
        if turned {
            self.last = time;
            // Turning on from a seek sent takes more than drift too.
            if (self.target.is_some() && self.sent.is_none()) || self.secs.abs() >= MIN {
                let secs = std::mem::take(&mut self.secs);
                self.shift(secs, pos, total);
            }
        }
        events.len() != before
    }

    /// The target moved `secs` on from where it is, or from `pos`, within `0..=total`, short of its end.
    pub fn shift(&mut self, secs: f32, pos: f32, total: f32) {
        let from = self.target.unwrap_or(pos);
        // Already within `END` of the end, onward goes nowhere (and back still works).
        let last = (total - END).max(from.min(total));
        let t = (from + secs).clamp(0.0, last);
        // At the end, a seek there already sent isn't sent again, nor one to where
        // playback already is.
        if self.target != Some(t) && (self.target.is_some() || t != pos) {
            (self.target, self.sent) = (Some(t), None);
        }
    }

    /// ← or → (`back`) at `time`, playback at `pos` of `total`. A press with no seek under
    /// way seeks at once, returning where to; a held key's repeats, and presses while one
    /// is under way, move the target and seek once the key rests, as the wheel does.
    pub fn key(&mut self, back: bool, repeat: bool, time: f64, pos: f32, total: f32) -> Option<f32> {
        if total <= 0.0 {
            return None;
        }
        let idle = self.target.is_none();
        self.last = time;
        self.shift(if back { -STEP } else { STEP }, pos, total);
        if idle && !repeat && self.target.is_some() {
            self.sent = Some(time);
            return self.target;
        }
        None
    }

    /// The target to seek to, once the wheel has rested at `time`; drift too small to move
    /// is dropped.
    pub fn settled(&mut self, time: f64) -> Option<f32> {
        if self.sent.is_some() || time - self.last < SETTLE {
            return None;
        }
        self.secs = 0.0;
        self.sent = self.target.map(|_| time);
        self.target
    }

    /// Whether the seek sent has landed, playback being at `pos` at `time`, or given up on.
    pub fn landed(&self, time: f64, pos: f32) -> bool {
        self.sent.is_some_and(|sent| {
            self.target.is_some_and(|t| (pos - t).abs() < NEAR) || time - sent >= HOLD
        })
    }

    /// How long until the wheel counts as rested, or the seek as landed, seconds.
    pub fn wait(&self, time: f64) -> Option<f32> {
        let until = match self.sent {
            Some(sent) => sent + HOLD,
            None if self.target.is_some() || self.secs != 0.0 => self.last + SETTLE,
            None => return None,
        };
        Some((until - time).max(0.0) as f32)
    }

    /// Whether something else moved the position shown (`shown_ms`: a drag, a click) or the
    /// song changed under the target.
    pub fn stale(&self, shown_ms: Option<u64>, song: Option<u64>) -> bool {
        self.target_ms()
            .is_some_and(|t| shown_ms != Some(t) || self.song != song)
    }

    /// Clears the active seek target, accumulated drift, and sent timestamp.
    pub fn reset(&mut self) {
        (self.target, self.secs, self.sent) = (None, 0.0, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Modifiers, pos2, vec2};

    const BAR: Rect = Rect {
        min: pos2(0.0, 0.0),
        max: pos2(100.0, 10.0),
    };
    const IN: Option<Pos2> = Some(pos2(50.0, 5.0));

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

    /// One frame over a seek bar at `pos` of a 200 s song; returns the target.
    fn turn(w: &mut SeekWheel, mut events: Vec<Event>, time: f64, pos: f32) -> Option<f32> {
        w.over = Some(BAR);
        let mut phases: VecDeque<TouchPhase> = events
            .iter()
            .filter(|e| matches!(e, Event::MouseWheel { .. }))
            .map(|_| TouchPhase::Move)
            .collect();
        assert!(w.take(&mut events, &mut phases, time, IN, pos, 200.0));
        assert!(events.is_empty(), "{events:?}");
        assert!(phases.is_empty(), "{phases:?}");
        w.target
    }

    #[test]
    fn notches_seek_a_step_each_and_settle_once() {
        let mut w = SeekWheel::default();
        assert_eq!(turn(&mut w, vec![notch(1.0)], 1.0, 60.0), Some(65.0));
        // The position shown is the target now; another notch goes on from it.
        assert_eq!(
            turn(&mut w, vec![notch(1.0), notch(1.0)], 1.1, 65.0),
            Some(75.0)
        );
        assert_eq!(turn(&mut w, vec![notch(-1.0)], 1.2, 75.0), Some(70.0));
        assert_eq!(w.settled(1.2 + SETTLE - 0.01), None);
        assert_eq!(w.wait(1.3), Some((SETTLE - 0.1) as f32));
        assert_eq!(w.settled(1.2 + SETTLE), Some(70.0));
        assert_eq!(w.settled(5.0), None);
    }

    #[test]
    fn a_click_or_drag_end_is_shown_until_playback_gets_there() {
        let mut w = SeekWheel {
            now: 10.0,
            ..SeekWheel::default()
        };
        assert!(w.hold(90.0, None));
        // The wheel's own seek, already held, isn't taken again.
        assert!(!w.hold(90.0, None));
        assert!(!w.landed(10.5, 40.0));
        assert!(w.landed(10.5, 89.5));
        assert!(w.landed(10.0 + HOLD, 40.0));
        assert_eq!(w.wait(10.5), Some((HOLD - 0.5) as f32));
    }

    #[test]
    fn the_position_shown_waits_for_the_seek_to_land() {
        let mut w = SeekWheel::default();
        turn(&mut w, vec![notch(1.0)], 1.0, 60.0);
        assert_eq!(w.settled(2.0), Some(65.0));
        // A slow seek, playback still where it was: another turn goes on from the target.
        assert!(!w.landed(2.5, 60.0));
        assert_eq!(turn(&mut w, vec![notch(1.0)], 2.5, 65.0), Some(70.0));
        assert!(!w.landed(5.0, 60.0));
        assert_eq!(w.settled(5.0), Some(70.0));
        assert!(w.landed(5.1, 70.2));
        // Or it never lands.
        assert!(!w.landed(5.0 + HOLD - 0.01, 60.0));
        assert_eq!(w.wait(5.0 + HOLD - 0.5), Some(0.5));
        assert!(w.landed(5.0 + HOLD, 60.0));
    }

    #[test]
    fn a_touchpad_seeks_in_proportion_past_its_drift() {
        let mut w = SeekWheel::default();
        // A Windows touchpad's fractional lines, a tenth of a notch at a time: nothing
        // until a second's worth, then every bit.
        assert_eq!(turn(&mut w, vec![notch(0.1)], 1.0, 60.0), None);
        assert_eq!(turn(&mut w, vec![notch(0.1)], 1.02, 60.0), Some(61.0));
        assert_eq!(turn(&mut w, vec![notch(0.1)], 1.04, 61.0), Some(61.5));
        // Points elsewhere, a notch's worth scrolled being a step's.
        let mut w = SeekWheel::default();
        let t = turn(
            &mut w,
            vec![wheel(MouseWheelUnit::Point, -2.0 * NOTCH_PT)],
            1.0,
            60.0,
        )
        .unwrap();
        assert!((t - 50.0).abs() < 1e-3, "{t}");
    }

    #[test]
    fn drift_too_small_to_move_is_dropped() {
        let mut w = SeekWheel::default();
        assert_eq!(turn(&mut w, vec![notch(0.1)], 1.0, 60.0), None);
        assert!(w.wait(1.0).is_some());
        assert_eq!(w.settled(1.0 + SETTLE), None);
        assert_eq!(w.wait(1.0 + SETTLE), None);
        assert_eq!(turn(&mut w, vec![notch(0.1)], 5.0, 60.0), None);
    }

    #[test]
    fn a_momentum_coast_seeks_nothing_and_scrolls_nothing() {
        let mut w = SeekWheel {
            over: Some(BAR),
            ..SeekWheel::default()
        };
        let coast = wheel(MouseWheelUnit::Point, 40.0);
        let mut events = vec![coast];
        let mut metas = VecDeque::from([WheelMeta {
            phase: TouchPhase::Move,
            momentum: true,
        }]);
        assert!(w.take_with_meta(&mut events, &mut metas, 1.0, IN, 60.0, 200.0));
        assert!(events.is_empty());
        assert!(metas.is_empty());
        assert_eq!(w.target, None);
        assert_eq!(w.wait(1.0), None);
    }

    #[test]
    fn it_stops_at_the_start_and_the_end() {
        let mut w = SeekWheel::default();
        assert_eq!(turn(&mut w, vec![notch(-3.0)], 1.0, 4.0), Some(0.0));
        let mut w = SeekWheel::default();
        // A second short of the end, so the song doesn't finish.
        assert_eq!(turn(&mut w, vec![notch(10.0)], 1.0, 190.0), Some(199.0));
        // Back from there goes from there, not from past it.
        assert_eq!(turn(&mut w, vec![notch(-1.0)], 1.1, 199.0), Some(194.0));
    }

    #[test]
    fn in_the_last_second_onward_goes_nowhere() {
        let mut w = SeekWheel::default();
        assert_eq!(turn(&mut w, vec![notch(1.0)], 1.0, 199.5), None);
        assert_eq!(w.wait(1.0 + SETTLE), None);
        assert_eq!(w.settled(1.0 + SETTLE), None);
        assert_eq!(turn(&mut w, vec![notch(-1.0)], 2.0, 199.5), Some(194.5));
    }

    #[test]
    fn a_high_res_wheels_part_notches_dont_count_twice() {
        let mut w = SeekWheel::default();
        // A part notch ahead of the notch in its frame, then one later in the spin.
        assert_eq!(
            turn(
                &mut w,
                vec![wheel(MouseWheelUnit::Point, 1.25), notch(1.0)],
                1.0,
                60.0
            ),
            Some(65.0)
        );
        assert_eq!(
            turn(&mut w, vec![wheel(MouseWheelUnit::Point, 1.25)], 1.1, 65.0),
            Some(65.0)
        );
    }

    #[test]
    fn the_wheel_scrolls_on_elsewhere_or_without_a_length() {
        let mut w = SeekWheel::default();
        let mut events = vec![notch(1.0)];
        let mut phases = VecDeque::from([TouchPhase::Move]);
        assert!(!w.take(&mut events, &mut phases, 1.0, IN, 60.0, 200.0));
        assert_eq!(events.len(), 1);
        assert_eq!(phases.len(), 1);
        // A live stream, or a length not known yet.
        w.over = Some(BAR);
        assert!(!w.take(&mut events, &mut phases, 1.0, IN, 0.0, 0.0));
        assert_eq!(events.len(), 1);
        assert_eq!(phases.len(), 1);
        // Pointed at only counts for the next frame.
        assert_eq!(w.over, None);
    }

    #[test]
    fn the_pointer_moving_off_the_bar_takes_the_wheel_with_it() {
        let mut w = SeekWheel {
            over: Some(BAR),
            ..SeekWheel::default()
        };
        let mut events = vec![
            notch(1.0),
            Event::PointerMoved(pos2(50.0, 40.0)),
            notch(1.0),
            Event::PointerGone,
            notch(1.0),
        ];
        let mut phases = VecDeque::from([TouchPhase::Start, TouchPhase::Move, TouchPhase::End]);
        assert!(w.take(&mut events, &mut phases, 1.0, IN, 60.0, 200.0));
        assert_eq!(events.len(), 4);
        assert_eq!(phases, VecDeque::from([TouchPhase::Move, TouchPhase::End]));
        assert_eq!(w.target, Some(65.0));

        // Already off it.
        let mut w = SeekWheel {
            over: Some(BAR),
            ..SeekWheel::default()
        };
        let mut events = vec![notch(1.0)];
        let mut phases = VecDeque::from([TouchPhase::Move]);
        assert!(!w.take(
            &mut events,
            &mut phases,
            1.0,
            Some(pos2(50.0, 40.0)),
            60.0,
            200.0
        ));
        assert_eq!(phases.len(), 1);
    }

    #[test]
    fn zooming_passes_through() {
        let mut w = SeekWheel {
            over: Some(BAR),
            ..SeekWheel::default()
        };
        let zoom = Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: vec2(0.0, 1.0),
            modifiers: Modifiers::CTRL,
        };
        let mut events = vec![zoom.clone()];
        let mut phases = VecDeque::from([TouchPhase::Move]);
        assert!(!w.take(&mut events, &mut phases, 1.0, IN, 60.0, 200.0));
        assert_eq!(events, vec![zoom]);
        assert_eq!(phases, VecDeque::from([TouchPhase::Move]));
        assert_eq!(w.target, None);
    }

    #[test]
    fn something_else_moving_the_bar_or_a_new_song_makes_it_stale() {
        let mut w = SeekWheel {
            song: Some(1),
            ..SeekWheel::default()
        };
        assert!(!w.stale(None, Some(2)));
        turn(&mut w, vec![notch(1.0)], 1.0, 60.0);
        assert_eq!(w.target_ms(), Some(65_000));
        assert!(!w.stale(Some(65_000), Some(1)));
        // A drag, a click clearing it, another song.
        assert!(w.stale(Some(30_000), Some(1)));
        assert!(w.stale(None, Some(1)));
        assert!(w.stale(Some(65_000), Some(2)));
    }

    #[test]
    fn nothing_turned_sends_nothing_again() {
        let mut w = SeekWheel::default();
        turn(&mut w, vec![notch(1.0)], 1.0, 60.0);
        assert_eq!(w.settled(2.0), Some(65.0));
        // A sideways swipe, then a touchpad's drift, while the seek lands.
        let sideways = Event::MouseWheel {
            unit: MouseWheelUnit::Point,
            delta: vec2(30.0, 0.0),
            modifiers: Modifiers::NONE,
        };
        assert_eq!(turn(&mut w, vec![sideways], 2.1, 65.0), Some(65.0));
        assert_eq!(turn(&mut w, vec![notch(0.1)], 2.2, 65.0), Some(65.0));
        assert_eq!(w.settled(3.0), None);
        // More than drift goes on from the target.
        assert_eq!(turn(&mut w, vec![notch(0.1)], 2.3, 65.0), Some(66.0));
        assert_eq!(w.settled(3.0), Some(66.0));
        // Drift a while apart doesn't add up.
        assert_eq!(turn(&mut w, vec![notch(0.1)], 3.1, 66.0), Some(66.0));
        assert_eq!(turn(&mut w, vec![notch(0.1)], 4.1, 66.0), Some(66.0));
        assert_eq!(w.settled(5.0), None);
    }

    #[test]
    fn an_arrow_key_seeks_a_step_at_once() {
        let mut w = SeekWheel::default();
        assert_eq!(w.key(false, false, 1.0, 60.0, 200.0), Some(65.0));
        // Sent already: resting doesn't send it again.
        assert_eq!(w.settled(2.0), None);
        assert!(w.landed(2.0, 65.1));
        w.reset();
        assert_eq!(w.key(true, false, 3.0, 65.0, 200.0), Some(60.0));
    }

    #[test]
    fn a_held_arrow_key_seeks_once_it_rests() {
        let mut w = SeekWheel::default();
        assert_eq!(w.key(false, false, 1.0, 60.0, 200.0), Some(65.0));
        // The repeats move the target from the last one, and nothing goes until they stop.
        for (n, time) in [1.5, 1.53, 1.56].into_iter().enumerate() {
            assert_eq!(w.key(false, true, time, 60.0, 200.0), None);
            assert_eq!(w.target, Some(65.0 + 5.0 * (n + 1) as f32));
        }
        assert_eq!(w.settled(1.56 + SETTLE - 0.01), None);
        assert_eq!(w.settled(1.56 + SETTLE), Some(80.0));
        // Quick presses while a seek is under way add up the same way.
        assert_eq!(w.key(true, false, 2.0, 60.0, 200.0), None);
        assert_eq!(w.key(true, false, 2.25, 60.0, 200.0), None);
        assert_eq!(w.settled(2.25 + SETTLE - 0.01), None);
        assert_eq!(w.settled(2.6), Some(70.0));
    }

    #[test]
    fn arrow_keys_stop_at_the_start_and_short_of_the_end() {
        let mut w = SeekWheel::default();
        assert_eq!(w.key(true, false, 1.0, 3.0, 200.0), Some(0.0));
        let mut w = SeekWheel::default();
        assert_eq!(w.key(false, false, 1.0, 197.0, 200.0), Some(199.0));
        // At the start, or in the last second, the way it goes goes nowhere.
        let mut w = SeekWheel::default();
        assert_eq!(w.key(true, false, 1.0, 0.0, 200.0), None);
        assert_eq!(w.key(false, false, 1.0, 199.5, 200.0), None);
        assert_eq!(w.wait(1.0), None);
        // Held into the end: the one seek there, once.
        let mut w = SeekWheel::default();
        assert_eq!(w.key(false, false, 1.0, 190.0, 200.0), Some(195.0));
        assert_eq!(w.key(false, true, 1.5, 190.0, 200.0), None);
        assert_eq!(w.key(false, true, 1.53, 190.0, 200.0), None);
        assert_eq!(w.target, Some(199.0));
        assert_eq!(w.settled(2.0), Some(199.0));
        assert_eq!(w.key(false, true, 2.1, 195.0, 200.0), None);
        assert_eq!(w.settled(3.0), None);
    }

    #[test]
    fn arrow_keys_do_nothing_without_a_length() {
        let mut w = SeekWheel::default();
        assert_eq!(w.key(false, false, 1.0, 0.0, 0.0), None);
        assert_eq!(w.target, None);
        assert_eq!(w.wait(1.0), None);
    }

    #[test]
    fn past_the_end_a_seek_sent_there_isnt_sent_again() {
        let mut w = SeekWheel::default();
        turn(&mut w, vec![notch(3.0)], 1.0, 190.0);
        assert_eq!(w.settled(2.0), Some(199.0));
        assert_eq!(turn(&mut w, vec![notch(1.0)], 2.1, 199.0), Some(199.0));
        assert_eq!(w.settled(3.0), None);
    }

    #[test]
    fn phases_stay_synced_one_to_one_with_retained_wheel_events() {
        let mut w = SeekWheel {
            over: Some(BAR),
            ..SeekWheel::default()
        };
        let zoom = Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: vec2(0.0, 1.0),
            modifiers: Modifiers::CTRL,
        };
        let mut events = vec![
            zoom,
            notch(1.0),
            Event::PointerMoved(pos2(50.0, 40.0)),
            notch(1.0),
        ];
        let mut phases = VecDeque::from([TouchPhase::Start, TouchPhase::Move, TouchPhase::End]);

        assert!(w.take(&mut events, &mut phases, 1.0, IN, 60.0, 200.0));
        let retained_wheels = events
            .iter()
            .filter(|e| matches!(e, Event::MouseWheel { .. }))
            .count();
        assert_eq!(retained_wheels, 2);
        assert_eq!(phases, VecDeque::from([TouchPhase::Start, TouchPhase::End]));
    }
}
