//! A peak limiter on everything on its way to the device, for boosted audio (EQ,
//! Dynamic Loudness, crossfade overlap, or always-on safety): their peaks would
//! otherwise go past full scale and clip. Holds peaks at -1 dBFS and releases over
//! about 100 ms.
//!
//! Looks 2 ms ahead (output runs 2 ms behind), keeping constant 2 ms delay even when
//! off so toggling never clicks. Uses an idle fast-path when off and rebuilds the
//! monotonic peak queue from the delay line upon activation so no queued peak escapes.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Peaks are held here: -1 dBFS, leaving room for the device's own resampling.
pub const CEILING: f32 = 0.891;
/// How far ahead it looks, in ms (and how far the output runs behind).
pub const LOOKAHEAD_MS: u32 = 2;
/// How quickly it lets go once the peaks have passed.
pub const RELEASE_MS: f32 = 100.0;

pub struct Limiter {
    /// Off, it passes everything through, the same lookahead behind.
    on: Arc<AtomicBool>,
    /// On as well before this frame: an upstream stage turned peaks up, and what it
    /// turned up is still in the lookahead after it stops.
    boost_until: u64,
    channels: usize,
    /// The last `lookahead` frames, interleaved; the oldest is the next out.
    delay: Vec<f32>,
    at: usize,
    /// The peaks of the frames in `delay`, in falling order from the oldest: the front
    /// is the loudest still to come out.
    peaks: VecDeque<(u64, f32)>,
    frame: u64,
    lookahead: u64,
    /// The loudest sample of the frame coming in.
    peak: f32,
    gain: f32,
    attack: f32,
    release: f32,
    /// True while bypassed at unity gain so peak deque work is skipped until re-engaged.
    idle: bool,
}

impl Limiter {
    pub fn new(on: Arc<AtomicBool>, sample_rate: u32, channels: u16) -> Self {
        let channels = channels.max(1) as usize;
        // Reserve headroom for device changes, including 192 kHz and higher.
        let capacity = Self::lookahead_at(sample_rate.max(768_000)) as usize;
        let mut limiter = Self {
            on,
            boost_until: 0,
            channels,
            delay: Vec::with_capacity(capacity * channels),
            at: 0,
            peaks: VecDeque::with_capacity(capacity + 2),
            frame: 0,
            lookahead: 0,
            peak: 0.0,
            gain: 1.0,
            attack: 0.0,
            release: 0.0,
            idle: true,
        };
        limiter.reconfigure_sample_rate(sample_rate);
        limiter
    }

    fn lookahead_at(sample_rate: u32) -> u64 {
        (u64::from(sample_rate) * u64::from(LOOKAHEAD_MS) / 1000).max(2)
    }

    pub fn reconfigure_sample_rate(&mut self, sample_rate: u32) {
        let max_frames = (self.delay.capacity() / self.channels).min(self.peaks.capacity() - 2);
        self.lookahead = Self::lookahead_at(sample_rate).min(max_frames as u64);
        self.delay
            .resize(self.lookahead as usize * self.channels, 0.0);
        // Down within the lookahead: after it, less than 0.3% of the way is left.
        self.attack = 1.0 - (-6.0 / (self.lookahead - 1) as f32).exp();
        self.release = 1.0 - (-1000.0 / (RELEASE_MS * sample_rate.max(1) as f32)).exp();
        self.reset();
    }

    /// Returns the fixed lookahead latency in frames.
    #[inline]
    pub fn lookahead_frames(&self) -> usize {
        self.lookahead as usize
    }

    /// Clears buffered delay audio and resets gain reduction to unity without reallocating.
    pub fn reset(&mut self) {
        self.delay.fill(0.0);
        self.peaks.clear();
        self.at = 0;
        self.frame = 0;
        self.boost_until = 0;
        self.peak = 0.0;
        self.gain = 1.0;
        self.idle = !self.on.load(Ordering::Relaxed);
    }

    /// On as well for the frame about to come in, and until it's out.
    #[inline]
    pub fn boost(&mut self) {
        self.boost_until = self.frame + self.lookahead + 1;
    }

    /// One sample in (channel `channel` of the frame), the one from `LOOKAHEAD_MS`
    /// earlier out.
    #[inline]
    pub fn process(&mut self, s: f32, channel: usize) -> f32 {
        let clean = if s.is_finite() { s } else { 0.0 };
        let active = self.frame < self.boost_until || self.on.load(Ordering::Relaxed);

        // Stereo-linked brickwall safety on the exiting frame at channel 0 so no step
        // transient can overshoot CEILING by even 0.25% while active.
        if channel == 0 && active {
            let len = self.delay.len();
            let mut exit_peak = 0.0_f32;
            for c in 0..self.channels {
                exit_peak = exit_peak.max(self.delay[(self.at + c) % len].abs());
            }
            if exit_peak * self.gain > CEILING {
                self.gain = (CEILING / exit_peak).min(self.gain);
            }
        }

        let out = std::mem::replace(&mut self.delay[self.at], clean);
        self.at += 1;
        if self.at >= self.delay.len() {
            self.at = 0;
        }
        self.peak = self.peak.max(clean.abs());
        let apply_gain = self.gain;
        if channel + 1 >= self.channels {
            self.end_frame();
        }
        (out * apply_gain).clamp(-1.0, 1.0)
    }

    /// Rebuilds the monotonic peak deque from the frames currently residing in `delay`
    /// (oldest at `self.at`, newest just written before `self.at`).
    fn rebuild_peaks(&mut self) {
        self.peaks.clear();
        let look = self.lookahead as usize;
        let len = self.delay.len();
        let start_i = (self.lookahead - 1).saturating_sub(self.frame) as usize;
        for i in start_i..look {
            let base = (self.at + i * self.channels) % len;
            let mut p = 0.0_f32;
            for c in 0..self.channels {
                p = p.max(self.delay[base + c].abs());
            }
            let f = self.frame + i as u64 - (self.lookahead - 1);
            while self.peaks.back().is_some_and(|&(_, back_p)| back_p <= p) {
                self.peaks.pop_back();
            }
            self.peaks.push_back((f, p));
        }
        self.idle = false;
    }

    fn end_frame(&mut self) {
        let peak = std::mem::take(&mut self.peak);
        let active = self.frame + 1 < self.boost_until || self.on.load(Ordering::Relaxed);

        if !active && self.gain >= 1.0 - 1e-6 {
            self.gain = 1.0;
            if !self.idle {
                self.peaks.clear();
                self.idle = true;
            }
            self.frame += 1;
            return;
        }

        if self.idle {
            self.rebuild_peaks();
        } else {
            while self.peaks.back().is_some_and(|&(_, p)| p <= peak) {
                self.peaks.pop_back();
            }
            self.peaks.push_back((self.frame, peak));
            while self
                .peaks
                .front()
                .is_some_and(|&(f, _)| f + self.lookahead <= self.frame)
            {
                self.peaks.pop_front();
            }
        }

        self.frame += 1;
        let loudest = self.peaks.front().map_or(0.0, |&(_, p)| p);
        let want = if active && loudest > CEILING {
            CEILING / loudest
        } else {
            1.0
        };
        let k = if want < self.gain {
            self.attack
        } else {
            self.release
        };
        self.gain += (want - self.gain) * k;
        if want >= 1.0 && (1.0 - self.gain) < 1e-6 {
            self.gain = 1.0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limiter(on: bool) -> Limiter {
        Limiter::new(Arc::new(AtomicBool::new(on)), 48_000, 2)
    }

    /// Runs stereo frames of `f(i)` through, returning what comes out.
    fn run(l: &mut Limiter, frames: usize, f: impl Fn(usize) -> f32) -> Vec<f32> {
        (0..frames)
            .flat_map(|i| [f(i), f(i)])
            .enumerate()
            .map(|(n, s)| l.process(s, n % 2))
            .collect()
    }

    fn sine(i: usize, amp: f32) -> f32 {
        amp * (i as f32 * 2.0 * std::f32::consts::PI * 440.0 / 48_000.0).sin()
    }

    #[test]
    fn below_the_ceiling_it_only_delays() {
        let mut l = limiter(true);
        let out = run(&mut l, 4_800, |i| sine(i, 0.8));
        let lag = 96; // 2 ms at 48 kHz
        for i in 0..4_800 - lag {
            assert_eq!(out[(i + lag) * 2], sine(i, 0.8));
        }
    }

    #[test]
    fn a_song_turned_up_twice_keeps_its_peaks_under_the_ceiling() {
        let mut l = limiter(true);
        let initial_cap = l.peaks.capacity();
        // A full-scale song turned up 6 dB, and a click out of silence (no warning but the lookahead).
        let out = run(&mut l, 48_000, |i| {
            if i < 24_000 {
                sine(i, 2.0)
            } else if i == 30_000 {
                2.0
            } else {
                0.0
            }
        });
        let max = out.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        assert!(max <= CEILING + 1e-5, "peak {max}");
        // Turned down, not cut off: the loud part still comes out near the ceiling.
        assert!(
            out[20_000 * 2..21_000 * 2]
                .iter()
                .any(|s| s.abs() > CEILING * 0.95)
        );
        assert_eq!(
            l.peaks.capacity(),
            initial_cap,
            "peak deque must never reallocate on the audio thread"
        );
    }

    #[test]
    fn it_lets_go_after_the_peaks() {
        let mut l = limiter(true);
        run(&mut l, 4_800, |i| sine(i, 2.0));
        // A second of quiet music after: back to as it was.
        let out = run(&mut l, 48_000, |i| sine(i, 0.5));
        assert!(
            (out[47_000 * 2..].iter().fold(0.0f32, |m, s| m.max(s.abs())) - 0.5).abs() < 0.01
        );
    }

    #[test]
    fn a_boost_covers_its_peaks_until_theyre_out() {
        let mut l = limiter(false);
        // Turned up until the click goes in, then not.
        let out: Vec<f32> = (0..4_800)
            .flat_map(|i| {
                if i <= 1_000 {
                    l.boost();
                }
                let s = if i == 1_000 { 2.0 } else { 0.0 };
                [l.process(s, 0), l.process(s, 1)]
            })
            .collect();
        let max = out.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        assert!(max <= CEILING + 1e-5, "peak {max}");
    }

    #[test]
    fn off_it_changes_nothing_but_clipping() {
        let mut l = limiter(false);
        let out = run(&mut l, 4_800, |i| sine(i, 0.95));
        assert_eq!(out[1_000 * 2], sine(1_000 - 96, 0.95));
        assert!(out.iter().all(|s| s.abs() <= 0.95));
        assert!(l.idle);
    }

    #[test]
    fn activating_from_idle_rebuilds_peaks_and_catches_queued_transient() {
        let on = Arc::new(AtomicBool::new(false));
        let mut l = Limiter::new(Arc::clone(&on), 48_000, 2);
        // Push a 2.0 spike while idle; halfway through the 2ms delay line, turn limiter ON.
        let mut max_out = 0.0_f32;
        for i in 0..300 {
            if i == 150 {
                on.store(true, Ordering::Relaxed);
            }
            let s = if i == 110 { 2.0 } else { 0.1 };
            let o0 = l.process(s, 0);
            let o1 = l.process(s, 1);
            if i >= 150 {
                max_out = max_out.max(o0.abs()).max(o1.abs());
            }
        }
        assert!(!l.idle);
        assert!(
            max_out <= CEILING + 1e-5,
            "rebuild_peaks missed queued transient: {max_out}"
        );
    }
}
