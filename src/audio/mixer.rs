use std::f32::consts::{FRAC_PI_2, PI};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering, fence};

use ringbuf::traits::{Consumer, Observer, Producer, Split};
use ringbuf::{HeapCons, HeapProd, HeapRb};

use crate::audio::eq::{Eq, EqParams};
use crate::audio::limiter::Limiter;
use crate::audio::loudness::{DynamicLoudness, DynamicLoudnessParams, LateNight, LateNightParams};
use crate::config::AudioDspConfig;
pub use crate::models::{CrossfadeStyle, MAX_CROSSFADE_MS};

/// Internal anti-click micro-ramp duration in milliseconds (20ms).
pub const MICRO_RAMP_MS: u32 = 20;

/// Perceptual dB-uniform cold-start fade-in duration in milliseconds (700 ms) when starting from idle/stopped.
pub const COLD_START_FADE_MS: u32 = 700;

/// Silent DAC wake-up pre-roll duration in milliseconds (80 ms) armed when reopening a closed output stream.
pub const PREROLL_SILENCE_MS: u32 = 80;

/// Peak sample amplitude threshold (~ -66 dBFS) below which leading silent/zero pre-roll frames
/// do not advance a pending cold-start fade-in counter.
const COLD_START_SIGNAL_THRESHOLD: f32 = 5e-4;

/// Smooth pause fade-out duration in milliseconds (250 ms) when `instant_pause` is disabled.
pub const PAUSE_FADE_MS: u32 = 250;

/// Smooth resume fade-in duration in milliseconds (400 ms) when `instant_pause` is disabled.
pub const RESUME_FADE_MS: u32 = 400;

/// Fast anti-click pause/resume ramp duration in milliseconds (5 ms) when `instant_pause` is enabled.
pub const INSTANT_FADE_MS: u32 = 5;

/// Minimum pause/resume fade duration floor in milliseconds (5 ms).
pub const PAUSE_FADE_FLOOR_MS: u32 = INSTANT_FADE_MS;

/// Overlap crossfade duration in milliseconds for forward & backward seeks (200ms).
pub const SEEK_CROSSFADE_MS: u32 = 200;

/// Default crossfade duration in milliseconds for stacked/rapid consecutive skips (550ms).
pub const RAPID_SKIP_CROSSFADE_MS: u32 = 550;

/// Short cosine de-click ramp in milliseconds at `t = 0` for compensated equal-power stacked entry.
const STACKED_DECLICK_MS: u32 = 10;

/// Default fade-out duration in milliseconds for manual track skips / sweeps (350ms).
pub const MANUAL_SKIP_FADE_MS: u32 = 350;

/// 4th-order Linkwitz-Riley (24 dB/oct) crossover frequency in Hz for `CrossfadeStyle::AutoDj`.
pub const AUTO_DJ_CROSSOVER_HZ: f32 = 230.0;

/// Minimum musical beat interval in milliseconds (~182 BPM) for Auto DJ kick-onset tracking.
pub const AUTO_DJ_BEAT_MIN_MS: u32 = 330;

/// Maximum musical beat interval in milliseconds (~80 BPM) for Auto DJ kick-onset tracking.
pub const AUTO_DJ_BEAT_MAX_MS: u32 = 750;

/// Maximum phase-alignment entry hold in milliseconds (`0..=450 ms`) for Auto DJ Deck B entry.
pub const AUTO_DJ_MAX_ALIGN_DELAY_MS: u32 = 450;

/// Near-silence threshold in dBFS (`-45.0 dBFS`) for incoming crossfade leading-silence trim.
pub const LEADING_SILENCE_THRESHOLD_DBFS: f32 = -45.0;

/// Linear amplitude threshold corresponding to `-45.0 dBFS` (`10^(-45/20)`).
pub const LEADING_SILENCE_THRESHOLD_LINEAR: f32 = 0.005_623_413_3;

/// Maximum leading silence trimmed when arming an incoming track (2,500ms).
pub const MAX_LEADING_SILENCE_TRIM_MS: u32 = 2_500;

/// Outro silence threshold in dBFS (`-38.0 dBFS`) for adaptive early auto-mix detection.
pub const OUTRO_SILENCE_THRESHOLD_DBFS: f32 = -38.0;

/// Linear RMS threshold corresponding to `-38.0 dBFS` (`10^(-38/20)`).
pub const OUTRO_SILENCE_THRESHOLD_LINEAR: f32 = 0.012_589_254;

/// Maximum loudness matching gain adjustment in dB (`±6.0 dB`).
pub const MAX_LOUDNESS_MATCH_DB: f32 = 6.0;

const UNDERRUN_RECOVERY_MS: u32 = 2;

/// Normalized 2nd-order IIR biquad coefficients (`a0 = 1`).
#[derive(Debug, Clone, Copy)]
struct BiquadCoeffs {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
}

/// Transposed Direct Form II (`f64`) biquad state.
#[derive(Debug, Clone, Copy, Default)]
struct BiquadState {
    z1: f64,
    z2: f64,
}

impl BiquadState {
    #[inline]
    fn process(&mut self, x: f64, c: &BiquadCoeffs) -> f64 {
        let y = c.b0 * x + self.z1;
        self.z1 = c.b1 * x - c.a1 * y + self.z2;
        self.z2 = c.b2 * x - c.a2 * y;
        y
    }

    #[inline]
    fn process_clean(&mut self, x: f64, c: &BiquadCoeffs) -> f64 {
        let x = if x.is_finite() { x } else { 0.0 };
        let y = c.b0 * x + self.z1;
        let mut z1 = c.b1 * x - c.a1 * y + self.z2;
        let mut z2 = c.b2 * x - c.a2 * y;
        if z1.abs() < 1e-30 {
            z1 = 0.0;
        }
        if z2.abs() < 1e-30 {
            z2 = 0.0;
        }
        self.z1 = z1;
        self.z2 = z2;
        if y.is_finite() { y } else { 0.0 }
    }
}

/// 4th-order Linkwitz-Riley (`LR4`, 24 dB/oct) crossover coefficients built from two cascaded
/// 2nd-order Butterworth (`Q = 1 / sqrt(2)`) stages per band. `LP + HP` sums in-phase to unity.
#[derive(Debug, Clone, Copy)]
pub struct Lr4Coeffs {
    lp: BiquadCoeffs,
    hp: BiquadCoeffs,
}

impl Lr4Coeffs {
    pub fn new(sample_rate: u32, cutoff_hz: f64) -> Self {
        let rate = f64::from(sample_rate.max(1));
        let fc = cutoff_hz.clamp(10.0, rate * 0.45);
        let k = (std::f64::consts::PI * fc / rate).tan();
        let k2 = k * k;
        let sqrt2_k = std::f64::consts::SQRT_2 * k;
        let a0 = 1.0 + sqrt2_k + k2;
        let a1 = 2.0 * (k2 - 1.0) / a0;
        let a2 = (1.0 - sqrt2_k + k2) / a0;
        let lp = BiquadCoeffs {
            b0: k2 / a0,
            b1: (2.0 * k2) / a0,
            b2: k2 / a0,
            a1,
            a2,
        };
        let hp = BiquadCoeffs {
            b0: 1.0 / a0,
            b1: -2.0 / a0,
            b2: 1.0 / a0,
            a1,
            a2,
        };
        Self { lp, hp }
    }
}

/// Stereo 4th-order Linkwitz-Riley crossover filter state (per voice).
#[derive(Debug, Clone, Default)]
pub struct Lr4Crossover {
    lp1: [BiquadState; 2],
    lp2: [BiquadState; 2],
    hp1: [BiquadState; 2],
    hp2: [BiquadState; 2],
}

impl Lr4Crossover {
    #[inline]
    pub fn reset(&mut self) {
        self.lp1 = [BiquadState::default(); 2];
        self.lp2 = [BiquadState::default(); 2];
        self.hp1 = [BiquadState::default(); 2];
        self.hp2 = [BiquadState::default(); 2];
    }

    /// Splits a stereo frame into phase-aligned `(low_band, high_band)` signals.
    #[inline]
    pub fn process_frame(&mut self, pair: [f32; 2], coeffs: &Lr4Coeffs) -> ([f32; 2], [f32; 2]) {
        let l = f64::from(pair[0]);
        let r = f64::from(pair[1]);

        let lp_l = self.lp2[0].process_clean(self.lp1[0].process_clean(l, &coeffs.lp), &coeffs.lp);
        let lp_r = self.lp2[1].process_clean(self.lp1[1].process_clean(r, &coeffs.lp), &coeffs.lp);

        let hp_l = self.hp2[0].process_clean(self.hp1[0].process_clean(l, &coeffs.hp), &coeffs.hp);
        let hp_r = self.hp2[1].process_clean(self.hp1[1].process_clean(r, &coeffs.hp), &coeffs.hp);

        ([lp_l as f32, lp_r as f32], [hp_l as f32, hp_r as f32])
    }
}

/// Per-voice real-time RMS energy tracker for `Auto DJ` low band (`< 230 Hz`) and full band.
#[derive(Debug, Clone, Default)]
struct AutoDjEnergy {
    sample_rate: u32,
    alpha: f64,
    low_ms: f64,
    full_ms: f64,
    frames: u64,
}

impl AutoDjEnergy {
    #[inline]
    fn reset(&mut self) {
        self.low_ms = 0.0;
        self.full_ms = 0.0;
        self.frames = 0;
    }

    #[inline]
    fn process_frame(&mut self, low: [f32; 2], full: [f32; 2], sample_rate: u32) {
        let rate = sample_rate.max(1);
        if self.sample_rate != rate {
            self.sample_rate = rate;
            self.alpha = 1.0 - (-1.0 / (0.060 * f64::from(rate))).exp();
        }
        self.frames += 1;
        let a = self.alpha.max(1.0 / (self.frames as f64));
        let ll = f64::from(low[0]);
        let lr = f64::from(low[1]);
        let fl = f64::from(full[0]);
        let fr = f64::from(full[1]);
        let low_sq = if ll.is_finite() && lr.is_finite() {
            0.5 * (ll * ll + lr * lr)
        } else {
            0.0
        };
        let full_sq = if fl.is_finite() && fr.is_finite() {
            0.5 * (fl * fl + fr * fr)
        } else {
            0.0
        };
        self.low_ms += a * (low_sq - self.low_ms);
        self.full_ms += a * (full_sq - self.full_ms);
    }

    #[inline]
    fn low_rms(&self) -> f32 {
        self.low_ms.max(0.0).sqrt() as f32
    }

    #[inline]
    fn full_rms(&self) -> f32 {
        self.full_ms.max(0.0).sqrt() as f32
    }
}

/// Real-time adaptive bass-clash detector and complementary low-band swap window controller.
#[derive(Debug, Clone)]
pub struct AutoDjAdaptiveState {
    alpha: f32,
    clash_smooth: f32,
    center_smooth: f32,
    beat_swap_center: Option<f32>,
}

impl AutoDjAdaptiveState {
    // Assume a bass clash until both decks have supplied enough energy samples.
    const INITIAL_CLASH: f32 = 1.0;

    pub fn new(sample_rate: u32) -> Self {
        let rate = f64::from(sample_rate.max(1));
        let alpha = (1.0 - (-1.0 / (0.080 * rate)).exp()) as f32;
        Self {
            alpha,
            clash_smooth: Self::INITIAL_CLASH,
            center_smooth: 0.5,
            beat_swap_center: None,
        }
    }

    #[inline]
    pub fn reset(&mut self) {
        self.clash_smooth = Self::INITIAL_CLASH;
        self.center_smooth = 0.5;
        self.beat_swap_center = None;
    }

    /// Seeds a predicted beat-grid midpoint center (`0.38..=0.62`) at Auto DJ crossfade start
    /// before progress reaches the low-band swap window (zero discontinuity).
    #[inline]
    pub fn seed_beat_swap_center(&mut self, center_x: Option<f32>) {
        if let Some(c) = center_x {
            let clamped = c.clamp(0.38, 0.62);
            self.beat_swap_center = Some(clamped);
            self.center_smooth = clamped;
        }
    }

    /// Locks/updates the bass-swap center onto a real-time kick onset near the midpoint when
    /// both tracks exhibit strong bass clash (`center_smooth` slews smoothly for click-free audio).
    #[inline]
    pub fn notify_midpoint_kick(&mut self, x: f32) {
        if self.clash_smooth >= 0.35 && (0.35..=0.62).contains(&x) {
            let clamped = x.clamp(0.38, 0.62);
            let (lo_start, _) = Self::low_band_window(self.clash_smooth, self.center_smooth);
            self.beat_swap_center = Some(clamped);
            if x < lo_start {
                self.center_smooth = clamped;
            }
        }
    }

    #[inline]
    fn bass_presence(low_rms: f32, full_rms: f32) -> f32 {
        if !low_rms.is_finite() || !full_rms.is_finite() {
            return 0.0;
        }
        let abs_level = smoothstep((low_rms - 0.02) / 0.10);
        let ratio = low_rms / (full_rms + 1e-4);
        let rel_level = smoothstep((ratio - 0.15) / 0.25);
        abs_level * rel_level
    }

    /// Computes normalized low-band swap window `(lo_start, lo_end)` within `[0.0, 1.0]`.
    #[inline]
    pub fn low_band_window(clash: f32, center: f32) -> (f32, f32) {
        let clash = clash.clamp(0.0, 1.0);
        let width = (1.0 - 0.76 * clash).clamp(0.24, 1.0);
        let center = center.clamp(0.38, 0.62);
        let lo_start = (center - 0.5 * width).clamp(0.0, 1.0 - width);
        let lo_end = (lo_start + width).min(1.0);
        (lo_start, lo_end)
    }

    /// Advances smoothed bass-clash and energy-crossover estimates and returns `(lo_start, lo_end)`.
    #[inline]
    pub fn step(
        &mut self,
        out_low_rms: f32,
        out_full_rms: f32,
        in_low_rms: f32,
        in_full_rms: f32,
    ) -> (f32, f32) {
        let b_out = Self::bass_presence(out_low_rms, out_full_rms);
        let b_in = Self::bass_presence(in_low_rms, in_full_rms);
        let clash_target = (b_out * b_in).clamp(0.0, 1.0);
        let balance = ((out_low_rms - in_low_rms) / (out_low_rms + in_low_rms + 1e-4))
            .clamp(-1.0, 1.0);
        let center_target = if let Some(beat_c) = self.beat_swap_center {
            if clash_target >= 0.25 || self.clash_smooth >= 0.25 {
                beat_c
            } else {
                0.50 + 0.12 * clash_target * balance
            }
        } else {
            0.50 + 0.12 * clash_target * balance
        };

        self.clash_smooth += self.alpha * (clash_target - self.clash_smooth);
        self.center_smooth += self.alpha * (center_target - self.center_smooth);
        Self::low_band_window(self.clash_smooth, self.center_smooth)
    }

    /// Returns the most recently adapted `(lo_start, lo_end)` bass-swap window.
    #[inline]
    pub fn current_window(&self) -> (f32, f32) {
        Self::low_band_window(self.clash_smooth, self.center_smooth)
    }

    /// Perceptual incoming `(full, bass)` gains for normalized progress `x` and `lo_window`.
    #[inline]
    pub fn adaptive_gains(x: f32, lo_window: (f32, f32)) -> FadeGains {
        let span = (lo_window.1 - lo_window.0).max(1e-4);
        FadeGains {
            full: perceptual_fade_in(x),
            bass: perceptual_fade_in((x - lo_window.0) / span),
        }
    }
}

/// Ultra-lightweight sidechain 1-pole (`~200 Hz`) low-band kick onset and beat-period tracker.
/// Keeps the audio signal path strictly bypassed while tracking Deck A's last ~2.2 s of kicks.
#[derive(Debug, Clone)]
pub struct KickBeatTracker {
    sample_rate: u32,
    lp_alpha: f32,
    lp_state: f32,
    hop_frames: u32,
    hop_count: u32,
    hop_energy: f32,
    fast_env: f32,
    slow_env: f32,
    prev_fast_env: f32,
    total_frames: u64,
    onsets: [u64; 8],
    onset_head: usize,
    onset_count: usize,
}

impl Default for KickBeatTracker {
    fn default() -> Self {
        Self::new(48_000)
    }
}

impl KickBeatTracker {
    const LP_CUTOFF_HZ: f64 = 200.0;
    const MIN_KICK_RMS: f32 = 0.04;
    const ONSET_CONTRAST: f32 = 1.45;
    const REFRACTORY_MS: u64 = 260;
    const HISTORY_MS: u64 = 2_200;

    pub fn new(sample_rate: u32) -> Self {
        let mut tracker = Self {
            sample_rate: 0,
            lp_alpha: 0.0,
            lp_state: 0.0,
            hop_frames: 48,
            hop_count: 0,
            hop_energy: 0.0,
            fast_env: 0.0,
            slow_env: 0.0,
            prev_fast_env: 0.0,
            total_frames: 0,
            onsets: [0; 8],
            onset_head: 0,
            onset_count: 0,
        };
        tracker.configure_rate(sample_rate);
        tracker
    }

    #[inline]
    fn configure_rate(&mut self, sample_rate: u32) {
        let rate = sample_rate.max(1);
        if self.sample_rate != rate {
            self.sample_rate = rate;
            self.lp_alpha =
                (1.0 - (-2.0 * std::f64::consts::PI * Self::LP_CUTOFF_HZ / f64::from(rate)).exp())
                    as f32;
            self.hop_frames = (rate / 1000).max(1);
        }
    }

    /// Feeds one stereo frame into the sidechain low-band follower. Returns `true` when a kick
    /// onset is detected on this frame.
    #[inline]
    pub fn process_frame(&mut self, pair: [f32; 2], sample_rate: u32) -> bool {
        self.configure_rate(sample_rate);
        let l = if pair[0].is_finite() { pair[0] } else { 0.0 };
        let r = if pair[1].is_finite() { pair[1] } else { 0.0 };
        let mono = 0.5 * (l + r);
        self.lp_state += self.lp_alpha * (mono - self.lp_state);
        if self.lp_state.abs() < 1e-20 {
            self.lp_state = 0.0;
        }
        self.hop_energy += self.lp_state * self.lp_state;
        self.hop_count += 1;
        self.total_frames += 1;

        if self.hop_count < self.hop_frames {
            return false;
        }

        let rms = (self.hop_energy / self.hop_count as f32).max(0.0).sqrt();
        self.hop_energy = 0.0;
        self.hop_count = 0;

        // 1 ms control-rate envelope followers: tau_fast = 8 ms, tau_slow = 260 ms.
        const ALPHA_FAST: f32 = 0.117_503_1;
        const ALPHA_SLOW: f32 = 0.003_838_8;
        self.prev_fast_env = self.fast_env;
        self.fast_env += ALPHA_FAST * (rms - self.fast_env);
        self.slow_env += ALPHA_SLOW * (rms - self.slow_env);

        let refractory_frames = (Self::REFRACTORY_MS * u64::from(self.sample_rate)) / 1000;
        let last_onset = if self.onset_count > 0 {
            Some(self.onsets[(self.onset_head + self.onsets.len() - 1) % self.onsets.len()])
        } else {
            None
        };
        let past_refractory = last_onset
            .is_none_or(|prev| self.total_frames.saturating_sub(prev) >= refractory_frames);

        if past_refractory
            && self.fast_env >= Self::MIN_KICK_RMS
            && self.fast_env > self.prev_fast_env
            && self.fast_env > self.slow_env * Self::ONSET_CONTRAST
        {
            self.onsets[self.onset_head] = self.total_frames;
            self.onset_head = (self.onset_head + 1) % self.onsets.len();
            if self.onset_count < self.onsets.len() {
                self.onset_count += 1;
            }
            return true;
        }
        false
    }

    /// Estimates `(last_onset_frame, beat_period_frames)` from recent onsets within `[330..=750 ms]`.
    pub fn estimate_beat_grid(&self) -> Option<(u64, u64)> {
        if self.onset_count < 2 || self.sample_rate == 0 {
            return None;
        }
        let rate = u64::from(self.sample_rate);
        let min_period = (u64::from(AUTO_DJ_BEAT_MIN_MS) * rate) / 1000;
        let max_period = (u64::from(AUTO_DJ_BEAT_MAX_MS) * rate) / 1000;
        let history_frames = (Self::HISTORY_MS * rate) / 1000;

        let mut recent = [0u64; 8];
        let mut recent_len = 0usize;
        let oldest = (self.onset_head + self.onsets.len() - self.onset_count) % self.onsets.len();
        for i in 0..self.onset_count {
            let ts = self.onsets[(oldest + i) % self.onsets.len()];
            if self.total_frames.saturating_sub(ts) <= history_frames {
                recent[recent_len] = ts;
                recent_len += 1;
            }
        }
        if recent_len < 2 {
            return None;
        }

        let last_onset = recent[recent_len - 1];
        if self.total_frames.saturating_sub(last_onset) > max_period + max_period / 2 {
            return None;
        }

        let mut dts = [0u64; 7];
        let mut dt_len = 0usize;
        for i in 1..recent_len {
            let dt = recent[i].saturating_sub(recent[i - 1]);
            if (min_period..=max_period).contains(&dt) {
                dts[dt_len] = dt;
                dt_len += 1;
            } else if dt > max_period && dt <= max_period * 2 {
                let half = dt / 2;
                if (min_period..=max_period).contains(&half) {
                    dts[dt_len] = half;
                    dt_len += 1;
                }
            }
        }
        if dt_len == 0 {
            return None;
        }

        dts[..dt_len].sort_unstable();
        let period = dts[dt_len / 2];

        if dt_len >= 2 {
            let consistent = dts[..dt_len]
                .iter()
                .filter(|&&dt| dt.abs_diff(period) * 5 <= period)
                .count();
            if consistent * 2 < dt_len {
                return None;
            }
        } else if self.total_frames.saturating_sub(last_onset) > period + period / 4 {
            return None;
        }

        if self.total_frames.saturating_sub(last_onset) > period * 2 {
            return None;
        }
        Some((last_onset, period))
    }

    /// Returns `(frames_until_next_beat, beat_period_frames)` if a confident rhythm is locked.
    pub fn frames_until_next_beat(&self) -> Option<(u64, u64)> {
        let (last_onset, period) = self.estimate_beat_grid()?;
        let elapsed = self.total_frames.saturating_sub(last_onset);
        let rem = elapsed % period;
        let to_next = if rem == 0 { 0 } else { period - rem };
        Some((to_next, period))
    }
}

/// Scans up to `1_000 ms` of stereo PCM (post-silence-trim) for its first clear percussive
/// low-band (`< 230 Hz`) kick onset. Returns `None` on ambient/flat/non-percussive signals.
pub fn detect_first_kick_onset_in_pcm<F>(
    sample_at: F,
    avail_frames: usize,
    sample_rate: u32,
) -> Option<u64>
where
    F: Fn(usize) -> f32,
{
    let rate = sample_rate.max(1);
    let hop_frames = (rate / 1000).max(1) as usize;
    let min_hops = 150usize;
    let max_hops = (avail_frames / hop_frames).min(1000);
    if max_hops < min_hops {
        return None;
    }

    let lp_alpha = (1.0
        - (-2.0 * std::f64::consts::PI * KickBeatTracker::LP_CUTOFF_HZ / f64::from(rate)).exp())
        as f32;
    const ALPHA_FAST: f32 = 0.117_503_1;

    let mut envs = [0.0_f32; 1000];
    let mut lp_state = 0.0_f32;
    let mut fast_env = 0.0_f32;
    let mut peak_env = 0.0_f32;
    let mut sum_env = 0.0_f32;

    for (h, env_slot) in envs.iter_mut().take(max_hops).enumerate() {
        let base = h * hop_frames;
        let mut energy = 0.0_f32;
        for f in 0..hop_frames {
            let idx = (base + f) * 2;
            let l = sample_at(idx);
            let r = sample_at(idx + 1);
            let mono = 0.5
                * (if l.is_finite() { l } else { 0.0 } + if r.is_finite() { r } else { 0.0 });
            lp_state += lp_alpha * (mono - lp_state);
            energy += lp_state * lp_state;
        }
        let rms = (energy / hop_frames as f32).max(0.0).sqrt();
        fast_env += ALPHA_FAST * (rms - fast_env);
        *env_slot = fast_env;
        if fast_env > peak_env {
            peak_env = fast_env;
        }
        sum_env += fast_env;
    }

    let mean_env = sum_env / max_hops as f32;
    // Reject quiet or flat/sustained ambient signals with low peak-to-mean modulation.
    if peak_env < KickBeatTracker::MIN_KICK_RMS || peak_env < mean_env * 1.35 {
        return None;
    }

    let onset_thresh = (mean_env * 1.25)
        .max(peak_env * 0.45)
        .max(KickBeatTracker::MIN_KICK_RMS);
    for (h, &e) in envs.iter().take(max_hops).enumerate() {
        if e >= onset_thresh {
            return Some((h * hop_frames) as u64);
        }
    }
    None
}

/// Computes Deck B entry delay in frames (`0..=min(max_align_frames, period_frames)`) so Deck B's
/// first kick onset lands in phase with Deck A's next predicted kick beat.
pub fn compute_kick_alignment_delay_frames(
    next_a_frames: u64,
    period_frames: u64,
    first_b_frames: u64,
    max_align_frames: u64,
) -> u64 {
    if period_frames == 0 || max_align_frames == 0 {
        return 0;
    }
    let next_a = next_a_frames % period_frames;
    let first_b = first_b_frames % period_frames;
    let raw_delay = (next_a + period_frames - first_b) % period_frames;
    if raw_delay <= max_align_frames {
        raw_delay
    } else if period_frames.saturating_sub(raw_delay) <= raw_delay.saturating_sub(max_align_frames)
    {
        // Already closer to the beat right now than waiting until the cap.
        0
    } else {
        max_align_frames.min(period_frames)
    }
}

#[derive(Debug, Clone, Copy)]
struct KWeightingCoeffs {
    stage1: BiquadCoeffs,
    stage2: BiquadCoeffs,
}

impl KWeightingCoeffs {
    /// ITU-R BS.1770-4 K-weighting 2-biquad filter coefficients generalized for `sample_rate`.
    fn new(sample_rate: u32) -> Self {
        let rate = f64::from(sample_rate.max(1));

        // Stage 1: Acoustic head high-shelf pre-filter (+4 dB around 1682 Hz).
        let f1 = 1_681.974_450_955_533_f64.min(rate * 0.45);
        let q1 = 0.707_175_236_955_419_6_f64;
        let vh = 10.0_f64.powf(3.999_843_853_973_347 / 20.0);
        let vb = vh.powf(0.499_666_774_154_541_6);
        let k1 = (std::f64::consts::PI * f1 / rate).tan();
        let a0_1 = 1.0 + k1 / q1 + k1 * k1;
        let stage1 = BiquadCoeffs {
            b0: (vh + vb * k1 / q1 + k1 * k1) / a0_1,
            b1: 2.0 * (k1 * k1 - vh) / a0_1,
            b2: (vh - vb * k1 / q1 + k1 * k1) / a0_1,
            a1: 2.0 * (k1 * k1 - 1.0) / a0_1,
            a2: (1.0 - k1 / q1 + k1 * k1) / a0_1,
        };

        // Stage 2: RLB 2nd-order high-pass filter (~38.1 Hz).
        let f2 = 38.135_470_876_024_44_f64.min(rate * 0.45);
        let q2 = 0.500_327_037_323_877_3_f64;
        let k2 = (std::f64::consts::PI * f2 / rate).tan();
        let a0_2 = 1.0 + k2 / q2 + k2 * k2;
        let stage2 = BiquadCoeffs {
            b0: 1.0 / a0_2,
            b1: -2.0 / a0_2,
            b2: 1.0 / a0_2,
            a1: 2.0 * (k2 * k2 - 1.0) / a0_2,
            a2: (1.0 - k2 / q2 + k2 * k2) / a0_2,
        };

        Self { stage1, stage2 }
    }
}

/// Computes bounded loudness-matching gain in dB clamped to `[-6.0, +6.0] dB`.
#[inline]
pub fn compute_match_gain_db(outgoing_rms: f32, incoming_rms: f32) -> f32 {
    if !outgoing_rms.is_finite()
        || !incoming_rms.is_finite()
        || outgoing_rms <= 1e-6
        || incoming_rms <= 1e-6
    {
        return 0.0;
    }
    let db = 20.0 * (outgoing_rms / incoming_rms).log10();
    db.clamp(-MAX_LOUDNESS_MATCH_DB, MAX_LOUDNESS_MATCH_DB)
}

/// Per-voice ITU-R BS.1770-4 K-weighted loudness meter + unweighted 50 ms RMS outro tracker.
#[derive(Debug, Clone)]
pub struct LoudnessMeter {
    sample_rate: u32,
    coeffs: KWeightingCoeffs,
    stage1: [BiquadState; 2],
    stage2: [BiquadState; 2],
    alpha_fast: f64,
    alpha_slow: f64,
    alpha_unweighted: f64,
    fast_ms: f64,
    slow_ms: f64,
    unweighted_ms: f64,
    frames_seen: u64,
    prescanned: bool,
}

impl LoudnessMeter {
    pub fn new(sample_rate: u32) -> Self {
        let rate = sample_rate.max(1);
        let rate_f = f64::from(rate);
        Self {
            sample_rate: rate,
            coeffs: KWeightingCoeffs::new(rate),
            stage1: [BiquadState::default(); 2],
            stage2: [BiquadState::default(); 2],
            alpha_fast: 1.0 - (-1.0 / (0.400 * rate_f)).exp(),
            alpha_slow: 1.0 - (-1.0 / (1.000 * rate_f)).exp(),
            alpha_unweighted: 1.0 - (-1.0 / (0.050 * rate_f)).exp(),
            fast_ms: 0.0,
            slow_ms: 0.0,
            unweighted_ms: 0.0,
            frames_seen: 0,
            prescanned: false,
        }
    }

    #[inline]
    fn ensure_sample_rate(&mut self, sample_rate: u32) {
        let rate = sample_rate.max(1);
        if self.sample_rate != rate {
            let rate_f = f64::from(rate);
            self.sample_rate = rate;
            self.coeffs = KWeightingCoeffs::new(rate);
            self.alpha_fast = 1.0 - (-1.0 / (0.400 * rate_f)).exp();
            self.alpha_slow = 1.0 - (-1.0 / (1.000 * rate_f)).exp();
            self.alpha_unweighted = 1.0 - (-1.0 / (0.050 * rate_f)).exp();
        }
    }

    #[inline]
    fn seed_from(&mut self, temp: &Self) {
        self.fast_ms = temp.fast_ms;
        self.slow_ms = temp.slow_ms;
        self.unweighted_ms = temp.unweighted_ms;
        self.frames_seen = temp.frames_seen;
        self.prescanned = true;
    }

    /// Processes one stereo frame into K-weighted dual-EMA (`400 ms` / `1000 ms`) and unweighted `50 ms` trackers.
    #[inline]
    pub fn process_frame(&mut self, pair: [f32; 2]) {
        self.frames_seen += 1;
        let inv_n = 1.0 / (self.frames_seen as f64);

        let l = f64::from(pair[0]);
        let r = f64::from(pair[1]);
        let raw_ms = 0.5 * (l * l + r * r);
        let a_raw = self.alpha_unweighted.max(inv_n);
        self.unweighted_ms += a_raw * (raw_ms - self.unweighted_ms);

        let kw_l = self.stage2[0].process(
            self.stage1[0].process(l, &self.coeffs.stage1),
            &self.coeffs.stage2,
        );
        let kw_r = self.stage2[1].process(
            self.stage1[1].process(r, &self.coeffs.stage1),
            &self.coeffs.stage2,
        );
        let kw_ms = 0.5 * (kw_l * kw_l + kw_r * kw_r);

        let a_fast = self.alpha_fast.max(inv_n);
        let a_slow = self.alpha_slow.max(inv_n);
        self.fast_ms += a_fast * (kw_ms - self.fast_ms);
        self.slow_ms += a_slow * (kw_ms - self.slow_ms);
    }

    /// Returns blended K-weighted RMS loudness (`400 ms` fast / `1000 ms` slow).
    #[inline]
    pub fn current_rms(&self) -> f32 {
        (0.5 * (self.fast_ms + self.slow_ms)).max(0.0).sqrt() as f32
    }

    /// Returns unweighted `50 ms` RMS for outro silence detection.
    #[inline]
    pub fn unweighted_rms(&self) -> f32 {
        self.unweighted_ms.max(0.0).sqrt() as f32
    }

    /// Computes bounded loudness-matching gain in dB clamped to `[-6.0, +6.0] dB`.
    #[inline]
    pub fn compute_match_gain_db(outgoing_rms: f32, incoming_rms: f32) -> f32 {
        compute_match_gain_db(outgoing_rms, incoming_rms)
    }
}

/// Shared leading-silence onset finder using a `2 ms` RMS hysteresis window (`>= -45 dBFS`,
/// requiring two consecutive disjoint `2 ms` windows to reject isolated 1-sample clicks) plus
/// backward zero-crossing snap (up to `2 ms` before onset).
/// Returns `(frames_to_skip, hit_onset_or_cap)`.
fn find_leading_silence_onset<F>(
    sample_at: F,
    avail_frames: usize,
    sample_rate: u32,
    remaining_max_frames: u64,
    eof_or_finite: bool,
) -> (u64, bool)
where
    F: Fn(usize) -> f32,
{
    if remaining_max_frames == 0 {
        return (0, true);
    }
    if avail_frames == 0 {
        return (0, eof_or_finite);
    }

    let rate = sample_rate.max(1);
    let win = ((u64::from(rate) * 2) / 1000).max(1) as usize;
    let max_frames = avail_frames.min(remaining_max_frames as usize);

    // Not enough buffered frames to confirm two consecutive 2 ms windows yet.
    if avail_frames < 2 * win {
        if eof_or_finite {
            let skipped = max_frames as u64;
            let reached_cap = skipped >= remaining_max_frames || eof_or_finite;
            return (skipped, reached_cap);
        }
        return (0, false);
    }

    let thresh = f64::from(LEADING_SILENCE_THRESHOLD_LINEAR);
    let thresh_win_sq = thresh * thresh * (win as f64);

    let frame_energy = |frame_idx: usize| -> f64 {
        let l = f64::from(sample_at(frame_idx * 2));
        let r = f64::from(sample_at(frame_idx * 2 + 1));
        0.5 * (l * l + r * r)
    };

    let mut sum1 = 0.0_f64;
    let mut sum2 = 0.0_f64;
    for f in 0..win {
        sum1 += frame_energy(f);
        sum2 += frame_energy(f + win);
    }

    let max_t = (avail_frames - 2 * win).min(max_frames);
    let mut confirmed_start: Option<usize> = None;

    for t in 0..=max_t {
        if sum1 >= thresh_win_sq && sum2 >= thresh_win_sq {
            confirmed_start = Some(t);
            break;
        }
        if t < max_t {
            sum1 = (sum1 - frame_energy(t) + frame_energy(t + win)).max(0.0);
            sum2 = (sum2 - frame_energy(t + win) + frame_energy(t + 2 * win)).max(0.0);
        }
    }

    if let Some(t) = confirmed_start {
        let search_end = (t + 2 * win).min(avail_frames);
        let mut onset = t;
        for f in t..search_end {
            let l = sample_at(f * 2).abs();
            let r = sample_at(f * 2 + 1).abs();
            if l.max(r) >= LEADING_SILENCE_THRESHOLD_LINEAR {
                onset = f;
                break;
            }
        }

        // Snap backward up to 2 ms before onset to a clean zero-crossing on primary/active channel.
        let snap_floor = onset.saturating_sub(win);
        let mut snapped = onset;
        for f in ((snap_floor + 1)..=onset).rev() {
            let prev_l = sample_at((f - 1) * 2);
            let curr_l = sample_at(f * 2);
            let next_l = if f + 1 < avail_frames {
                sample_at((f + 1) * 2)
            } else {
                curr_l
            };

            let l_cross = (prev_l < 0.0 && curr_l > 0.0) || (prev_l > 0.0 && curr_l < 0.0);
            let l_exact_zero = curr_l == 0.0 && next_l != 0.0;
            if l_exact_zero {
                snapped = f;
                break;
            }
            if l_cross {
                snapped = if prev_l.abs() < curr_l.abs() { f - 1 } else { f };
                break;
            }
        }

        let trimmed = (snapped.min(max_frames)) as u64;
        return (trimmed, true);
    }

    // No onset confirmed yet across available frames.
    if avail_frames as u64 >= remaining_max_frames {
        return (remaining_max_frames, true);
    }
    if eof_or_finite {
        return (max_frames as u64, true);
    }

    // Hold back the trailing 2*win frames in case a real onset straddles the buffer tail.
    let safe_skip = max_frames.saturating_sub(2 * win) as u64;
    (safe_skip, false)
}

/// Counts leading silent stereo frames in `interleaved_stereo` using `2 ms` RMS window
/// hysteresis (`< -45 dBFS`) and backward zero-crossing snap, capped at `max_trim_ms`.
pub fn count_leading_silent_frames(
    interleaved_stereo: &[f32],
    sample_rate: u32,
    max_trim_ms: u32,
) -> usize {
    let max_frames = (u64::from(max_trim_ms) * u64::from(sample_rate.max(1))) / 1000;
    let avail_frames = interleaved_stereo.len() / 2;
    let (trimmed, _) = find_leading_silence_onset(
        |idx| interleaved_stereo[idx],
        avail_frames,
        sample_rate,
        max_frames,
        true,
    );
    trimmed as usize
}

/// Raised-cosine S-curve micro-ramp: `0.5 * (1 - cos(t * pi))` for `t in [0.0, 1.0]`.
#[inline]
pub fn cosine_micro_ramp(t: f32) -> f32 {
    let clamped = t.clamp(0.0, 1.0);
    0.5 * (1.0 - (clamped * PI).cos())
}

/// Complementary gain pair returned by [`CrossfadeStyle::gains`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FadeGains {
    pub full: f32,
    pub bass: f32,
}

/// Smoothstep curve: `x * x * (3.0 - 2.0 * x)` for `x in [0.0, 1.0]`.
#[inline]
pub fn smoothstep(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Perceptual dB-uniform fade-in curve for `t in [0.0, 1.0]`.
/// Maps `smoothstep(t)` logarithmically across `-40 dB .. 0 dB` (`10^(-2 * (1 - s))`)
/// multiplied by a `4%` cosine micro-ramp so `g(0) = 0.0`, `g'(0) = 0.0`, `g(1) = 1.0`,
/// `g'(1) = 0.0`, and perceived loudness rises uniformly with no dead silence hole.
#[inline]
pub fn perceptual_fade_in(t: f32) -> f32 {
    if !t.is_finite() || t <= 0.0 {
        return 0.0;
    }
    let t = t.clamp(0.0, 1.0);
    if t >= 1.0 {
        return 1.0;
    }
    let s = smoothstep(t);
    let db_gain = 10.0_f32.powf(-2.0 * (1.0 - s));
    let entry = if t < 0.04 {
        0.5 * (1.0 - (PI * (t / 0.04)).cos())
    } else {
        1.0
    };
    db_gain * entry
}

impl CrossfadeStyle {
    /// Computes incoming `(full, bass)` gains at normalized progress `x in [0.0, 1.0]`.
    /// `AutoDj` applies the perceptual curve within a default `[0.38..0.62]` bass swap window.
    #[inline]
    pub fn gains(self, x: f32) -> FadeGains {
        match self {
            Self::Linear => {
                let g = x.clamp(0.0, 1.0);
                FadeGains { full: g, bass: g }
            }
            Self::Smooth => {
                let g = perceptual_fade_in(x);
                FadeGains { full: g, bass: g }
            }
            Self::AutoDj => AutoDjAdaptiveState::adaptive_gains(x, (0.38, 0.62)),
        }
    }

    #[inline]
    fn gains_with_window(self, x: f32, auto_dj_window: Option<(f32, f32)>) -> FadeGains {
        match (self, auto_dj_window) {
            (Self::AutoDj, Some(window)) => AutoDjAdaptiveState::adaptive_gains(x, window),
            _ => self.gains(x),
        }
    }
}

/// Per-voice fade envelope state.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum VoiceFadeState {
    Steady,
    FadeIn {
        elapsed_frames: u64,
        total_frames: u64,
        style: CrossfadeStyle,
    },
    /// Perceptual dB-uniform cold-start fade-in over `COLD_START_FADE_MS` (700 ms).
    /// Armed at `0.0` until the voice outputs its first non-silent PCM frame.
    ColdStartFadeIn {
        elapsed_frames: u64,
        total_frames: u64,
        started: bool,
    },
    /// Compensated equal-power fade-in for stacked/rapid mid-fade switches (`A -> B -> C`),
    /// with a short ~10 ms entry de-click and gradual makeup for low outgoing RMS.
    EqualPowerFadeIn {
        elapsed_frames: u64,
        total_frames: u64,
        out_rms: f32,
        declick_frames: u64,
    },
    FadeOut {
        start_full_gain: f32,
        start_bass_gain: f32,
        elapsed_frames: u64,
        total_frames: u64,
        style: CrossfadeStyle,
        equal_power: bool,
        lr4_warm: bool,
    },
}

/// Single active audio stream voice owned by the real-time mixer thread.
pub struct Voice {
    pub generation_id: u64,
    pub sample_rate: u32,
    pub pcm_rx: HeapCons<f32>,
    pub eof: Arc<AtomicBool>,
    pub played_frames: u64,
    pub start_offset_frames: u64,
    pub duration_ms: u64,
    pub fade: VoiceFadeState,
    pub pre_delay_frames: u64,
    pub loudness: LoudnessMeter,
    lr4: Lr4Crossover,
    auto_dj_energy: AutoDjEnergy,
    kick_tracker: KickBeatTracker,
    last_frame_kick_onset: bool,
    last_fade_gains: FadeGains,
    last_output: [f32; 2],
    underrun_hold: [f32; 2],
    underrun_active: bool,
    underrun_recovery_elapsed: u32,
    underrun_recovery_total: u32,
}

impl Voice {
    /// Creates a new `Voice` initialized in `VoiceFadeState::Steady`.
    pub fn new(
        generation_id: u64,
        pcm_rx: HeapCons<f32>,
        eof: Arc<AtomicBool>,
        start_offset_frames: u64,
        duration_ms: u64,
    ) -> Self {
        Self {
            generation_id,
            sample_rate: 0,
            pcm_rx,
            eof,
            played_frames: 0,
            start_offset_frames,
            duration_ms,
            fade: VoiceFadeState::Steady,
            pre_delay_frames: 0,
            loudness: LoudnessMeter::new(48_000),
            lr4: Lr4Crossover::default(),
            auto_dj_energy: AutoDjEnergy::default(),
            kick_tracker: KickBeatTracker::default(),
            last_frame_kick_onset: false,
            last_fade_gains: FadeGains {
                full: 1.0,
                bass: 1.0,
            },
            last_output: [0.0; 2],
            underrun_hold: [0.0; 2],
            underrun_active: false,
            underrun_recovery_elapsed: 0,
            underrun_recovery_total: 0,
        }
    }

    /// Tags this voice with the sample rate it was decoded/resampled at.
    pub fn with_sample_rate(mut self, sample_rate: u32) -> Self {
        self.sample_rate = sample_rate;
        self
    }

    /// Peeks up to `800 ms` of buffered stereo PCM from `self.pcm_rx.as_slices()` without
    /// consuming frames, priming `self.loudness` for transition loudness matching.
    pub fn prescan_incoming_loudness(&mut self, sample_rate: u32) {
        let rate = sample_rate.max(1);
        let max_frames = ((u64::from(rate) * 800) / 1000).max(1) as usize;
        let (head, tail) = self.pcm_rx.as_slices();
        let avail_frames = (head.len() + tail.len()) / 2;
        let scan_frames = avail_frames.min(max_frames);
        if scan_frames == 0 {
            return;
        }
        let sample_at = |idx: usize| -> f32 {
            if idx < head.len() {
                head[idx]
            } else {
                tail[idx - head.len()]
            }
        };
        let mut temp = LoudnessMeter::new(rate);
        for f in 0..scan_frames {
            temp.process_frame([sample_at(f * 2), sample_at(f * 2 + 1)]);
        }
        self.loudness.ensure_sample_rate(rate);
        self.loudness.seed_from(&temp);
    }

    /// Peeks buffered stereo PCM in `self.pcm_rx` (post-silence-trim) without consuming frames
    /// and returns the frame offset of the first percussive low-band kick onset, if present.
    pub fn detect_initial_kick_onset(&self, sample_rate: u32) -> Option<u64> {
        let (head, tail) = self.pcm_rx.as_slices();
        let avail_frames = (head.len() + tail.len()) / 2;
        if avail_frames == 0 {
            return None;
        }
        detect_first_kick_onset_in_pcm(
            |idx| {
                if idx < head.len() {
                    head[idx]
                } else {
                    tail[idx - head.len()]
                }
            },
            avail_frames,
            sample_rate,
        )
    }

    /// Scans currently buffered stereo frames in `pcm_rx` and skips leading near-silence
    /// (`< -45 dBFS`) using `2 ms` RMS window hysteresis + backward zero-crossing snap,
    /// advancing `start_offset_frames` by the skipped count.
    /// Returns `(trimmed_frames_this_call, hit_non_silent_or_cap)`.
    pub fn trim_buffered_leading_silence(
        &mut self,
        sample_rate: u32,
        remaining_max_frames: u64,
    ) -> (u64, bool) {
        if remaining_max_frames == 0 {
            return (0, true);
        }
        let eof_reached = self.eof.load(Ordering::Acquire);
        let (head, tail) = self.pcm_rx.as_slices();
        let avail_frames = (head.len() + tail.len()) / 2;
        if avail_frames == 0 {
            return (0, eof_reached);
        }
        let sample_at = |idx: usize| -> f32 {
            if idx < head.len() {
                head[idx]
            } else {
                tail[idx - head.len()]
            }
        };
        let (skip_frames, done) = find_leading_silence_onset(
            sample_at,
            avail_frames,
            sample_rate,
            remaining_max_frames,
            eof_reached,
        );
        if skip_frames > 0 {
            let skipped = self.pcm_rx.skip((skip_frames as usize) * 2);
            let actual_frames = (skipped / 2) as u64;
            self.start_offset_frames += actual_frames;
            return (actual_frames, done);
        }
        (0, done)
    }

    /// Convenience helper that trims up to `max_trim_ms` of leading `< -45 dBFS` frames
    /// from the currently buffered ring buffer and returns total trimmed frames.
    pub fn skip_leading_silence(&mut self, sample_rate: u32, max_trim_ms: u32) -> u64 {
        let max_frames = (u64::from(max_trim_ms) * u64::from(sample_rate.max(1))) / 1000;
        let (trimmed, _) = self.trim_buffered_leading_silence(sample_rate, max_frames);
        trimmed
    }

    /// Returns instantaneous `(full, bass)` envelope gains in `[0.0, 1.0]`.
    #[inline]
    pub fn current_fade_gains(&self) -> FadeGains {
        self.current_fade_gains_with_window(None)
    }

    #[inline]
    fn current_fade_gains_with_window(&self, auto_dj_window: Option<(f32, f32)>) -> FadeGains {
        match self.fade {
            VoiceFadeState::Steady => FadeGains {
                full: 1.0,
                bass: 1.0,
            },
            VoiceFadeState::FadeIn {
                elapsed_frames,
                total_frames,
                style,
            } => {
                if total_frames == 0 {
                    FadeGains {
                        full: 1.0,
                        bass: 1.0,
                    }
                } else {
                    let x = elapsed_frames as f32 / total_frames as f32;
                    style.gains_with_window(x, auto_dj_window)
                }
            }
            VoiceFadeState::ColdStartFadeIn {
                elapsed_frames,
                total_frames,
                started,
            } => {
                if total_frames == 0 {
                    FadeGains {
                        full: 1.0,
                        bass: 1.0,
                    }
                } else if !started {
                    FadeGains {
                        full: 0.0,
                        bass: 0.0,
                    }
                } else {
                    let t = (elapsed_frames as f32 / total_frames as f32).clamp(0.0, 1.0);
                    let g = perceptual_fade_in(t);
                    FadeGains { full: g, bass: g }
                }
            }
            VoiceFadeState::EqualPowerFadeIn {
                elapsed_frames,
                total_frames,
                out_rms,
                declick_frames,
            } => {
                if total_frames == 0 {
                    FadeGains {
                        full: 1.0,
                        bass: 1.0,
                    }
                } else {
                    let t = (elapsed_frames as f32 / total_frames as f32).clamp(0.0, 1.0);
                    let (sin, cos) = (FRAC_PI_2 * t).sin_cos();
                    // Ease in the extra gain needed to replace missing outgoing power
                    // over the first quarter of the overlap.
                    let makeup = perceptual_fade_in(t * 4.0) * cos;
                    let mut g = (sin * sin + (1.0 - out_rms * out_rms) * makeup * makeup).sqrt();
                    if declick_frames > 0 && elapsed_frames < declick_frames {
                        g *= cosine_micro_ramp(elapsed_frames as f32 / declick_frames as f32);
                    }
                    FadeGains { full: g, bass: g }
                }
            }
            VoiceFadeState::FadeOut {
                start_full_gain,
                start_bass_gain,
                elapsed_frames,
                total_frames,
                style,
                equal_power,
                ..
            } => {
                if total_frames == 0 {
                    FadeGains {
                        full: 0.0,
                        bass: 0.0,
                    }
                } else if equal_power {
                    let t = (elapsed_frames as f32 / total_frames as f32).clamp(0.0, 1.0);
                    let c = (FRAC_PI_2 * t).cos().max(0.0);
                    FadeGains {
                        full: start_full_gain * c,
                        bass: start_bass_gain * c,
                    }
                } else {
                    let x = elapsed_frames as f32 / total_frames as f32;
                    let g_in = style.gains_with_window(x, auto_dj_window);
                    FadeGains {
                        full: start_full_gain * (1.0 - g_in.full),
                        bass: start_bass_gain * (1.0 - g_in.bass),
                    }
                }
            }
        }
    }

    /// Returns the instantaneous full/bass envelope gain `[0.0, 1.0]` for this voice.
    #[inline]
    pub fn current_gain(&self) -> f32 {
        let g = self.current_fade_gains();
        g.full.max(g.bass)
    }

    /// Transitions this voice into standard `Smooth` `FadeOut`.
    pub fn begin_fade_out(&mut self, fade_out_frames: u64) {
        self.begin_fade_out_styled(fade_out_frames, CrossfadeStyle::Smooth);
    }

    #[inline]
    fn live_fade_gains(&self) -> FadeGains {
        if matches!(
            self.fade,
            VoiceFadeState::FadeIn {
                style: CrossfadeStyle::AutoDj,
                ..
            } | VoiceFadeState::FadeOut {
                style: CrossfadeStyle::AutoDj,
                ..
            }
        ) {
            self.last_fade_gains
        } else {
            self.current_fade_gains()
        }
    }

    /// Transitions this voice into `FadeOut` with `style`, capturing instantaneous gains
    /// so mid-fade interruptions never produce DC clicks.
    pub fn begin_fade_out_styled(&mut self, fade_out_frames: u64, style: CrossfadeStyle) {
        if self.pre_delay_frames > 0 {
            self.pre_delay_frames = 0;
            self.fade = VoiceFadeState::FadeOut {
                start_full_gain: 0.0,
                start_bass_gain: 0.0,
                elapsed_frames: 0,
                total_frames: 0,
                style: CrossfadeStyle::Smooth,
                equal_power: false,
                lr4_warm: false,
            };
            return;
        }
        let start = self.live_fade_gains();
        if fade_out_frames == 0 || start.full.max(start.bass) <= 1e-6 {
            self.fade = VoiceFadeState::FadeOut {
                start_full_gain: 0.0,
                start_bass_gain: 0.0,
                elapsed_frames: 0,
                total_frames: 0,
                style: CrossfadeStyle::Smooth,
                equal_power: false,
                lr4_warm: false,
            };
            self.last_fade_gains = FadeGains {
                full: 0.0,
                bass: 0.0,
            };
            return;
        }
        let target_frames = match self.fade {
            VoiceFadeState::FadeOut {
                elapsed_frames,
                total_frames,
                ..
            } => total_frames
                .saturating_sub(elapsed_frames)
                .min(fade_out_frames)
                .max(1),
            _ => fade_out_frames,
        };
        let already_lr4 = matches!(
            self.fade,
            VoiceFadeState::FadeIn {
                style: CrossfadeStyle::AutoDj,
                ..
            } | VoiceFadeState::FadeOut {
                style: CrossfadeStyle::AutoDj,
                ..
            }
        ) || matches!(
            self.fade,
            VoiceFadeState::FadeOut {
                start_full_gain,
                start_bass_gain,
                ..
            } if (start_full_gain - start_bass_gain).abs() > 1e-4
        );
        if style == CrossfadeStyle::AutoDj && !already_lr4 {
            self.lr4.reset();
            self.auto_dj_energy.reset();
        }
        self.fade = VoiceFadeState::FadeOut {
            start_full_gain: start.full,
            start_bass_gain: start.bass,
            elapsed_frames: 0,
            total_frames: target_frames,
            style,
            equal_power: false,
            lr4_warm: style == CrossfadeStyle::AutoDj && already_lr4,
        };
    }

    /// Transitions this voice into a synchronized `cos(pi/2 * t)` equal-power fade-out from its
    /// current live gains without resetting any warm LR4 crossover state.
    pub fn begin_equal_power_fade_out(&mut self, fade_out_frames: u64) {
        if self.pre_delay_frames > 0 {
            self.pre_delay_frames = 0;
            self.fade = VoiceFadeState::FadeOut {
                start_full_gain: 0.0,
                start_bass_gain: 0.0,
                elapsed_frames: 0,
                total_frames: 0,
                style: CrossfadeStyle::Smooth,
                equal_power: false,
                lr4_warm: false,
            };
            return;
        }
        let start = self.live_fade_gains();
        if fade_out_frames == 0 || start.full.max(start.bass) <= 1e-6 {
            self.fade = VoiceFadeState::FadeOut {
                start_full_gain: 0.0,
                start_bass_gain: 0.0,
                elapsed_frames: 0,
                total_frames: 0,
                style: CrossfadeStyle::Smooth,
                equal_power: false,
                lr4_warm: false,
            };
            self.last_fade_gains = FadeGains {
                full: 0.0,
                bass: 0.0,
            };
            return;
        }
        self.fade = VoiceFadeState::FadeOut {
            start_full_gain: start.full,
            start_bass_gain: start.bass,
            elapsed_frames: 0,
            total_frames: fade_out_frames,
            style: CrossfadeStyle::Smooth,
            equal_power: true,
            lr4_warm: false,
        };
    }

    /// Configures a compensated equal-power fade-in synchronized to `out_rms` over `fade_in_frames`.
    pub fn begin_equal_power_fade_in(
        &mut self,
        fade_in_frames: u64,
        out_rms: f32,
        declick_frames: u64,
    ) {
        if fade_in_frames == 0 {
            self.fade = VoiceFadeState::Steady;
            self.last_fade_gains = FadeGains {
                full: 1.0,
                bass: 1.0,
            };
        } else {
            self.fade = VoiceFadeState::EqualPowerFadeIn {
                elapsed_frames: 0,
                total_frames: fade_in_frames,
                out_rms: out_rms.clamp(0.0, 1.0),
                declick_frames,
            };
            self.last_fade_gains = FadeGains {
                full: 0.0,
                bass: 0.0,
            };
        }
    }

    /// Configures a double-rounded (`smoothstep(t)^2`) cold-start fade-in armed at `0.0` until real PCM arrives.
    pub fn begin_cold_start_fade_in(&mut self, fade_in_frames: u64) {
        if fade_in_frames == 0 {
            self.fade = VoiceFadeState::Steady;
            self.last_fade_gains = FadeGains {
                full: 1.0,
                bass: 1.0,
            };
        } else {
            self.fade = VoiceFadeState::ColdStartFadeIn {
                elapsed_frames: 0,
                total_frames: fade_in_frames,
                started: false,
            };
            self.last_fade_gains = FadeGains {
                full: 0.0,
                bass: 0.0,
            };
        }
    }

    /// Configures standard `Smooth` `FadeIn` envelope if `fade_in_frames > 0`, otherwise `Steady`.
    pub fn begin_fade_in(&mut self, fade_in_frames: u64) {
        self.begin_fade_in_styled(fade_in_frames, CrossfadeStyle::Smooth);
    }

    /// Configures `FadeIn` envelope with the requested [`CrossfadeStyle`].
    pub fn begin_fade_in_styled(&mut self, fade_in_frames: u64, style: CrossfadeStyle) {
        if fade_in_frames == 0 {
            self.fade = VoiceFadeState::Steady;
            self.last_fade_gains = FadeGains {
                full: 1.0,
                bass: 1.0,
            };
        } else {
            if style == CrossfadeStyle::AutoDj {
                self.lr4.reset();
                self.auto_dj_energy.reset();
            }
            self.fade = VoiceFadeState::FadeIn {
                elapsed_frames: 0,
                total_frames: fade_in_frames,
                style,
            };
            self.last_fade_gains = FadeGains {
                full: 0.0,
                bass: 0.0,
            };
        }
    }

    /// Renders one stereo frame `([L, R], keep_alive)`.
    #[inline]
    fn render_frame(
        &mut self,
        sample_rate: u32,
        lr4_coeffs: &Lr4Coeffs,
        auto_dj_window: Option<(f32, f32)>,
    ) -> ([f32; 2], bool) {
        if let VoiceFadeState::FadeOut {
            elapsed_frames,
            total_frames,
            ..
        } = self.fade
        {
            if total_frames == 0 || elapsed_frames >= total_frames {
                return ([0.0, 0.0], false);
            }
        }

        if self.pre_delay_frames > 0 {
            self.pre_delay_frames -= 1;
            return ([0.0, 0.0], true);
        }

        let rate = sample_rate.max(1);
        let recovery_frames = ((u64::from(rate) * u64::from(UNDERRUN_RECOVERY_MS)) / 1000).max(1) as u32;

        self.last_frame_kick_onset = false;
        if self.pcm_rx.occupied_len() >= 2 {
            let mut pair = [0.0_f32; 2];
            self.pcm_rx.pop_slice(&mut pair);
            self.played_frames += 1;

            self.loudness.ensure_sample_rate(rate);
            self.loudness.process_frame(pair);
            self.last_frame_kick_onset = self.kick_tracker.process_frame(pair, rate);

            if let VoiceFadeState::ColdStartFadeIn { started, .. } = &mut self.fade {
                if !*started && pair[0].abs().max(pair[1].abs()) > COLD_START_SIGNAL_THRESHOLD {
                    *started = true;
                }
            }

            let gains = self.current_fade_gains_with_window(auto_dj_window);
            self.last_fade_gains = gains;

            // Run LR4 230 Hz crossover ONLY during active Auto DJ crossfade windows
            // (strict zero-overhead bypass in Steady, Smooth, and Linear).
            let auto_dj_edge = match self.fade {
                VoiceFadeState::FadeIn {
                    elapsed_frames,
                    total_frames,
                    style: CrossfadeStyle::AutoDj,
                } => Some((total_frames.saturating_sub(elapsed_frames), total_frames)),
                VoiceFadeState::FadeOut {
                    elapsed_frames,
                    total_frames,
                    style: CrossfadeStyle::AutoDj,
                    lr4_warm,
                    ..
                } => Some((
                    if lr4_warm { total_frames } else { elapsed_frames },
                    total_frames,
                )),
                _ => None,
            };
            let split_band_tail = auto_dj_edge.is_none()
                && matches!(
                    self.fade,
                    VoiceFadeState::FadeOut {
                        start_full_gain,
                        start_bass_gain,
                        ..
                    } if (start_full_gain - start_bass_gain).abs() > 1e-4
                );
            let mut out = if let Some((edge_frames, total_frames)) = auto_dj_edge {
                let (lp, hp) = self.lr4.process_frame(pair, lr4_coeffs);
                self.auto_dj_energy.process_frame(lp, pair, rate);
                let wet_l = lp[0] * gains.bass + hp[0] * gains.full;
                let wet_r = lp[1] * gains.bass + hp[1] * gains.full;
                // Smooth 20 ms dry<->wet handoff at FadeOut start and FadeIn completion
                // avoids filter startup transient and all-pass phase step on Steady bypass.
                let ramp = ((u64::from(rate) * u64::from(MICRO_RAMP_MS)) / 1000)
                    .min(total_frames / 4)
                    .max(1);
                if edge_frames < ramp {
                    let w = cosine_micro_ramp(edge_frames as f32 / ramp as f32);
                    let dry_l = pair[0] * gains.full;
                    let dry_r = pair[1] * gains.full;
                    [
                        dry_l * (1.0 - w) + wet_l * w,
                        dry_r * (1.0 - w) + wet_r * w,
                    ]
                } else {
                    [wet_l, wet_r]
                }
            } else if split_band_tail {
                // Keep the already-warm LR4 crossover active when an AutoDj voice transitions into
                // a Smooth stacked fade-out so bass and highs glide to 0 without a band-jump click.
                let (lp, hp) = self.lr4.process_frame(pair, lr4_coeffs);
                [
                    lp[0] * gains.bass + hp[0] * gains.full,
                    lp[1] * gains.bass + hp[1] * gains.full,
                ]
            } else {
                [pair[0] * gains.full, pair[1] * gains.full]
            };

            if self.underrun_active {
                self.underrun_active = false;
                self.underrun_hold = self.last_output;
                self.underrun_recovery_elapsed = 0;
                self.underrun_recovery_total = recovery_frames;
            }
            if self.underrun_recovery_elapsed < self.underrun_recovery_total {
                let rt =
                    self.underrun_recovery_elapsed as f32 / self.underrun_recovery_total as f32;
                let rg = cosine_micro_ramp(rt);
                out[0] = self.underrun_hold[0] * (1.0 - rg) + out[0] * rg;
                out[1] = self.underrun_hold[1] * (1.0 - rg) + out[1] * rg;
                self.underrun_recovery_elapsed += 1;
            }
            self.last_output = out;

            let keep = match &mut self.fade {
                VoiceFadeState::Steady => true,
                VoiceFadeState::FadeIn {
                    elapsed_frames,
                    total_frames,
                    ..
                }
                | VoiceFadeState::EqualPowerFadeIn {
                    elapsed_frames,
                    total_frames,
                    ..
                } => {
                    *elapsed_frames += 1;
                    if *elapsed_frames >= *total_frames {
                        self.fade = VoiceFadeState::Steady;
                        self.last_fade_gains = FadeGains {
                            full: 1.0,
                            bass: 1.0,
                        };
                    }
                    true
                }
                VoiceFadeState::ColdStartFadeIn {
                    elapsed_frames,
                    total_frames,
                    started,
                } => {
                    if *started {
                        *elapsed_frames += 1;
                        if *elapsed_frames >= *total_frames {
                            self.fade = VoiceFadeState::Steady;
                            self.last_fade_gains = FadeGains {
                                full: 1.0,
                                bass: 1.0,
                            };
                        }
                    }
                    true
                }
                VoiceFadeState::FadeOut {
                    elapsed_frames,
                    total_frames,
                    ..
                } => {
                    *elapsed_frames += 1;
                    *elapsed_frames < *total_frames
                }
            };
            return (out, keep);
        }

        if self.eof.load(Ordering::Acquire) {
            // Smooth ~2 ms tail decay when a stream ends mid-waveform so EOF never produces a step click.
            if self.last_output[0].abs().max(self.last_output[1].abs()) > 1e-5 {
                let decay = (-6.9 / (recovery_frames as f32)).exp();
                self.last_output[0] *= decay;
                self.last_output[1] *= decay;
                if self.last_output[0].abs().max(self.last_output[1].abs()) <= 1e-5 {
                    self.last_output = [0.0, 0.0];
                    return ([0.0, 0.0], false);
                }
                return (self.last_output, true);
            }
            return ([0.0, 0.0], false);
        }

        // Non-EOF ringbuf underrun: micro-decay smoothly toward zero instead of hard-stepping,
        // do not advance FadeIn or played_frames, and advance FadeOut so stalled voices drop cleanly.
        self.underrun_active = true;
        let decay = (-6.9 / (recovery_frames as f32)).exp();
        self.last_output[0] *= decay;
        self.last_output[1] *= decay;
        if self.last_output[0].abs() < 1e-6 {
            self.last_output[0] = 0.0;
        }
        if self.last_output[1].abs() < 1e-6 {
            self.last_output[1] = 0.0;
        }

        let keep = match &mut self.fade {
            VoiceFadeState::FadeOut {
                elapsed_frames,
                total_frames,
                ..
            } => {
                *elapsed_frames += 1;
                *elapsed_frames < *total_frames
            }
            VoiceFadeState::Steady
            | VoiceFadeState::FadeIn { .. }
            | VoiceFadeState::ColdStartFadeIn { .. }
            | VoiceFadeState::EqualPowerFadeIn { .. } => true,
        };
        (self.last_output, keep)
    }
}

/// Lock-free commands sent from the control plane to the audio thread mixer.
pub enum MixerCmd {
    AddVoice {
        voice: Box<Voice>,
        fade_in_ms: u32,
    },
    BeginFadeOutOthers {
        keep_generation: u64,
        fade_out_ms: u32,
    },
    CrossfadeTo {
        voice: Box<Voice>,
        crossfade_ms: u32,
    },
    AutoMixTo {
        voice: Box<Voice>,
        crossfade_ms: u32,
        style: CrossfadeStyle,
        loudness_match: bool,
    },
    SetPaused(bool),
    SetInstantPause(bool),
    SetVolume(f32),
    StopAll {
        fade_out_ms: u32,
    },
}

/// Consistent point-in-time snapshot of [`MixerTelemetry`], read via lock-free seqlock.
#[derive(Debug, Clone, Copy, Default)]
pub struct MixerTelemetrySnapshot {
    pub position_ms: u64,
    pub active_generation: u64,
    pub active_voice_count: usize,
    pub is_master_paused: bool,
    pub is_crossfading: bool,
    pub has_pending_crossfade: bool,
    pub active_voice_eof: bool,
    pub active_voice_rms: f32,
    pub level: f32,
    pub active_voice_tail_ms_plus1: u64,
}

/// Atomic telemetry written by the real-time mixer and read by the UI/monitor loop.
#[derive(Debug, Default)]
pub struct MixerTelemetry {
    seq: AtomicU64,
    pub position_ms: AtomicU64,
    pub active_generation: AtomicU64,
    pub active_voice_count: AtomicUsize,
    pub is_master_paused: AtomicBool,
    pub is_crossfading: AtomicBool,
    pub has_pending_crossfade: AtomicBool,
    pub active_voice_eof: AtomicBool,
    pub active_voice_rms_bits: AtomicU32,
    /// Smoothed master RMS level (`0.0..=1.0`) for audio-reactive Kawarp backdrop.
    pub level_bits: AtomicU32,
    /// Decoded audio left in the primary voice once its decoder hit EOF, as `ms + 1`; 0 = still decoding.
    pub active_voice_tail_ms_plus1: AtomicU64,
}

impl MixerTelemetry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Reads all telemetry fields consistently without torn cross-generation state.
    pub fn snapshot(&self) -> MixerTelemetrySnapshot {
        for _ in 0..64 {
            let s1 = self.seq.load(Ordering::Acquire);
            if s1 & 1 != 0 {
                std::hint::spin_loop();
                continue;
            }
            let snap = self.read_raw();
            fence(Ordering::Acquire);
            if self.seq.load(Ordering::Relaxed) == s1 {
                return snap;
            }
        }
        self.read_raw()
    }

    #[inline]
    fn read_raw(&self) -> MixerTelemetrySnapshot {
        MixerTelemetrySnapshot {
            position_ms: self.position_ms.load(Ordering::Relaxed),
            active_generation: self.active_generation.load(Ordering::Relaxed),
            active_voice_count: self.active_voice_count.load(Ordering::Relaxed),
            is_master_paused: self.is_master_paused.load(Ordering::Relaxed),
            is_crossfading: self.is_crossfading.load(Ordering::Relaxed),
            has_pending_crossfade: self.has_pending_crossfade.load(Ordering::Relaxed),
            active_voice_eof: self.active_voice_eof.load(Ordering::Relaxed),
            active_voice_rms: f32::from_bits(self.active_voice_rms_bits.load(Ordering::Relaxed)),
            level: f32::from_bits(self.level_bits.load(Ordering::Relaxed)),
            active_voice_tail_ms_plus1: self.active_voice_tail_ms_plus1.load(Ordering::Relaxed),
        }
    }
}

/// Incoming voice held while Deck A stays at unity gain (either awaiting first PCM frames
/// on Hold-Until-Ready or counting down a `0..=450 ms` Auto DJ kick-onset phase alignment hold).
struct PendingCrossfade {
    voice: Box<Voice>,
    fade_frames: u64,
    style: CrossfadeStyle,
    align_delay_frames: u64,
    align_computed: bool,
}

/// Shared lock-free atomic parameters for the post-mixer master DSP chain and master controls.
pub struct DspParams {
    pub eq: Arc<EqParams>,
    pub loudness: Arc<DynamicLoudnessParams>,
    pub late_night: Arc<LateNightParams>,
    pub limiter_on: Arc<AtomicBool>,
    pub master_volume_bits: Arc<AtomicU32>,
    pub instant_pause: Arc<AtomicBool>,
}

impl Default for DspParams {
    fn default() -> Self {
        Self {
            eq: Arc::default(),
            loudness: Arc::default(),
            late_night: Arc::default(),
            limiter_on: Arc::default(),
            master_volume_bits: Arc::new(AtomicU32::new(1.0_f32.to_bits())),
            instant_pause: Arc::new(AtomicBool::new(false)),
        }
    }
}

impl DspParams {
    pub fn apply_config(&self, cfg: &AudioDspConfig) {
        self.eq.set(cfg.eq_enabled, &cfg.eq_gains, cfg.eq_no_clip);
        self.loudness.set_enabled(cfg.dynamic_loudness);
        self.late_night.set_enabled(cfg.late_night);
        self.limiter_on.store(cfg.peak_limiter, Ordering::Relaxed);
    }

    #[inline]
    pub fn set_master_volume(&self, vol: f32) {
        let clamped = vol.clamp(0.0, 1.0);
        self.master_volume_bits
            .store(clamped.to_bits(), Ordering::Relaxed);
        self.loudness.set_volume(clamped);
    }

    #[inline]
    pub fn master_volume(&self) -> f32 {
        f32::from_bits(self.master_volume_bits.load(Ordering::Relaxed)).clamp(0.0, 1.0)
    }

    #[inline]
    pub fn set_instant_pause(&self, enabled: bool) {
        self.instant_pause.store(enabled, Ordering::Relaxed);
    }

    #[inline]
    pub fn instant_pause(&self) -> bool {
        self.instant_pause.load(Ordering::Relaxed)
    }
}

const MAX_ACTIVE_VOICES: usize = 16;
const RETIRED_VOICE_CAPACITY: usize = 256;

/// Lock-free multi-voice audio mixer executing on the `cpal` callback thread.
pub struct MultiVoiceMixer {
    sample_rate: u32,
    lr4_coeffs: Lr4Coeffs,
    auto_dj: AutoDjAdaptiveState,
    cmd_rx: HeapCons<MixerCmd>,
    telemetry: Arc<MixerTelemetry>,
    // Keep the command's allocation intact until the control thread can free it.
    #[allow(clippy::vec_box)]
    voices: Vec<Box<Voice>>,
    retired_voices: HeapProd<Box<Voice>>,
    retired_consumer: Option<HeapCons<Box<Voice>>>,
    pending_crossfade: Option<PendingCrossfade>,
    dsp: Arc<DspParams>,
    eq: Eq,
    loudness: DynamicLoudness,
    late_night: LateNight,
    limiter: Limiter,
    latest_generation_id: u64,
    last_committed_generation_id: u64,
    pause_gain: f32,
    paused_target: bool,
    instant_pause: bool,
    preroll_silence_frames: u32,
    cold_reopen_armed: bool,
    pause_step: f32,
    resume_step: f32,
    instant_step: f32,
    current_volume: f32,
    target_volume: f32,
    volume_slew_step: f32,
    rms_acc: f32,
    rms_samples: u32,
    rms_smooth: f32,
}

impl MultiVoiceMixer {
    pub fn new(
        sample_rate: u32,
        cmd_rx: HeapCons<MixerCmd>,
        telemetry: Arc<MixerTelemetry>,
        initial_volume: f32,
    ) -> Self {
        Self::new_with_dsp(
            sample_rate,
            cmd_rx,
            telemetry,
            initial_volume,
            Arc::new(DspParams::default()),
        )
    }

    pub fn new_with_dsp(
        sample_rate: u32,
        cmd_rx: HeapCons<MixerCmd>,
        telemetry: Arc<MixerTelemetry>,
        initial_volume: f32,
        dsp: Arc<DspParams>,
    ) -> Self {
        let rate = sample_rate.max(1);
        dsp.set_master_volume(initial_volume);
        let initial_instant_pause = dsp.instant_pause();
        let vol = volume_to_gain(initial_volume);
        // 5 ms full-scale volume slew avoids zipper noise when dragging volume sliders.
        let slew_frames = ((rate as f32) * 0.005).max(1.0);
        let pause_step = Self::ramp_step(rate, PAUSE_FADE_MS.max(PAUSE_FADE_FLOOR_MS));
        let resume_step = Self::ramp_step(rate, RESUME_FADE_MS.max(PAUSE_FADE_FLOOR_MS));
        let instant_step = Self::ramp_step(rate, INSTANT_FADE_MS.max(1));
        let eq = Eq::new(Arc::clone(&dsp.eq), rate, 2);
        let loudness = DynamicLoudness::new(Arc::clone(&dsp.loudness), rate);
        let late_night = LateNight::new(Arc::clone(&dsp.late_night), rate);
        let limiter = Limiter::new(Arc::clone(&dsp.limiter_on), rate, 2);
        let (retired_voices, retired_consumer) = HeapRb::new(RETIRED_VOICE_CAPACITY).split();
        Self {
            sample_rate: rate,
            lr4_coeffs: Lr4Coeffs::new(rate, f64::from(AUTO_DJ_CROSSOVER_HZ)),
            auto_dj: AutoDjAdaptiveState::new(rate),
            cmd_rx,
            telemetry,
            voices: Vec::with_capacity(MAX_ACTIVE_VOICES),
            retired_voices,
            retired_consumer: Some(retired_consumer),
            pending_crossfade: None,
            dsp,
            eq,
            loudness,
            late_night,
            limiter,
            latest_generation_id: 0,
            last_committed_generation_id: 0,
            pause_gain: 1.0,
            paused_target: false,
            instant_pause: initial_instant_pause,
            preroll_silence_frames: 0,
            cold_reopen_armed: false,
            pause_step,
            resume_step,
            instant_step,
            current_volume: vol,
            target_volume: vol,
            volume_slew_step: 1.0 / slew_frames,
            rms_acc: 0.0,
            rms_samples: 0,
            rms_smooth: 0.0,
        }
    }

    #[inline]
    fn ramp_step(rate: u32, duration_ms: u32) -> f32 {
        let frames = ((u64::from(rate) * u64::from(duration_ms)) / 1000).max(1) as f32;
        1.0 / frames
    }

    /// Returns the mixer's internal processing sample rate in Hz.
    #[inline]
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Returns the number of active voices currently held by the mixer.
    #[inline]
    pub fn active_voice_count(&self) -> usize {
        self.voices.len()
    }

    pub fn prepare_sample_rate(&self, rate: u32) {
        self.dsp.eq.prepare_rate(rate);
    }

    /// Reconfigures the mixer's internal sample rate and rate-dependent DSP constants.
    pub fn reconfigure_sample_rate(&mut self, new_rate: u32) {
        let rate = new_rate.max(1);
        if self.sample_rate == rate {
            return;
        }
        let slew_frames = ((rate as f32) * 0.005).max(1.0);
        self.sample_rate = rate;
        self.lr4_coeffs = Lr4Coeffs::new(rate, f64::from(AUTO_DJ_CROSSOVER_HZ));
        self.auto_dj = AutoDjAdaptiveState::new(rate);
        self.pause_step = Self::ramp_step(rate, PAUSE_FADE_MS.max(PAUSE_FADE_FLOOR_MS));
        self.resume_step = Self::ramp_step(rate, RESUME_FADE_MS.max(PAUSE_FADE_FLOOR_MS));
        self.instant_step = Self::ramp_step(rate, INSTANT_FADE_MS.max(1));
        self.volume_slew_step = 1.0 / slew_frames;
        self.eq.reconfigure_sample_rate(rate);
        self.loudness.reconfigure_sample_rate(rate);
        self.late_night.reconfigure_sample_rate(rate);
        self.limiter.reconfigure_sample_rate(rate);
        if self.preroll_silence_frames > 0 {
            self.preroll_silence_frames = self.ms_to_frames(PREROLL_SILENCE_MS) as u32;
        }
    }

    /// Immediately pauses at zero gain and clears lookahead delay so switching away from
    /// a lost output device never leaks audio onto a fallback endpoint.
    pub fn pause_immediately(&mut self) {
        self.paused_target = true;
        self.pause_gain = 0.0;
        self.preroll_silence_frames = 0;
        self.cold_reopen_armed = false;
        self.retain_voices(|v| !matches!(v.fade, VoiceFadeState::FadeOut { .. }));
        self.promote_pending_while_paused();
        self.eq.reset_state();
        self.loudness.reset_state();
        self.late_night.reset_state();
        self.limiter.reset();
        self.rms_acc = 0.0;
        self.rms_samples = 0;
        self.rms_smooth = 0.0;
        self.telemetry
            .level_bits
            .store(0.0_f32.to_bits(), Ordering::Relaxed);
        self.telemetry
            .is_master_paused
            .store(true, Ordering::Relaxed);
    }

    #[inline]
    fn push_rms_frame(&mut self, l: f32, r: f32) {
        self.rms_acc += l * l + r * r;
        self.rms_samples += 2;
        if self.rms_samples >= 2048 {
            let rms = (self.rms_acc / self.rms_samples as f32).sqrt();
            // Asymmetric VU smoothing: 0.6 attack, 0.08 release (matching ytm-rs Meter).
            let k = if rms > self.rms_smooth { 0.6 } else { 0.08 };
            self.rms_smooth += (rms - self.rms_smooth) * k;
            if rms == 0.0 && self.rms_smooth < 1e-4 {
                self.rms_smooth = 0.0;
            }
            self.telemetry
                .level_bits
                .store(self.rms_smooth.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
            self.rms_acc = 0.0;
            self.rms_samples = 0;
        }
    }

    #[inline]
    fn ms_to_frames(&self, ms: u32) -> u64 {
        (u64::from(ms) * u64::from(self.sample_rate)) / 1000
    }

    #[inline]
    fn is_fully_paused(&self) -> bool {
        self.paused_target && self.pause_gain <= 0.0
    }

    /// Returns `true` when every active voice currently outputs exact `0.0` (either empty or
    /// unstarted `ColdStartFadeIn` / zeroed `FadeOut`) so snapping `pause_gain = 1.0` on unpause
    /// avoids double-stacking `RESUME_FADE_MS` on top of `COLD_START_FADE_MS` with zero step.
    #[inline]
    fn can_snap_pause_gain_for_cold_start(&self) -> bool {
        self.pending_crossfade.is_none()
            && self.voices.iter().all(|v| match v.fade {
                VoiceFadeState::ColdStartFadeIn {
                    elapsed_frames: 0, ..
                } => true,
                VoiceFadeState::FadeOut {
                    total_frames: 0, ..
                } => true,
                VoiceFadeState::FadeOut {
                    start_full_gain,
                    start_bass_gain,
                    ..
                } => start_full_gain.max(start_bass_gain) <= 1e-6,
                _ => false,
            })
    }

    pub fn take_retired_consumer(&mut self) -> HeapCons<Box<Voice>> {
        self.retired_consumer
            .take()
            .expect("retirement consumer already taken")
    }

    fn retire_voice(&mut self, voice: Box<Voice>) {
        // Command admission reserves one retirement slot per owned voice.
        let result = self.retired_voices.try_push(voice);
        debug_assert!(
            result.is_ok(),
            "voice retirement exceeded its reserved slots"
        );
    }

    fn cancel_pending(&mut self) {
        if let Some(pending) = self.pending_crossfade.take() {
            self.retire_voice(pending.voice);
        }
    }

    fn retain_voices(&mut self, mut keep: impl FnMut(&Voice) -> bool) {
        let mut index = 0;
        while index < self.voices.len() {
            if keep(&self.voices[index]) {
                index += 1;
            } else {
                let retired = self.voices.remove(index);
                self.retire_voice(retired);
            }
        }
    }

    fn push_voice(&mut self, voice: Box<Voice>) {
        if self.voices.len() == MAX_ACTIVE_VOICES {
            let index = self
                .voices
                .iter()
                .enumerate()
                .min_by_key(|(_, v)| {
                    (
                        !matches!(v.fade, VoiceFadeState::FadeOut { .. }),
                        v.generation_id,
                    )
                })
                .map_or(0, |(index, _)| index);
            let retired = self.voices.remove(index);
            self.retire_voice(retired);
        }
        self.last_committed_generation_id =
            self.last_committed_generation_id.max(voice.generation_id);
        self.voices.push(voice);
    }

    /// Arms a perceptual cold-start fade-in and silent DAC wake-up pre-roll when reopening a
    /// closed output stream, settling EQ off-callback and resetting DSP delay states to `0.0`.
    pub fn arm_cold_start_fade(&mut self) {
        self.retain_voices(|v| !matches!(v.fade, VoiceFadeState::FadeOut { .. }));
        self.promote_pending_while_paused();
        let cold_frames = self.ms_to_frames(COLD_START_FADE_MS).max(1);
        for v in &mut self.voices {
            if !matches!(v.fade, VoiceFadeState::FadeOut { .. }) {
                v.begin_cold_start_fade_in(cold_frames);
            }
        }
        self.eq.snap_to_latest();
        self.loudness.reset_state();
        self.late_night.reset_state();
        self.limiter.reset();
        self.preroll_silence_frames = self.ms_to_frames(PREROLL_SILENCE_MS) as u32;
        self.cold_reopen_armed = true;
    }

    fn promote_pending_while_paused(&mut self) {
        let Some(mut pending) = self.pending_crossfade.take() else {
            return;
        };
        if pending.voice.generation_id < self.latest_generation_id {
            self.retire_voice(pending.voice);
            return;
        }
        self.retain_voices(|v| v.generation_id == pending.voice.generation_id);
        let cold_start = self.ms_to_frames(COLD_START_FADE_MS).max(1);
        pending.voice.begin_cold_start_fade_in(cold_start);
        self.push_voice(pending.voice);
    }

    fn has_audible_outgoing_for(&self, incoming_gen: u64) -> bool {
        !self.is_fully_paused()
            && self.voices.iter().any(|v| {
                v.generation_id != incoming_gen
                    && v.pre_delay_frames == 0
                    && v.current_gain() > 1e-6
                    && (v.pcm_rx.occupied_len() >= 2
                        || (!v.eof.load(Ordering::Relaxed) && !v.underrun_active))
            })
    }

    /// Computes `(align_delay_frames, predicted_midpoint_swap_x)` for an incoming Auto DJ voice
    /// by aligning its first percussive kick onset with the primary outgoing voice's beat grid.
    fn compute_auto_dj_align_delay(
        &self,
        incoming: &Voice,
        fade_frames: u64,
    ) -> (u64, Option<f32>) {
        let Some(outgoing) = self
            .voices
            .iter()
            .filter(|v| {
                v.generation_id != incoming.generation_id
                    && !matches!(v.fade, VoiceFadeState::FadeOut { .. })
                    && v.pre_delay_frames == 0
                    && v.current_gain() > 1e-4
            })
            .max_by_key(|v| v.generation_id)
        else {
            return (0, None);
        };

        let Some((next_a, period)) = outgoing.kick_tracker.frames_until_next_beat() else {
            return (0, None);
        };
        let Some(first_b) = incoming.detect_initial_kick_onset(self.sample_rate) else {
            return (0, None);
        };

        let max_align = self.ms_to_frames(AUTO_DJ_MAX_ALIGN_DELAY_MS);
        let mut delay = compute_kick_alignment_delay_frames(next_a, period, first_b, max_align);

        // Never risk running Deck A dry during alignment hold if it is already near EOF.
        if delay > 0 && outgoing.eof.load(Ordering::Relaxed) {
            let remaining_a = (outgoing.pcm_rx.occupied_len() / 2) as u64;
            if remaining_a <= delay + self.ms_to_frames(200) {
                delay = 0;
            }
        }

        // Compute the beat-grid kick closest to the midpoint of `fade_frames` for bass-swap centering.
        let beat_center_x = if fade_frames > 0 && period > 0 {
            let first_kick_in_fade = (next_a + period - (delay % period)) % period;
            let target_mid = fade_frames / 2;
            let k = target_mid.saturating_sub(first_kick_in_fade) / period;
            let cand1 = first_kick_in_fade + k * period;
            let cand2 = cand1 + period;
            let best = if cand1.abs_diff(target_mid) <= cand2.abs_diff(target_mid) {
                cand1
            } else {
                cand2
            };
            Some((best as f32 / fade_frames as f32).clamp(0.38, 0.62))
        } else {
            None
        };

        (delay, beat_center_x)
    }

    fn has_active_crossfade_for(&self, incoming_gen: u64) -> bool {
        let mut audible_outgoing = 0usize;
        let mut any_fading = false;
        for v in &self.voices {
            if v.generation_id == incoming_gen
                || v.pre_delay_frames > 0
                || v.current_gain() <= 1e-6
                || (v.pcm_rx.occupied_len() < 2
                    && (v.eof.load(Ordering::Relaxed) || v.underrun_active))
            {
                continue;
            }
            audible_outgoing += 1;
            if !matches!(v.fade, VoiceFadeState::Steady) {
                any_fading = true;
            }
        }
        audible_outgoing > 1 || any_fading
    }

    fn commit_stacked_equal_power(&mut self, mut voice: Box<Voice>, fade_frames: u64) {
        let rapid_cap_frames = self
            .ms_to_frames(RAPID_SKIP_CROSSFADE_MS)
            .max(self.ms_to_frames(MICRO_RAMP_MS))
            .max(1);
        let stacked_frames = fade_frames.min(rapid_cap_frames).max(1);
        let declick_frames = self
            .ms_to_frames(STACKED_DECLICK_MS)
            .min(stacked_frames / 4)
            .max(1);

        let mut out_energy_sq = 0.0_f32;
        for v in &self.voices {
            if v.generation_id != voice.generation_id
                && v.pre_delay_frames == 0
                && (v.pcm_rx.occupied_len() >= 2 || !v.eof.load(Ordering::Relaxed))
            {
                let g = v.live_fade_gains();
                out_energy_sq += 0.5 * (g.full * g.full + g.bass * g.bass);
            }
        }
        let out_rms = out_energy_sq.sqrt().clamp(0.0, 1.0);

        for v in &mut self.voices {
            if v.generation_id != voice.generation_id {
                v.begin_equal_power_fade_out(stacked_frames);
            }
        }
        voice.begin_equal_power_fade_in(stacked_frames, out_rms, declick_frames);
        self.push_voice(voice);
    }

    fn commit_auto_mix(
        &mut self,
        mut voice: Box<Voice>,
        fade_frames: u64,
        style: CrossfadeStyle,
        beat_center_x: Option<f32>,
    ) {
        let rapid_cap_frames = self
            .ms_to_frames(RAPID_SKIP_CROSSFADE_MS)
            .max(self.ms_to_frames(MICRO_RAMP_MS))
            .max(1);
        if self.has_active_crossfade_for(voice.generation_id)
            && style != CrossfadeStyle::AutoDj
            && fade_frames <= rapid_cap_frames
        {
            self.commit_stacked_equal_power(voice, fade_frames);
            return;
        }
        if style == CrossfadeStyle::AutoDj {
            self.auto_dj.reset();
            self.auto_dj.seed_beat_swap_center(beat_center_x);
        }
        for v in &mut self.voices {
            if v.generation_id != voice.generation_id {
                v.begin_fade_out_styled(fade_frames, style);
            }
        }
        voice.begin_fade_in_styled(fade_frames, style);
        self.push_voice(voice);
    }

    fn step_pending_crossfade(&mut self) {
        let Some(mut pending) = self.pending_crossfade.take() else {
            return;
        };
        if pending.voice.generation_id < self.latest_generation_id {
            self.retire_voice(pending.voice);
            return;
        }
        if !self.has_audible_outgoing_for(pending.voice.generation_id) {
            // Deck A finished or went silent; start incoming with smooth cold-start fade-in.
            for v in &mut self.voices {
                if v.generation_id != pending.voice.generation_id {
                    v.begin_fade_out(0);
                }
            }
            let cold_start = self.ms_to_frames(COLD_START_FADE_MS).max(1);
            pending.voice.begin_cold_start_fade_in(cold_start);
            self.push_voice(pending.voice);
            if self.cold_reopen_armed
                || (!self.paused_target && self.can_snap_pause_gain_for_cold_start())
            {
                self.pause_gain = 1.0;
                self.cold_reopen_armed = false;
            }
            return;
        }

        let has_buffered_pcm = pending.voice.pcm_rx.occupied_len() >= 2;
        let is_eof = pending.voice.eof.load(Ordering::Acquire);
        if !has_buffered_pcm && !is_eof {
            // Hold-Until-Ready: keep Deck A at 100% unity gain until Deck B produces PCM.
            self.pending_crossfade = Some(pending);
            return;
        }
        if !has_buffered_pcm && is_eof {
            // Producer ended with 0 PCM; commit without alignment hold so telemetry advances cleanly.
            self.commit_auto_mix(
                pending.voice,
                pending.fade_frames,
                CrossfadeStyle::Smooth,
                None,
            );
            return;
        }

        if !pending.align_computed {
            pending.align_computed = true;
            if pending.style == CrossfadeStyle::AutoDj
                && pending.fade_frames > self.ms_to_frames(MICRO_RAMP_MS)
            {
                let (delay, beat_center_x) =
                    self.compute_auto_dj_align_delay(&pending.voice, pending.fade_frames);
                if delay > 0 {
                    pending.align_delay_frames = delay;
                    self.pending_crossfade = Some(pending);
                    return;
                }
                self.commit_auto_mix(
                    pending.voice,
                    pending.fade_frames,
                    pending.style,
                    beat_center_x,
                );
                return;
            }
        }

        if pending.align_delay_frames > 0 {
            pending.align_delay_frames -= 1;
            self.pending_crossfade = Some(pending);
            return;
        }

        let beat_center_x = if pending.style == CrossfadeStyle::AutoDj
            && pending.fade_frames > self.ms_to_frames(MICRO_RAMP_MS)
        {
            self.compute_auto_dj_align_delay(&pending.voice, pending.fade_frames)
                .1
        } else {
            None
        };
        self.commit_auto_mix(
            pending.voice,
            pending.fade_frames,
            pending.style,
            beat_center_x,
        );
    }

    pub fn drain_commands(&mut self) {
        self.target_volume = volume_to_gain(self.dsp.master_volume());
        self.instant_pause = self.dsp.instant_pause();
        // Leave enough space to retire every live voice, even if the host is stalled.
        while self.retired_voices.vacant_len()
            > self.voices.len() + usize::from(self.pending_crossfade.is_some())
        {
            let Some(cmd) = self.cmd_rx.try_pop() else {
                break;
            };
            match cmd {
                MixerCmd::AddVoice {
                    mut voice,
                    fade_in_ms,
                } => {
                    if voice.generation_id < self.latest_generation_id {
                        self.retire_voice(voice);
                        continue;
                    }
                    self.cancel_pending();
                    self.latest_generation_id = self.latest_generation_id.max(voice.generation_id);
                    if voice.sample_rate > 0 && voice.sample_rate != self.sample_rate {
                        self.retain_voices(|_| false);
                        self.reconfigure_sample_rate(voice.sample_rate);
                    }
                    let fade_frames = self.ms_to_frames(fade_in_ms);
                    voice.begin_fade_in(fade_frames);
                    self.push_voice(voice);
                }
                MixerCmd::BeginFadeOutOthers {
                    keep_generation,
                    fade_out_ms,
                } => {
                    self.latest_generation_id = self.latest_generation_id.max(keep_generation);
                    if self
                        .pending_crossfade
                        .as_ref()
                        .is_some_and(|p| p.voice.generation_id != keep_generation)
                    {
                        self.cancel_pending();
                    }
                    let fade_frames = self.ms_to_frames(fade_out_ms);
                    for v in &mut self.voices {
                        if v.generation_id != keep_generation {
                            v.begin_fade_out(fade_frames);
                        }
                    }
                }
                MixerCmd::CrossfadeTo {
                    mut voice,
                    crossfade_ms,
                } => {
                    if voice.generation_id < self.latest_generation_id {
                        self.retire_voice(voice);
                        continue;
                    }
                    self.cancel_pending();
                    self.latest_generation_id = self.latest_generation_id.max(voice.generation_id);

                    let rate_mismatch =
                        voice.sample_rate > 0 && voice.sample_rate != self.sample_rate;
                    if rate_mismatch {
                        self.retain_voices(|_| false);
                        self.reconfigure_sample_rate(voice.sample_rate);
                    }

                    if self.is_fully_paused() {
                        for v in &mut self.voices {
                            if v.generation_id != voice.generation_id {
                                v.begin_fade_out(0);
                            }
                        }
                        let cold_start_frames = self.ms_to_frames(COLD_START_FADE_MS).max(1);
                        voice.begin_cold_start_fade_in(cold_start_frames);
                        self.push_voice(voice);
                    } else if self.has_audible_outgoing_for(voice.generation_id) {
                        let clamped_ms = crossfade_ms.clamp(MICRO_RAMP_MS, MAX_CROSSFADE_MS);
                        let fade_frames = self.ms_to_frames(clamped_ms).max(1);
                        let has_pcm = voice.pcm_rx.occupied_len() >= 2
                            || voice.eof.load(Ordering::Acquire);
                        if !has_pcm {
                            self.pending_crossfade = Some(PendingCrossfade {
                                voice,
                                fade_frames,
                                style: CrossfadeStyle::Smooth,
                                align_delay_frames: 0,
                                align_computed: false,
                            });
                        } else {
                            self.commit_auto_mix(voice, fade_frames, CrossfadeStyle::Smooth, None);
                        }
                    } else {
                        for v in &mut self.voices {
                            if v.generation_id != voice.generation_id {
                                v.begin_fade_out(0);
                            }
                        }
                        let cold_start_frames = self.ms_to_frames(COLD_START_FADE_MS).max(1);
                        voice.begin_cold_start_fade_in(cold_start_frames);
                        self.push_voice(voice);
                        if self.cold_reopen_armed
                            || (!self.paused_target && self.can_snap_pause_gain_for_cold_start())
                        {
                            self.pause_gain = 1.0;
                            self.cold_reopen_armed = false;
                        }
                    }
                }
                MixerCmd::AutoMixTo {
                    mut voice,
                    crossfade_ms,
                    style,
                    loudness_match: _,
                } => {
                    if voice.generation_id < self.latest_generation_id {
                        self.retire_voice(voice);
                        continue;
                    }
                    self.cancel_pending();
                    self.latest_generation_id = self.latest_generation_id.max(voice.generation_id);

                    let rate_mismatch =
                        voice.sample_rate > 0 && voice.sample_rate != self.sample_rate;
                    if rate_mismatch {
                        self.retain_voices(|_| false);
                        self.reconfigure_sample_rate(voice.sample_rate);
                    }

                    if self.is_fully_paused() {
                        for v in &mut self.voices {
                            if v.generation_id != voice.generation_id {
                                v.begin_fade_out(0);
                            }
                        }
                        let cold_start_frames = self.ms_to_frames(COLD_START_FADE_MS).max(1);
                        voice.begin_cold_start_fade_in(cold_start_frames);
                        self.push_voice(voice);
                    } else if self.has_audible_outgoing_for(voice.generation_id) {
                        let clamped_ms = crossfade_ms.clamp(MICRO_RAMP_MS, MAX_CROSSFADE_MS);
                        let fade_frames = self.ms_to_frames(clamped_ms).max(1);
                        let has_buffered_pcm = voice.pcm_rx.occupied_len() >= 2;
                        let is_eof = voice.eof.load(Ordering::Acquire);
                        if !has_buffered_pcm && !is_eof {
                            // Hold-Until-Ready: keep Deck A at unity gain until Deck B has PCM.
                            self.pending_crossfade = Some(PendingCrossfade {
                                voice,
                                fade_frames,
                                style,
                                align_delay_frames: 0,
                                align_computed: false,
                            });
                        } else if !has_buffered_pcm && is_eof {
                            self.commit_auto_mix(voice, fade_frames, CrossfadeStyle::Smooth, None);
                        } else if style == CrossfadeStyle::AutoDj && clamped_ms > MICRO_RAMP_MS {
                            let (align_delay, beat_center_x) =
                                self.compute_auto_dj_align_delay(&voice, fade_frames);
                            if align_delay > 0 {
                                self.pending_crossfade = Some(PendingCrossfade {
                                    voice,
                                    fade_frames,
                                    style,
                                    align_delay_frames: align_delay,
                                    align_computed: true,
                                });
                            } else {
                                self.commit_auto_mix(voice, fade_frames, style, beat_center_x);
                            }
                        } else {
                            self.commit_auto_mix(voice, fade_frames, style, None);
                        }
                    } else {
                        for v in &mut self.voices {
                            if v.generation_id != voice.generation_id {
                                v.begin_fade_out(0);
                            }
                        }
                        let cold_start_frames = self.ms_to_frames(COLD_START_FADE_MS).max(1);
                        voice.begin_cold_start_fade_in(cold_start_frames);
                        self.push_voice(voice);
                        if self.cold_reopen_armed
                            || (!self.paused_target && self.can_snap_pause_gain_for_cold_start())
                        {
                            self.pause_gain = 1.0;
                            self.cold_reopen_armed = false;
                        }
                    }
                }
                MixerCmd::SetPaused(paused) => {
                    self.paused_target = paused;
                    if paused {
                        self.cold_reopen_armed = false;
                        self.preroll_silence_frames = 0;
                    } else if self.cold_reopen_armed || self.can_snap_pause_gain_for_cold_start() {
                        self.pause_gain = 1.0;
                        self.cold_reopen_armed = false;
                    }
                }
                MixerCmd::SetInstantPause(instant) => {
                    self.dsp.set_instant_pause(instant);
                    self.instant_pause = instant;
                }
                MixerCmd::SetVolume(vol) => {
                    self.dsp.set_master_volume(vol);
                    self.target_volume = volume_to_gain(vol);
                }
                MixerCmd::StopAll { fade_out_ms } => {
                    self.cancel_pending();
                    let fade_frames = self.ms_to_frames(fade_out_ms);
                    for v in &mut self.voices {
                        v.begin_fade_out(fade_frames);
                    }
                }
            }
        }
    }

    /// Renders stereo on a non-real-time caller and reclaims voices locally if
    /// a separate control thread has not taken the retirement consumer.
    pub fn process(&mut self, out: &mut [f32]) {
        self.drain_commands();
        self.process_block(out);
        if let Some(retired) = &mut self.retired_consumer {
            while retired.try_pop().is_some() {}
        }
    }

    /// Renders a block at the rate established by the callback's command drain.
    pub fn process_block(&mut self, out: &mut [f32]) {
        for frame in out.as_chunks_mut::<2>().0 {
            if (self.current_volume - self.target_volume).abs() <= self.volume_slew_step {
                self.current_volume = self.target_volume;
            } else if self.current_volume < self.target_volume {
                self.current_volume += self.volume_slew_step;
            } else {
                self.current_volume -= self.volume_slew_step;
            }

            if self.paused_target && self.pause_gain <= 0.0 {
                // While fully paused (0.0 master gain), drop any fading-out voices immediately
                // and promote any pending voice so skipping/seeking into pause never strands it.
                self.retain_voices(|v| !matches!(v.fade, VoiceFadeState::FadeOut { .. }));
                self.promote_pending_while_paused();
                self.push_rms_frame(0.0, 0.0);
                let eq_out = [self.eq.process(0.0, 0), self.eq.process(0.0, 1)];
                let loud_out = self.loudness.process_stereo(eq_out);
                let ln_out = self.late_night.process_stereo(loud_out);
                frame[0] = self.limiter.process(ln_out[0], 0);
                frame[1] = self.limiter.process(ln_out[1], 1);
                continue;
            }

            if self.preroll_silence_frames > 0 && !self.paused_target {
                self.preroll_silence_frames -= 1;
                self.push_rms_frame(0.0, 0.0);
                frame[0] = 0.0;
                frame[1] = 0.0;
                continue;
            }

            let pause_scale = if self.instant_pause {
                smoothstep(self.pause_gain)
            } else {
                perceptual_fade_in(self.pause_gain)
            };
            let step = if self.instant_pause {
                self.instant_step
            } else if self.paused_target {
                self.pause_step
            } else {
                self.resume_step
            };
            if self.paused_target {
                self.pause_gain = (self.pause_gain - step).max(0.0);
            } else if self.pause_gain < 1.0 {
                self.pause_gain = (self.pause_gain + step).min(1.0);
            }

            if self.pending_crossfade.is_some() {
                self.step_pending_crossfade();
            }

            let mut sum_l = 0.0_f32;
            let mut sum_r = 0.0_f32;
            let active_before = self.voices.len();

            let auto_dj_window = if active_before >= 2 {
                let mut out_idx = None;
                let mut in_idx = None;
                let mut in_progress = 0.0_f32;
                for (i, v) in self.voices.iter().enumerate() {
                    match v.fade {
                        VoiceFadeState::FadeOut {
                            style: CrossfadeStyle::AutoDj,
                            ..
                        } => out_idx = Some(i),
                        VoiceFadeState::FadeIn {
                            elapsed_frames,
                            total_frames,
                            style: CrossfadeStyle::AutoDj,
                        } => {
                            in_idx = Some(i);
                            if total_frames > 0 {
                                in_progress = elapsed_frames as f32 / total_frames as f32;
                            }
                        }
                        _ => {}
                    }
                }
                out_idx
                    .zip(in_idx)
                    .map(|(oi, ii)| {
                        if self.voices[oi].last_frame_kick_onset
                            || self.voices[ii].last_frame_kick_onset
                        {
                            self.auto_dj.notify_midpoint_kick(in_progress);
                        }
                        self.auto_dj.step(
                            self.voices[oi].auto_dj_energy.low_rms(),
                            self.voices[oi].auto_dj_energy.full_rms(),
                            self.voices[ii].auto_dj_energy.low_rms(),
                            self.voices[ii].auto_dj_energy.full_rms(),
                        )
                    })
                    .or_else(|| (out_idx.is_some() || in_idx.is_some()).then(|| self.auto_dj.current_window()))
            } else if self.voices.iter().any(|v| {
                matches!(
                    v.fade,
                    VoiceFadeState::FadeIn {
                        style: CrossfadeStyle::AutoDj,
                        ..
                    } | VoiceFadeState::FadeOut {
                        style: CrossfadeStyle::AutoDj,
                        ..
                    }
                )
            }) {
                // Keep the adapted bass-swap window if the partner voice hits EOF early.
                Some(self.auto_dj.current_window())
            } else {
                None
            };

            let mut idx = 0;
            while idx < self.voices.len() {
                let (sample, keep) =
                    self.voices[idx].render_frame(self.sample_rate, &self.lr4_coeffs, auto_dj_window);
                sum_l += sample[0];
                sum_r += sample[1];
                if keep {
                    idx += 1;
                } else {
                    let retired = self.voices.swap_remove(idx);
                    self.retire_voice(retired);
                }
            }

            self.push_rms_frame(sum_l * pause_scale, sum_r * pause_scale);
            let gain = pause_scale * self.current_volume;
            // Master post-mixer DSP chain: Mixer -> Eq -> DynamicLoudness -> LateNight -> Limiter.
            let eq_out = [
                self.eq.process(sum_l * gain, 0),
                self.eq.process(sum_r * gain, 1),
            ];
            let loud_out = self.loudness.process_stereo(eq_out);
            let ln_out = self.late_night.process_stereo(loud_out);
            if active_before > 1
                || gain > 1.0
                || self.eq.is_boosting()
                || self.loudness.is_boosting()
            {
                self.limiter.boost();
            }
            frame[0] = self.limiter.process(ln_out[0], 0);
            frame[1] = self.limiter.process(ln_out[1], 1);
        }

        if self.voices.is_empty() && self.pending_crossfade.is_some() {
            if self.is_fully_paused() {
                self.promote_pending_while_paused();
            } else {
                self.step_pending_crossfade();
            }
        }

        self.publish_telemetry();
    }

    fn publish_telemetry(&self) {
        let s = self.telemetry.seq.load(Ordering::Relaxed);
        self.telemetry
            .seq
            .store(s.wrapping_add(1), Ordering::Relaxed);
        fence(Ordering::Release);

        let count = self.voices.len();
        let has_pending = self.pending_crossfade.is_some();
        self.telemetry
            .active_voice_count
            .store(count, Ordering::Relaxed);
        self.telemetry
            .is_master_paused
            .store(self.paused_target, Ordering::Relaxed);
        self.telemetry
            .is_crossfading
            .store(count > 1, Ordering::Relaxed);
        self.telemetry
            .has_pending_crossfade
            .store(has_pending, Ordering::Relaxed);

        if let Some(primary) = self.voices.iter().max_by_key(|v| {
            let not_fading_out = u8::from(!matches!(v.fade, VoiceFadeState::FadeOut { .. }));
            (not_fading_out, v.generation_id)
        }) {
            let total_frames = primary.start_offset_frames + primary.played_frames;
            let pos_ms = (total_frames * 1000) / u64::from(self.sample_rate);
            self.telemetry.position_ms.store(pos_ms, Ordering::Relaxed);
            self.telemetry
                .active_generation
                .store(primary.generation_id, Ordering::Relaxed);
            let drained_eof =
                primary.eof.load(Ordering::Relaxed) && primary.pcm_rx.occupied_len() < 2;
            self.telemetry
                .active_voice_eof
                .store(drained_eof, Ordering::Relaxed);
            let tail = if primary.eof.load(Ordering::Relaxed) {
                (primary.pcm_rx.occupied_len() as u64 / 2) * 1000 / u64::from(self.sample_rate) + 1
            } else {
                0
            };
            self.telemetry
                .active_voice_tail_ms_plus1
                .store(tail, Ordering::Relaxed);
            self.telemetry
                .active_voice_rms_bits
                .store(primary.loudness.unweighted_rms().to_bits(), Ordering::Relaxed);
        } else {
            if !has_pending && self.last_committed_generation_id > 0 {
                self.telemetry
                    .active_generation
                    .store(self.last_committed_generation_id, Ordering::Relaxed);
            }
            self.telemetry
                .active_voice_eof
                .store(!has_pending, Ordering::Relaxed);
            self.telemetry
                .active_voice_tail_ms_plus1
                .store(0, Ordering::Relaxed);
            self.telemetry
                .active_voice_rms_bits
                .store(0.0_f32.to_bits(), Ordering::Relaxed);
        }

        fence(Ordering::Release);
        self.telemetry
            .seq
            .store(s.wrapping_add(2), Ordering::Release);
    }
}

/// Perceptual cubic volume curve (`ytm-rs` parity): UI slider stays linear, gain is `v³`.
pub fn volume_to_gain(v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    if v <= 0.005 { 0.0 } else { v.powi(3) }
}

#[cfg(test)]
mod tests {
    #[test]
    fn volume_curve_is_perceptual_cubic() {
        use super::volume_to_gain;
        assert_eq!(volume_to_gain(0.0), 0.0);
        assert_eq!(volume_to_gain(0.005), 0.0);
        assert!((volume_to_gain(0.5) - 0.125).abs() < 1e-6);
        assert_eq!(volume_to_gain(1.0), 1.0);
        assert_eq!(volume_to_gain(2.0), 1.0);
    }

    use super::*;
    use ringbuf::HeapRb;
    use ringbuf::traits::{Producer, Split};
    use std::f64::consts::TAU;

    fn make_sine_voice(
        generation_id: u64,
        sample_rate: u32,
        frames: usize,
        freq_hz: f64,
        amplitude: f32,
    ) -> Box<Voice> {
        let rb = HeapRb::<f32>::new(frames * 2 + 16);
        let (mut prod, cons) = rb.split();
        let mut samples = Vec::with_capacity(frames * 2);
        for i in 0..frames {
            let s = ((TAU * freq_hz * (i as f64)) / f64::from(sample_rate)).sin() as f32
                * amplitude;
            samples.push(s);
            samples.push(s);
        }
        prod.push_slice(&samples);
        let eof = Arc::new(AtomicBool::new(true));
        Box::new(Voice::new(
            generation_id,
            cons,
            eof,
            0,
            (frames as u64 * 1000) / u64::from(sample_rate),
        ))
    }

    fn make_dc_voice(generation_id: u64, frames: usize, level: f32) -> Box<Voice> {
        let rb = HeapRb::<f32>::new(frames * 2 + 16);
        let (mut prod, cons) = rb.split();
        let samples = vec![level; frames * 2];
        prod.push_slice(&samples);
        let eof = Arc::new(AtomicBool::new(true));
        Box::new(Voice::new(generation_id, cons, eof, 0, 5000))
    }

    #[test]
    fn voice_crossfades_use_complementary_perceptual_gains() {
        let mut incoming = make_dc_voice(2, 1, 0.6);
        let mut outgoing = make_dc_voice(1, 1, 0.6);
        let expected_perceptual_gain = perceptual_fade_in(0.2);
        for (style, window, expected) in [
            (
                CrossfadeStyle::Linear,
                None,
                FadeGains { full: 0.2, bass: 0.2 },
            ),
            (
                CrossfadeStyle::Smooth,
                None,
                FadeGains { full: expected_perceptual_gain, bass: expected_perceptual_gain },
            ),
            (
                CrossfadeStyle::AutoDj,
                None,
                FadeGains { full: expected_perceptual_gain, bass: 0.0 },
            ),
            (
                CrossfadeStyle::AutoDj,
                Some((0.0, 1.0)),
                FadeGains { full: expected_perceptual_gain, bass: expected_perceptual_gain },
            ),
        ] {
            for elapsed_frames in 0..=100 {
                incoming.fade = VoiceFadeState::FadeIn {
                    elapsed_frames,
                    total_frames: 100,
                    style,
                };
                outgoing.fade = VoiceFadeState::FadeOut {
                    start_full_gain: 1.0,
                    start_bass_gain: 1.0,
                    elapsed_frames,
                    total_frames: 100,
                    style,
                    equal_power: false,
                    lr4_warm: false,
                };
                let g_in = incoming.current_fade_gains_with_window(window);
                let g_out = outgoing.current_fade_gains_with_window(window);
                if elapsed_frames == 20 {
                    assert_eq!(g_in, expected, "{style:?} at 20% with window {window:?}");
                }
                assert!(
                    ((g_in.full + g_out.full) - 1.0).abs() < 1e-5,
                    "{style:?} full complementary mismatch at {elapsed_frames}%: in={} out={}",
                    g_in.full,
                    g_out.full
                );
                assert!(
                    ((g_in.bass + g_out.bass) - 1.0).abs() < 1e-5,
                    "{style:?} bass complementary mismatch at {elapsed_frames}%: in={} out={}",
                    g_in.bass,
                    g_out.bass
                );
            }
        }
        assert_eq!(CrossfadeStyle::AutoDj.gains(0.38).bass, 0.0);
        assert_eq!(CrossfadeStyle::AutoDj.gains(0.62).bass, 1.0);
    }

    #[test]
    fn lr4_230hz_crossover_unity_sum_band_separation_and_finite_at_44k_and_48k() {
        for rate in [44_100u32, 48_000u32] {
            let coeffs = Lr4Coeffs::new(rate, f64::from(AUTO_DJ_CROSSOVER_HZ));
            let measure = |freq_hz: f64| -> (f64, f64, f64) {
                let mut xover = Lr4Crossover::default();
                let total = rate as usize; // 1.0s
                let settle = total / 2;
                let mut lp_e = 0.0_f64;
                let mut hp_e = 0.0_f64;
                let mut sum_e = 0.0_f64;
                let mut in_e = 0.0_f64;
                for i in 0..total {
                    let s = ((TAU * freq_hz * (i as f64)) / f64::from(rate)).sin() as f32 * 0.7;
                    let (lp, hp) = xover.process_frame([s, s], &coeffs);
                    assert!(lp[0].is_finite() && hp[0].is_finite());
                    if i >= settle {
                        let sum = f64::from(lp[0] + hp[0]);
                        lp_e += f64::from(lp[0]) * f64::from(lp[0]);
                        hp_e += f64::from(hp[0]) * f64::from(hp[0]);
                        sum_e += sum * sum;
                        in_e += f64::from(s) * f64::from(s);
                    }
                }
                ((lp_e / in_e).sqrt(), (hp_e / in_e).sqrt(), (sum_e / in_e).sqrt())
            };

            // Unity-sum flat magnitude response across sub-bass, crossover, mid, and high frequencies.
            for freq in [50.0, 115.0, 230.0, 460.0, 1_000.0, 4_000.0, 12_000.0] {
                let (_, _, sum_ratio) = measure(freq);
                assert!(
                    (sum_ratio - 1.0).abs() < 0.015,
                    "LR4 LP+HP unity sum violated at rate={rate}, freq={freq} Hz: ratio={sum_ratio}"
                );
            }

            // 24 dB/oct separation checks:
            // - At 230 Hz crossover: both LP and HP are -6 dB (~0.50).
            let (lp_fc, hp_fc, sum_fc) = measure(230.0);
            assert!((lp_fc - 0.5).abs() < 0.02, "rate={rate} LP@230Hz={lp_fc}");
            assert!((hp_fc - 0.5).abs() < 0.02, "rate={rate} HP@230Hz={hp_fc}");
            assert!((sum_fc - 1.0).abs() < 0.015, "rate={rate} sum@230Hz={sum_fc}");

            // - At 60 Hz (~2 octaves below 230 Hz): LP ~ 1.0, HP strongly rejected (< 0.08).
            let (lp_low, hp_low, _) = measure(60.0);
            assert!(lp_low > 0.98, "rate={rate} LP@60Hz={lp_low}");
            assert!(hp_low < 0.08, "rate={rate} HP@60Hz={hp_low}");

            // - At 1000 Hz (>2 octaves above 230 Hz): HP ~ 1.0, LP strongly rejected (< 0.07).
            let (lp_hi, hp_hi, _) = measure(1_000.0);
            assert!(hp_hi > 0.98, "rate={rate} HP@1kHz={hp_hi}");
            assert!(lp_hi < 0.07, "rate={rate} LP@1kHz={lp_hi}");

            // Non-finite input sanitization: zero NaN/Inf blow-up.
            let mut xover = Lr4Crossover::default();
            for bad in [[f32::NAN, f32::INFINITY], [f32::NEG_INFINITY, 0.5], [0.0, 0.0]] {
                let (lp, hp) = xover.process_frame(bad, &coeffs);
                assert!(lp[0].is_finite() && lp[1].is_finite());
                assert!(hp[0].is_finite() && hp[1].is_finite());
            }
        }
    }

    #[test]
    fn auto_dj_guards_incoming_bass_on_construction_and_transition_start() {
        let rate = 48_000;
        let guarded_window = AutoDjAdaptiveState::low_band_window(1.0, 0.5);
        assert_eq!(AutoDjAdaptiveState::new(rate).current_window(), guarded_window);

        let (_, rx) = HeapRb::<MixerCmd>::new(4).split();
        let mut mixer = MultiVoiceMixer::new(rate, rx, Arc::new(MixerTelemetry::new()), 1.0);
        for _ in 0..rate / 2 {
            mixer.auto_dj.step(0.0, 0.35, 0.30, 0.35);
        }
        assert!(mixer.auto_dj.current_window().0 < 0.01);
        mixer.commit_auto_mix(
            make_dc_voice(2, 1, 0.6),
            u64::from(rate),
            CrossfadeStyle::AutoDj,
            None,
        );
        assert_eq!(mixer.auto_dj.current_window(), guarded_window);
        let first_window = mixer.auto_dj.step(0.0, 0.0, 0.0, 0.0);
        assert_eq!(AutoDjAdaptiveState::adaptive_gains(0.2, first_window).bass, 0.0);
    }

    #[test]
    fn auto_dj_adapts_bass_swap_on_clash_and_wide_blend_on_low_bass() {
        let rate = 48_000u32;

        // 1. Direct adaptive curve unit check: high simultaneous bass -> tight swap; low bass -> wide blend.
        let mut adapt_clash = AutoDjAdaptiveState::new(rate);
        let mut clash_win = (0.0, 1.0);
        for _ in 0..(rate as usize / 2) {
            clash_win = adapt_clash.step(0.30, 0.35, 0.30, 0.35);
        }
        assert!(
            clash_win.1 - clash_win.0 < 0.30,
            "high simultaneous bass must tighten low-band swap window: {clash_win:?}"
        );
        let g_clash_early = AutoDjAdaptiveState::adaptive_gains(0.20, clash_win);
        assert!(
            g_clash_early.bass < 0.01 && g_clash_early.full == perceptual_fade_in(0.20),
            "during bass clash at x=0.20, incoming bass should stay muted while highs enter: {g_clash_early:?}"
        );

        let mut adapt_quiet = AutoDjAdaptiveState::new(rate);
        let mut quiet_win = (0.38, 0.62);
        for _ in 0..(rate as usize / 2) {
            quiet_win = adapt_quiet.step(0.005, 0.25, 0.30, 0.35);
        }
        assert!(
            quiet_win.1 - quiet_win.0 > 0.90,
            "low bass in outgoing breakdown must widen low-band blend window: {quiet_win:?}"
        );
        let g_quiet_early = AutoDjAdaptiveState::adaptive_gains(0.20, quiet_win);
        assert!(
            (g_quiet_early.bass - g_quiet_early.full).abs() < 0.02,
            "with low bass clash at x=0.20, low band must blend seamlessly with highs: {g_quiet_early:?}"
        );

        // 2. End-to-end MultiVoiceMixer verification:
        //    (a) Bass clash: outgoing 80 Hz + incoming 80 Hz stays unity-safe (no double-bass +6 dB buildup)
        //        while incoming 3 kHz enters cleanly in the first third of the crossfade.
        //    (b) Low-bass outgoing (silent) + incoming 80 Hz blends incoming bass in early without dip.
        let run_mix_early_rms = |out_amp_80hz: f32, in_freq_hz: f64| -> (f32, f32) {
            let (mut tx, rx) = HeapRb::<MixerCmd>::new(16).split();
            let tel = Arc::new(MixerTelemetry::new());
            let mut mixer = MultiVoiceMixer::new(rate, rx, tel, 1.0);

            let v_out = if out_amp_80hz > 0.0 {
                make_sine_voice(1, rate, rate as usize * 3, 80.0, out_amp_80hz)
            } else {
                make_dc_voice(1, rate as usize * 3, 0.0)
            };
            let v_in = make_sine_voice(2, rate, rate as usize * 3, in_freq_hz, 0.6);

            assert!(tx.try_push(MixerCmd::AddVoice { voice: v_out, fade_in_ms: 0 }).is_ok());
            let mut warm = vec![0.0_f32; 480 * 2];
            mixer.process(&mut warm);

            assert!(
                tx.try_push(MixerCmd::AutoMixTo {
                    voice: v_in,
                    crossfade_ms: 2_000,
                    style: CrossfadeStyle::AutoDj,
                    loudness_match: false,
                })
                .is_ok()
            );

            // Advance to [400ms..650ms] (x in [0.20..0.325], after adaptive detector converges).
            let mut pre = vec![0.0_f32; (rate as usize * 400 / 1000) * 2];
            mixer.process(&mut pre);
            let win_frames = rate as usize * 250 / 1000;
            let mut win = vec![0.0_f32; win_frames * 2];
            mixer.process(&mut win);
            let mut peak = 0.0_f32;
            let mut energy = 0.0_f64;
            for f in win.as_chunks::<2>().0 {
                peak = peak.max(f[0].abs());
                energy += f64::from(f[0]) * f64::from(f[0]);
            }
            ((energy / (win_frames as f64)).sqrt() as f32, peak)
        };

        // Low-bass breakdown (silent outgoing) -> incoming 80 Hz enters smoothly right away.
        let (quiet_in_80_rms, _) = run_mix_early_rms(0.0, 80.0);
        // Expected RMS at x~0.26 is about 0.009 with the perceptual envelope.
        assert!(
            quiet_in_80_rms > 0.007,
            "low-bass Auto DJ must blend incoming 80 Hz seamlessly without dip (got rms={quiet_in_80_rms})"
        );

        // Simultaneous bass clash (both 80 Hz at 0.6 amplitude): peak must stay bounded <= 0.65 (no 1.2x double-kick clash).
        let (_, clash_peak) = run_mix_early_rms(0.6, 80.0);
        assert!(
            clash_peak <= 0.65,
            "bass-clash Auto DJ must prevent double-bass buildup (peak={clash_peak})"
        );

        // 3. Click-free LR4 entry/exit at 230 Hz crossover frequency (180-deg all-pass phase handoff).
        let (mut tx, rx) = HeapRb::<MixerCmd>::new(16).split();
        let tel = Arc::new(MixerTelemetry::new());
        let mut mixer = MultiVoiceMixer::new(rate, rx, tel, 1.0);
        let v1 = make_sine_voice(1, rate, rate as usize * 3, 230.0, 0.6);
        let v2 = make_sine_voice(2, rate, rate as usize * 3, 230.0, 0.6);
        assert!(tx.try_push(MixerCmd::AddVoice { voice: v1, fade_in_ms: 0 }).is_ok());
        let mut warm = vec![0.0_f32; (rate as usize / 5) * 2];
        mixer.process(&mut warm);
        assert!(
            tx.try_push(MixerCmd::AutoMixTo {
                voice: v2,
                crossfade_ms: 400,
                style: CrossfadeStyle::AutoDj,
                loudness_match: false,
            })
            .is_ok()
        );
        let mut full_xfade = vec![0.0_f32; (rate as usize * 600 / 1000) * 2];
        mixer.process(&mut full_xfade);
        let mut prev = warm[warm.len() - 2];
        let mut max_step = 0.0_f32;
        for f in full_xfade.as_chunks::<2>().0 {
            assert!(f[0].is_finite() && f[1].is_finite());
            max_step = max_step.max((f[0] - prev).abs());
            prev = f[0];
        }
        assert!(
            max_step < 0.06,
            "unexpected click across 230 Hz Auto DJ LR4 entry/exit: max_step={max_step}"
        );
    }

    #[test]
    fn natural_crossfade_smooth_energy() {
        let rate = 48_000u32;
        let cmd_rb = HeapRb::<MixerCmd>::new(32);
        let (mut cmd_tx, cmd_rx) = cmd_rb.split();
        let telemetry = Arc::new(MixerTelemetry::new());
        let mut mixer = MultiVoiceMixer::new(rate, cmd_rx, Arc::clone(&telemetry), 1.0);

        let v1 = make_sine_voice(1, rate, rate as usize * 2, 300.0, 0.8);
        let v2 = make_sine_voice(2, rate, rate as usize * 2, 700.0, 0.8);

        assert!(
            cmd_tx
                .try_push(MixerCmd::AddVoice {
                    voice: v1,
                    fade_in_ms: 0
                })
                .is_ok()
        );
        let mut warmup = vec![0.0_f32; 4800 * 2];
        mixer.process(&mut warmup);

        assert!(
            cmd_tx
                .try_push(MixerCmd::CrossfadeTo {
                    voice: v2,
                    crossfade_ms: 500
                })
                .is_ok()
        );

        let expected_rms = 0.8 / 2.0_f32.sqrt();
        let block_frames = 960usize; // 20 ms
        let mut prev_l = warmup[warmup.len() - 2];
        let mut max_step = 0.0_f32;

        for b in 0..25 {
            let mut block = vec![0.0_f32; block_frames * 2];
            mixer.process(&mut block);
            let mut energy = 0.0_f64;
            for frame in block.as_chunks::<2>().0 {
                let step = (frame[0] - prev_l).abs();
                max_step = max_step.max(step);
                prev_l = frame[0];
                energy += f64::from(frame[0]) * f64::from(frame[0]);
            }
            let rms = (energy / (block_frames as f64)).sqrt() as f32;
            assert!(
                rms >= expected_rms * 0.60 && rms <= expected_rms * 1.15,
                "block {b} RMS out of smooth crossfade range: rms={rms}, expected~={expected_rms}"
            );
        }

        assert!(max_step < 0.12, "unexpected jump during crossfade: {max_step}");
    }

    #[test]
    fn auto_advance_overlaps_two_voices_across_whole_window() {
        let rate = 48_000u32;
        let (mut cmd_tx, cmd_rx) = HeapRb::<MixerCmd>::new(32).split();
        let tel = Arc::new(MixerTelemetry::new());
        let mut mixer = MultiVoiceMixer::new(rate, cmd_rx, Arc::clone(&tel), 1.0);

        // The two voices should overlap across the 1 s perceptual fade.
        let out = make_dc_voice(1, rate as usize * 3, 0.5);
        assert!(cmd_tx.try_push(MixerCmd::AddVoice { voice: out, fade_in_ms: 0 }).is_ok());
        let mut warm = vec![0.0_f32; 480 * 2];
        mixer.process(&mut warm);
        assert_eq!(mixer.active_voice_count(), 1);

        let inc = make_dc_voice(2, rate as usize * 3, 0.5);
        assert!(
            cmd_tx
                .try_push(MixerCmd::AutoMixTo {
                    voice: inc,
                    crossfade_ms: 1_000,
                    style: CrossfadeStyle::Smooth,
                    loudness_match: false,
                })
                .is_ok()
        );
        // 10 x 80 ms blocks stay strictly inside the 1 s window: both voices must be alive.
        for b in 0..10 {
            let mut block = vec![0.0_f32; (rate as usize * 80 / 1000) * 2];
            mixer.process(&mut block);
            assert_eq!(mixer.active_voice_count(), 2, "overlap lost at block {b}");
            assert_eq!(tel.active_voice_count.load(Ordering::Relaxed), 2);
        }
        let mut tail = vec![0.0_f32; (rate as usize / 4) * 2];
        mixer.process(&mut tail);
        assert_eq!(mixer.active_voice_count(), 1, "outgoing must drop once faded out");
    }

    #[test]
    fn manual_skip_fades_out_never_hard_cuts() {
        let rate = 48_000u32;
        let cmd_rb = HeapRb::<MixerCmd>::new(32);
        let (mut cmd_tx, cmd_rx) = cmd_rb.split();
        let telemetry = Arc::new(MixerTelemetry::new());
        let mut mixer = MultiVoiceMixer::new(rate, cmd_rx, Arc::clone(&telemetry), 1.0);
        let latency = mixer.limiter.lookahead_frames();

        let v1 = make_dc_voice(1, rate as usize * 2, 0.8);
        assert!(
            cmd_tx
                .try_push(MixerCmd::AddVoice {
                    voice: v1,
                    fade_in_ms: 0
                })
                .is_ok()
        );
        let mut buf = vec![0.0_f32; 1000 * 2];
        mixer.process(&mut buf);
        assert!((buf[buf.len() - 2] - 0.8).abs() < 1e-5);

        assert!(
            cmd_tx
                .try_push(MixerCmd::BeginFadeOutOthers {
                    keep_generation: 2,
                    fade_out_ms: MANUAL_SKIP_FADE_MS
                })
                .is_ok()
        );

        let fade_frames = (u64::from(MANUAL_SKIP_FADE_MS) * u64::from(rate)) / 1000;
        let mut out = vec![0.0_f32; (fade_frames as usize + latency + 480) * 2];
        mixer.process(&mut out);

        assert!(
            out[latency * 2] > 0.79,
            "voice hard-cut on frame 0 after manual skip: {}",
            out[latency * 2]
        );
        let mid_idx = (latency + fade_frames as usize / 2) * 2;
        let expected_mid = 0.8 * (1.0 - perceptual_fade_in(0.5));
        assert!(
            (out[mid_idx] - expected_mid).abs() < 0.01,
            "fade-out midpoint gain mismatch: got {}, expected {expected_mid}",
            out[mid_idx]
        );
        let tail_idx = (latency + fade_frames as usize + 10) * 2;
        assert!(out[tail_idx].abs() < 1e-6);
        assert_eq!(telemetry.active_voice_count.load(Ordering::Relaxed), 0);

        let mut prev = 0.8_f32;
        for frame in out.as_chunks::<2>().0 {
            assert!((frame[0] - prev).abs() < 0.002);
            prev = frame[0];
        }
    }

    #[test]
    fn pause_resume_and_cold_start_micro_fade_zero_clicks() {
        let rate = 48_000u32;
        let cmd_rb = HeapRb::<MixerCmd>::new(32);
        let (mut cmd_tx, cmd_rx) = cmd_rb.split();
        let telemetry = Arc::new(MixerTelemetry::new());
        let mut mixer = MultiVoiceMixer::new(rate, cmd_rx, Arc::clone(&telemetry), 1.0);
        let latency = mixer.limiter.lookahead_frames();

        // Cold-start via AutoMixTo with no outgoing voice must apply perceptual dB-uniform 700 ms fade-in.
        assert_eq!(COLD_START_FADE_MS, 700);
        assert_eq!(perceptual_fade_in(0.0), 0.0);
        assert!((perceptual_fade_in(0.5) - 0.1).abs() < 1e-6);
        assert_eq!(perceptual_fade_in(1.0), 1.0);
        assert!(perceptual_fade_in(0.005) < 5e-4, "zero-slope ease at start");
        assert!(1.0 - perceptual_fade_in(0.995) < 5e-4, "zero-slope ease at end");

        let v1 = make_dc_voice(1, rate as usize * 4, 0.8);
        assert!(
            cmd_tx
                .try_push(MixerCmd::AutoMixTo {
                    voice: v1,
                    crossfade_ms: 3_500,
                    style: CrossfadeStyle::Smooth,
                    loudness_match: false,
                })
                .is_ok()
        );

        let cold_frames = (COLD_START_FADE_MS as usize * rate as usize) / 1000;
        let mut cold_buf = vec![0.0_f32; (cold_frames + latency + 480) * 2];
        mixer.process(&mut cold_buf);
        let mut prev = 0.0_f32;
        for frame in cold_buf.as_chunks::<2>().0 {
            assert!((frame[0] - prev).abs() < 0.005, "click during cold-start 700ms fade-in");
            prev = frame[0];
        }
        assert!(cold_buf[latency * 2].abs() < 1e-4, "cold-start must begin at 0.0");
        let cold_start_tail_delta =
            (cold_buf[(latency + cold_frames / 200) * 2] - cold_buf[latency * 2]).abs() / 0.8;
        let cold_end_tail_delta =
            (cold_buf[(latency + cold_frames) * 2] - cold_buf[(latency + cold_frames * 995 / 1000) * 2]).abs() / 0.8;
        assert!(cold_start_tail_delta < 5e-4, "cold-start start slope must ease from 0: {cold_start_tail_delta}");
        assert!(cold_end_tail_delta < 5e-4, "cold-start end slope must ease into 1: {cold_end_tail_delta}");
        let cold_mid_gain = cold_buf[(latency + cold_frames / 2) * 2] / 0.8;
        assert!(
            (cold_mid_gain - 0.1).abs() < 0.01,
            "cold-start perceptual_fade_in midpoint gain mismatch (expected 0.10 / -20 dB): {cold_mid_gain}"
        );
        assert!((cold_buf[cold_buf.len() - 2] - 0.8).abs() < 1e-5);

        assert_eq!(PAUSE_FADE_MS, 250, "pause smooth fade must be 250ms");
        assert_eq!(RESUME_FADE_MS, 400, "resume smooth fade must be 400ms");
        let pause_frames = (PAUSE_FADE_MS as usize * rate as usize) / 1000;
        let resume_frames = (RESUME_FADE_MS as usize * rate as usize) / 1000;
        assert_eq!(pause_frames, 12_000);
        assert_eq!(resume_frames, 19_200);
        assert!(cmd_tx.try_push(MixerCmd::SetPaused(true)).is_ok());
        let mut pause_buf = vec![0.0_f32; (pause_frames + latency + 480) * 2];
        mixer.process(&mut pause_buf);

        prev = 0.8_f32;
        for frame in pause_buf.as_chunks::<2>().0 {
            assert!((frame[0] - prev).abs() < 0.005, "click during pause 250ms fade");
            prev = frame[0];
        }
        assert!(
            (pause_buf[(latency + pause_frames / 2) * 2] - 0.08).abs() < 0.015,
            "pause midpoint mismatch (expected 0.10 * 0.8 = 0.08): {}",
            pause_buf[(latency + pause_frames / 2) * 2]
        );
        assert!((pause_buf[(latency + pause_frames) * 2]).abs() < 1e-6);
        assert!((pause_buf[(latency + pause_frames + 479) * 2]).abs() < 1e-6);
        assert!(telemetry.is_master_paused.load(Ordering::Relaxed));

        let pos_while_paused = telemetry.position_ms.load(Ordering::Relaxed);
        let mut silent = vec![0.0_f32; 4800 * 2];
        mixer.process(&mut silent);
        assert_eq!(
            telemetry.position_ms.load(Ordering::Relaxed),
            pos_while_paused
        );
        assert!(silent.iter().all(|&s| s == 0.0));

        assert!(cmd_tx.try_push(MixerCmd::SetPaused(false)).is_ok());
        let mut resume_buf = vec![0.0_f32; (resume_frames + latency + 480) * 2];
        mixer.process(&mut resume_buf);

        prev = 0.0;
        for frame in resume_buf.as_chunks::<2>().0 {
            assert!((frame[0] - prev).abs() < 0.005, "click during resume 400ms fade");
            prev = frame[0];
        }
        let resume_start_delta =
            (resume_buf[(latency + resume_frames / 200) * 2] - resume_buf[latency * 2]).abs() / 0.8;
        let resume_end_delta =
            (resume_buf[(latency + resume_frames) * 2] - resume_buf[(latency + resume_frames * 995 / 1000) * 2]).abs() / 0.8;
        assert!(resume_start_delta < 5e-4, "resume start slope must ease from 0: {resume_start_delta}");
        assert!(resume_end_delta < 5e-4, "resume end slope must ease into 1: {resume_end_delta}");
        assert!(
            (resume_buf[(latency + resume_frames / 2) * 2] - 0.08).abs() < 0.015,
            "resume midpoint mismatch (expected 0.10 * 0.8 = 0.08): {}",
            resume_buf[(latency + resume_frames / 2) * 2]
        );
        assert!((resume_buf[(latency + resume_frames) * 2] - 0.8).abs() < 1e-5);
        assert!(!telemetry.is_master_paused.load(Ordering::Relaxed));
        assert!(telemetry.position_ms.load(Ordering::Relaxed) > pos_while_paused);

        // Mid-fade pause -> immediate resume reverses smoothly from 0.10*0.8=0.08 live gain back to 1.0 with zero jump.
        assert!(cmd_tx.try_push(MixerCmd::SetPaused(true)).is_ok());
        let mut half_pause = vec![0.0_f32; (pause_frames / 2 + latency) * 2];
        mixer.process(&mut half_pause);
        let mid_level = half_pause[half_pause.len() - 2];
        assert!(
            (mid_level - 0.08).abs() < 0.015,
            "expected ~0.08 (~0.10 gain * 0.8 DC) mid-fade-out, got {mid_level}"
        );
        assert!(cmd_tx.try_push(MixerCmd::SetPaused(false)).is_ok());
        let mut recover = vec![0.0_f32; (resume_frames / 2 + latency + 240) * 2];
        mixer.process(&mut recover);
        prev = mid_level;
        for frame in recover.as_chunks::<2>().0 {
            assert!((frame[0] - prev).abs() < 0.005, "jump/click on mid-fade resume");
            prev = frame[0];
        }
        assert!((recover[recover.len() - 2] - 0.8).abs() < 1e-5);

        // Asymmetric mid-fade-in reversal: Resume halfway up (~0.10 gain) -> Pause ramps smoothly back down to 0.0.
        assert!(cmd_tx.try_push(MixerCmd::SetPaused(true)).is_ok());
        let mut full_down = vec![0.0_f32; (pause_frames + latency + 240) * 2];
        mixer.process(&mut full_down);
        assert!((full_down[full_down.len() - 2]).abs() < 1e-6);

        assert!(cmd_tx.try_push(MixerCmd::SetPaused(false)).is_ok());
        let mut half_resume = vec![0.0_f32; (resume_frames / 2 + latency) * 2];
        mixer.process(&mut half_resume);
        let mid_up = half_resume[half_resume.len() - 2];
        assert!(
            (mid_up - 0.08).abs() < 0.015,
            "expected ~0.08 (~0.10 gain * 0.8 DC) mid-fade-in, got {mid_up}"
        );
        assert!(cmd_tx.try_push(MixerCmd::SetPaused(true)).is_ok());
        let mut reverse_down = vec![0.0_f32; (pause_frames / 2 + latency + 240) * 2];
        mixer.process(&mut reverse_down);
        prev = mid_up;
        for frame in reverse_down.as_chunks::<2>().0 {
            assert!((frame[0] - prev).abs() < 0.005, "jump/click on mid-fade-in pause");
            prev = frame[0];
        }
        assert!((reverse_down[reverse_down.len() - 2]).abs() < 1e-6);
    }

    #[test]
    fn instant_pause_completes_within_5ms_with_zero_click() {
        let rate = 48_000u32;
        let cmd_rb = HeapRb::<MixerCmd>::new(16);
        let (mut cmd_tx, cmd_rx) = cmd_rb.split();
        let telemetry = Arc::new(MixerTelemetry::new());
        let mut mixer = MultiVoiceMixer::new(rate, cmd_rx, Arc::clone(&telemetry), 1.0);
        let latency = mixer.limiter.lookahead_frames();

        assert_eq!(INSTANT_FADE_MS, 5);
        let instant_frames = (INSTANT_FADE_MS as usize * rate as usize) / 1000;
        assert_eq!(instant_frames, 240);

        let voice = make_dc_voice(1, rate as usize * 2, 0.8);
        assert!(cmd_tx.try_push(MixerCmd::AddVoice { voice, fade_in_ms: 0 }).is_ok());
        assert!(cmd_tx.try_push(MixerCmd::SetInstantPause(true)).is_ok());
        let mut warm = vec![0.0_f32; (latency + 256) * 2];
        mixer.process(&mut warm);
        assert!((warm[warm.len() - 2] - 0.8).abs() < 1e-5);

        // Instant pause ramps 0.8 -> 0.0 over 5 ms (240 frames) without hard-step click.
        assert!(cmd_tx.try_push(MixerCmd::SetPaused(true)).is_ok());
        let mut down = vec![0.0_f32; (instant_frames + latency + 64) * 2];
        mixer.process(&mut down);
        let mut prev = 0.8_f32;
        let mut max_step = 0.0_f32;
        for frame in down.as_chunks::<2>().0 {
            max_step = max_step.max((frame[0] - prev).abs());
            prev = frame[0];
        }
        assert!(
            max_step <= 0.006,
            "instant pause must ramp smoothly without click (max_step={max_step})"
        );
        assert!((down[(latency + instant_frames / 2) * 2] - 0.4).abs() < 0.03);
        assert!(down[(latency + instant_frames) * 2].abs() < 1e-6);

        // Instant resume ramps 0.0 -> 0.8 over 5 ms without click.
        assert!(cmd_tx.try_push(MixerCmd::SetPaused(false)).is_ok());
        let mut up = vec![0.0_f32; (instant_frames + latency + 64) * 2];
        mixer.process(&mut up);
        prev = 0.0_f32;
        max_step = 0.0_f32;
        for frame in up.as_chunks::<2>().0 {
            max_step = max_step.max((frame[0] - prev).abs());
            prev = frame[0];
        }
        assert!(
            max_step <= 0.006,
            "instant resume must ramp smoothly without click (max_step={max_step})"
        );
        assert!((up[(latency + instant_frames / 2) * 2] - 0.4).abs() < 0.03);
        assert!((up[(latency + instant_frames) * 2] - 0.8).abs() < 1e-5);
    }

    #[test]
    fn rapid_skip_stress_test_5x() {
        let rate = 48_000u32;
        let cmd_rb = HeapRb::<MixerCmd>::new(64);
        let (mut cmd_tx, cmd_rx) = cmd_rb.split();
        let telemetry = Arc::new(MixerTelemetry::new());
        let mut mixer = MultiVoiceMixer::new(rate, cmd_rx, Arc::clone(&telemetry), 1.0);

        let mut prev_l = 0.0_f32;
        let mut max_step = 0.0_f32;

        for gen_id in 1..=5u64 {
            let voice = make_sine_voice(
                gen_id,
                rate,
                rate as usize * 3,
                220.0 + (gen_id as f64) * 55.0,
                0.5,
            );
            assert!(
                cmd_tx
                    .try_push(MixerCmd::CrossfadeTo {
                        voice,
                        crossfade_ms: RAPID_SKIP_CROSSFADE_MS
                    })
                    .is_ok()
            );

            let mut chunk = vec![0.0_f32; 2400 * 2]; // 50 ms
            mixer.process(&mut chunk);
            for frame in chunk.as_chunks::<2>().0 {
                max_step = max_step.max((frame[0] - prev_l).abs());
                prev_l = frame[0];
            }
        }

        let stale = make_dc_voice(2, 48_000, 1.0);
        assert!(
            cmd_tx
                .try_push(MixerCmd::AddVoice {
                    voice: stale,
                    fade_in_ms: 0
                })
                .is_ok()
        );

        let mut tail = vec![0.0_f32; (rate as usize * (RAPID_SKIP_CROSSFADE_MS as usize + 100) / 1000) * 2];
        mixer.process(&mut tail);
        for frame in tail.as_chunks::<2>().0 {
            max_step = max_step.max((frame[0] - prev_l).abs());
            prev_l = frame[0];
        }

        assert_eq!(telemetry.active_voice_count.load(Ordering::Relaxed), 1);
        assert_eq!(telemetry.active_generation.load(Ordering::Relaxed), 5);
        assert!(
            max_step < 0.08,
            "DC click/pop detected during rapid 5x skip: max_step={max_step}"
        );
    }

    #[test]
    fn manual_switch_holds_outgoing_at_full_gain_until_incoming_ready_then_equal_power_overlaps() {
        use ringbuf::traits::Observer;

        let rate = 48_000u32;
        let cmd_rb = HeapRb::<MixerCmd>::new(32);
        let (mut cmd_tx, cmd_rx) = cmd_rb.split();
        let telemetry = Arc::new(MixerTelemetry::new());
        let mut mixer = MultiVoiceMixer::new(rate, cmd_rx, Arc::clone(&telemetry), 1.0);

        let rb1 = HeapRb::<f32>::new(rate as usize * 3 * 2 + 16);
        let (mut prod1, cons1) = rb1.split();
        prod1.push_slice(&vec![0.6_f32; rate as usize * 3 * 2]);
        let v1 = Box::new(Voice::new(1, cons1, Arc::new(AtomicBool::new(true)), 0, 3_000));
        assert!(
            cmd_tx
                .try_push(MixerCmd::AddVoice {
                    voice: v1,
                    fade_in_ms: 0
                })
                .is_ok()
        );

        let mut buffering_window = vec![0.0_f32; (rate as usize * 400 / 1000) * 2];
        mixer.process(&mut buffering_window);
        let latency = mixer.limiter.lookahead_frames();
        for (idx, frame) in buffering_window.as_chunks::<2>().0.iter().enumerate().skip(latency) {
            assert!(
                (frame[0] - 0.6).abs() < 1e-5,
                "outgoing voice dipped during network buffering at frame {idx}: {}",
                frame[0]
            );
        }
        assert_eq!(telemetry.active_voice_count.load(Ordering::Relaxed), 1);
        assert_eq!(telemetry.active_generation.load(Ordering::Relaxed), 1);

        let crossfade_ms = 2_500u32;
        let rb3 = HeapRb::<f32>::new(rate as usize * 3 * 2 + 16);
        let (mut prod3, cons3) = rb3.split();
        prod3.push_slice(&vec![0.6_f32; rate as usize * 3 * 2]);
        let v3 = Box::new(Voice::new(3, cons3, Arc::new(AtomicBool::new(true)), 0, 3_000));
        assert!(
            cmd_tx
                .try_push(MixerCmd::AutoMixTo {
                    voice: v3,
                    crossfade_ms,
                    style: CrossfadeStyle::Smooth,
                    loudness_match: false,
                })
                .is_ok()
        );

        let fade_frames = (crossfade_ms as usize * rate as usize) / 1000;
        let mut xfade_buf = vec![0.0_f32; fade_frames * 2];
        mixer.process(&mut xfade_buf[..fade_frames]);
        assert!(telemetry.is_crossfading.load(Ordering::Relaxed));
        assert_eq!(telemetry.active_voice_count.load(Ordering::Relaxed), 2);
        assert_eq!(telemetry.active_generation.load(Ordering::Relaxed), 3);

        mixer.process(&mut xfade_buf[fade_frames..]);

        assert!((xfade_buf[0] - 0.6).abs() < 1e-4);
        let mid_sample = xfade_buf[(latency + fade_frames / 2) * 2];
        let expected_mid = 0.6;
        assert!(
            (mid_sample - expected_mid).abs() < 0.01,
            "unity-sum perceptual overlap midpoint mismatch: got {mid_sample}, expected {expected_mid}"
        );
        let peak_sample = xfade_buf
            .iter()
            .fold(0.0_f32, |acc, &s| acc.max(s.abs()));
        assert!(
            peak_sample <= 0.6 + 1e-4,
            "Smooth crossfade must not overshoot unity sum: peak={peak_sample}"
        );

        let mut post = vec![0.0_f32; 480 * 2];
        mixer.process(&mut post);
        assert!(!prod1.read_is_held(), "outgoing Gen 1 consumer must drop after crossfade");
        assert!(prod3.read_is_held(), "incoming Gen 3 consumer must stay active");
        assert_eq!(telemetry.active_voice_count.load(Ordering::Relaxed), 1);
        assert!(!telemetry.is_crossfading.load(Ordering::Relaxed));
        assert!((post[post.len() - 2] - 0.6).abs() < 1e-5);
    }

    #[test]
    fn rapid_skip_10_generations_zero_ringbuf_leak() {
        use crate::audio::decoder::PCM_RINGBUF_SAMPLES;
        use crate::audio::read_process_memory_mb;
        use ringbuf::traits::Observer;

        let mem_before = read_process_memory_mb();
        let rate = 48_000u32;
        let cmd_rb = HeapRb::<MixerCmd>::new(64);
        let (mut cmd_tx, cmd_rx) = cmd_rb.split();
        let telemetry = Arc::new(MixerTelemetry::new());
        let mut mixer = MultiVoiceMixer::new(rate, cmd_rx, Arc::clone(&telemetry), 1.0);

        let mut producers: Vec<ringbuf::HeapProd<f32>> = Vec::with_capacity(10);

        for gen_id in 1..=10u64 {
            if gen_id == 6 {
                assert!(cmd_tx.try_push(MixerCmd::SetPaused(true)).is_ok());
                let mut ramp = vec![0.0_f32; 10_000 * 2];
                mixer.process(&mut ramp);
            } else if gen_id == 9 {
                assert!(cmd_tx.try_push(MixerCmd::SetPaused(false)).is_ok());
            }

            assert!(
                cmd_tx
                    .try_push(MixerCmd::BeginFadeOutOthers {
                        keep_generation: gen_id,
                        fade_out_ms: MANUAL_SKIP_FADE_MS,
                    })
                    .is_ok()
            );

            let rb = HeapRb::<f32>::new(PCM_RINGBUF_SAMPLES);
            let (mut prod, cons) = rb.split();
            let seed = vec![0.25_f32; 4800 * 2];
            let _ = prod.push_slice(&seed);
            let eof = Arc::new(AtomicBool::new(false));
            let voice = Box::new(Voice::new(gen_id, cons, eof, 0, 120_000));

            assert!(
                cmd_tx
                    .try_push(MixerCmd::AddVoice {
                        voice,
                        fade_in_ms: MANUAL_SKIP_FADE_MS,
                    })
                    .is_ok()
            );
            producers.push(prod);

            let mut block = vec![0.0_f32; 3840 * 2];
            mixer.process(&mut block);

            if gen_id == 5 {
                let mem_gen5 = read_process_memory_mb();
                eprintln!(
                    "Gen 5 memory: WS={:.2} MB, PrivateCommit={:.2} MB (before WS={:.2} MB, Commit={:.2} MB)",
                    mem_gen5.working_set_mb,
                    mem_gen5.private_commit_mb,
                    mem_before.working_set_mb,
                    mem_before.private_commit_mb,
                );
            }
        }

        let mut settle = vec![0.0_f32; (rate as usize / 2) * 2];
        mixer.process(&mut settle);

        assert_eq!(telemetry.active_voice_count.load(Ordering::Relaxed), 1);
        assert_eq!(telemetry.active_generation.load(Ordering::Relaxed), 10);

        for (idx, prod) in producers[..9].iter().enumerate() {
            assert!(
                !prod.read_is_held(),
                "Gen {} ring buffer leaked (consumer still held)",
                idx + 1
            );
        }
        assert!(producers[9].read_is_held(), "Gen 10 should still be active");

        assert!(
            cmd_tx
                .try_push(MixerCmd::StopAll { fade_out_ms: 20 })
                .is_ok()
        );
        mixer.process(&mut settle);
        assert_eq!(telemetry.active_voice_count.load(Ordering::Relaxed), 0);
        assert!(
            !producers[9].read_is_held(),
            "Gen 10 ring buffer must drop once Voices reaches 0"
        );
    }

    #[test]
    fn leading_silence_trimmer_skips_sub_60dbfs_and_caps_at_max_trim() {
        let rate = 48_000u32;

        // 1. 600 ms of -66 dBFS digital silence (0.0005 < -45 dBFS) + 400 ms of -33 dBFS intro (>= -45 dBFS)
        let silent_frames = (rate as usize * 600) / 1000;
        let tone_frames = (rate as usize * 400) / 1000;
        let total_frames = silent_frames + tone_frames;

        let rb = HeapRb::<f32>::new(total_frames * 2 + 16);
        let (mut prod, cons) = rb.split();
        let mut pcm = Vec::with_capacity(total_frames * 2);
        for _ in 0..silent_frames {
            pcm.push(0.0005_f32);
            pcm.push(-0.0005_f32);
        }
        for i in 0..tone_frames {
            let s = ((TAU * 440.0 * ((i + 5) as f64)) / f64::from(rate)).sin() as f32 * 0.025;
            pcm.push(s);
            pcm.push(s);
        }
        assert_eq!(
            count_leading_silent_frames(&pcm, rate, MAX_LEADING_SILENCE_TRIM_MS),
            silent_frames
        );
        prod.push_slice(&pcm);

        let mut voice = Voice::new(1, cons, Arc::new(AtomicBool::new(true)), 0, 1_000);
        let (trimmed, hit) = voice.trim_buffered_leading_silence(
            rate,
            (u64::from(MAX_LEADING_SILENCE_TRIM_MS) * u64::from(rate)) / 1000,
        );
        assert!(hit);
        assert_eq!(trimmed, silent_frames as u64);
        assert_eq!(voice.start_offset_frames, silent_frames as u64);
        assert_eq!(voice.pcm_rx.occupied_len(), tone_frames * 2);

        let mut first_pair = [0.0_f32; 2];
        voice.pcm_rx.pop_slice(&mut first_pair);
        assert!(
            first_pair[0].abs() >= LEADING_SILENCE_THRESHOLD_LINEAR,
            "first post-trim frame must be >= -45 dBFS, got {}",
            first_pair[0]
        );

        // 2. 3,200 ms of pure -70 dBFS quiet hum caps strictly at MAX_LEADING_SILENCE_TRIM_MS (2,500 ms)
        let long_silent_frames = (rate as usize * 3_200) / 1000;
        let max_trim_frames = (rate as usize * MAX_LEADING_SILENCE_TRIM_MS as usize) / 1000;
        let rb2 = HeapRb::<f32>::new(long_silent_frames * 2 + 16);
        let (mut prod2, cons2) = rb2.split();
        let quiet = vec![0.0003_f32; long_silent_frames * 2];
        assert_eq!(
            count_leading_silent_frames(&quiet, rate, MAX_LEADING_SILENCE_TRIM_MS),
            max_trim_frames
        );
        prod2.push_slice(&quiet);

        let mut voice2 = Voice::new(2, cons2, Arc::new(AtomicBool::new(true)), 0, 3_200);
        let trimmed2 = voice2.skip_leading_silence(rate, MAX_LEADING_SILENCE_TRIM_MS);
        assert_eq!(trimmed2, max_trim_frames as u64);
        assert_eq!(voice2.start_offset_frames, max_trim_frames as u64);
        assert_eq!(
            voice2.pcm_rx.occupied_len(),
            (long_silent_frames - max_trim_frames) * 2
        );
    }

    #[test]
    fn mixer_keeps_unity_gain_without_loudness_pumping_and_bypasses_limiter_for_single_voice() {
        let rate = 48_000u32;
        let cmd_rb = HeapRb::<MixerCmd>::new(16);
        let (mut tx, rx) = cmd_rb.split();
        let tel = Arc::new(MixerTelemetry::new());
        let mut mixer = MultiVoiceMixer::new(rate, rx, Arc::clone(&tel), 1.0);

        // 1. Single voice at 100% volume with 0.99 amplitude passes bit-clean without -1 dBFS squashing.
        let v_hot = make_sine_voice(1, rate, rate as usize * 2, 1_000.0, 0.99);
        assert!(tx.try_push(MixerCmd::AddVoice { voice: v_hot, fade_in_ms: 0 }).is_ok());
        let mut out = vec![0.0_f32; 4_800 * 2];
        mixer.process(&mut out);
        let peak = out.iter().fold(0.0_f32, |m, &s| m.max(s.abs()));
        assert!(
            peak > 0.985,
            "single-voice unity gain must bypass -1 dBFS limiter (got peak={peak})"
        );

        // 2. AutoMixTo into a quieter incoming track (0.1) stays strictly at unity (no +/-6 dB pumping).
        let v_in = make_sine_voice(2, rate, rate as usize * 3, 1_000.0, 0.1);
        assert!(
            tx.try_push(MixerCmd::AutoMixTo {
                voice: v_in,
                crossfade_ms: 200,
                style: CrossfadeStyle::Smooth,
                loudness_match: true,
            })
            .is_ok()
        );
        let mut xfade = vec![0.0_f32; ((rate as usize * 250) / 1000) * 2];
        mixer.process(&mut xfade);
        let mut steady = vec![0.0_f32; 4_800 * 2];
        mixer.process(&mut steady);
        let rms_in = (steady
            .as_chunks::<2>()
            .0
            .iter()
            .map(|f| f64::from(f[0]) * f64::from(f[0]))
            .sum::<f64>()
            / 4_800.0)
            .sqrt() as f32;
        let expected_in = 0.1 / 2.0_f32.sqrt();
        assert!(
            (rms_in - expected_in).abs() < 0.002,
            "expected transparent unity RMS {expected_in}, got {rms_in}"
        );
    }

    #[test]
    fn bidirectional_seek_200ms_crossfade_sample_continuity_zero_click() {
        let rate = 48_000u32;
        let (mut tx, rx) = HeapRb::<MixerCmd>::new(32).split();
        let tel = Arc::new(MixerTelemetry::new());
        let mut mixer = MultiVoiceMixer::new(rate, rx, Arc::clone(&tel), 1.0);
        assert_eq!(SEEK_CROSSFADE_MS, 200, "seek crossfade must be ~200ms");

        // Start playing positive DC (+0.65) -> forward seek to negative DC (-0.65) -> rapid backward seek back to +0.65.
        let v1 = make_dc_voice(1, rate as usize * 2, 0.65);
        assert!(tx.try_push(MixerCmd::AddVoice { voice: v1, fade_in_ms: 0 }).is_ok());
        let mut warm = vec![0.0_f32; 1_024 * 2];
        mixer.process(&mut warm);
        let mut prev_l = warm[warm.len() - 2];
        let mut max_step = 0.0_f32;

        // Forward seek (Gen 2): opposite polarity worst-case click stress test over full 200 ms overlap.
        let v_fwd = make_dc_voice(2, rate as usize * 2, -0.65);
        assert!(
            tx.try_push(MixerCmd::AutoMixTo {
                voice: v_fwd,
                crossfade_ms: SEEK_CROSSFADE_MS,
                style: CrossfadeStyle::Smooth,
                loudness_match: false,
            })
            .is_ok()
        );
        let seek_frames = (rate as usize * SEEK_CROSSFADE_MS as usize) / 1000;
        let mut fwd_half = vec![0.0_f32; (seek_frames / 2) * 2];
        mixer.process(&mut fwd_half);
        assert_eq!(
            tel.active_voice_count.load(Ordering::Relaxed),
            2,
            "pre-seek voice must remain alive halfway through 200 ms seek crossfade"
        );
        for frame in fwd_half.as_chunks::<2>().0 {
            max_step = max_step.max((frame[0] - prev_l).abs());
            prev_l = frame[0];
        }

        // Rapid consecutive backward seek mid-fade (Gen 3): must accelerate Gen 1 tail and overlap Gen 2 -> Gen 3 with zero pop.
        let v_bwd = make_dc_voice(3, rate as usize * 2, 0.65);
        assert!(
            tx.try_push(MixerCmd::AutoMixTo {
                voice: v_bwd,
                crossfade_ms: SEEK_CROSSFADE_MS,
                style: CrossfadeStyle::Smooth,
                loudness_match: false,
            })
            .is_ok()
        );
        let mut bwd_settle = vec![0.0_f32; (seek_frames + 960) * 2];
        mixer.process(&mut bwd_settle);
        for frame in bwd_settle.as_chunks::<2>().0 {
            max_step = max_step.max((frame[0] - prev_l).abs());
            prev_l = frame[0];
        }

        assert!(
            max_step < 0.01,
            "step discontinuity/click during bidirectional 200 ms rapid seek: max_step={max_step}"
        );
        assert_eq!(tel.active_voice_count.load(Ordering::Relaxed), 1);
        assert_eq!(tel.active_generation.load(Ordering::Relaxed), 3);
        assert!((bwd_settle[bwd_settle.len() - 2] - 0.65).abs() < 1e-4);
    }

    #[test]
    fn limiter_ceiling_and_mandatory_20ms_floor_at_zero_crossfade() {
        use crate::audio::limiter::CEILING;

        let rate = 48_000u32;
        let cmd_rb = HeapRb::<MixerCmd>::new(16);
        let (mut tx, rx) = cmd_rb.split();
        let tel = Arc::new(MixerTelemetry::new());
        let mut mixer = MultiVoiceMixer::new(rate, rx, Arc::clone(&tel), 1.0);

        // 1. Overlapping hot voices (> 1.0 peak sum) are cleanly limited at -1 dBFS (0.891)
        let v_hot1 = make_dc_voice(1, rate as usize, 0.85);
        let v_hot2 = make_dc_voice(2, rate as usize, 0.85);
        assert!(tx.try_push(MixerCmd::AddVoice { voice: v_hot1, fade_in_ms: 0 }).is_ok());
        assert!(tx.try_push(MixerCmd::AddVoice { voice: v_hot2, fade_in_ms: 0 }).is_ok());
        let mut hot_out = vec![0.0_f32; 4_800 * 2];
        mixer.process(&mut hot_out);
        let max_peak = hot_out.iter().fold(0.0_f32, |acc, &s| acc.max(s.abs()));
        assert!(
            max_peak <= CEILING + 1e-6 && max_peak > 0.80,
            "expected limiter ceiling <= {CEILING}, got max_peak={max_peak}"
        );

        // 2. Mandatory 20 ms ramp floor on CrossfadeTo / AutoMixTo even when crossfade_ms == 0.
        let cmd_rb_f = HeapRb::<MixerCmd>::new(16);
        let (mut tx_f, rx_f) = cmd_rb_f.split();
        let tel_f = Arc::new(MixerTelemetry::new());
        let mut mixer_f = MultiVoiceMixer::new(rate, rx_f, Arc::clone(&tel_f), 1.0);
        let latency = mixer_f.limiter.lookahead_frames();

        let v1 = make_dc_voice(1, rate as usize, 0.7);
        assert!(tx_f.try_push(MixerCmd::AddVoice { voice: v1, fade_in_ms: 0 }).is_ok());
        let mut steady = vec![0.0_f32; 480 * 2];
        mixer_f.process(&mut steady);

        // Opposite-polarity DC (-0.7) with crossfade_ms = 0 must still ramp over >= 20 ms!
        let v2 = make_dc_voice(2, rate as usize, -0.7);
        assert!(
            tx_f.try_push(MixerCmd::AutoMixTo {
                voice: v2,
                crossfade_ms: 0,
                style: CrossfadeStyle::Smooth,
                loudness_match: false,
            })
            .is_ok()
        );

        let floor_frames = (rate as usize * MICRO_RAMP_MS as usize) / 1000;
        let mut xfade = vec![0.0_f32; (floor_frames + latency + 240) * 2];
        mixer_f.process(&mut xfade);

        let mut prev_l = 0.7_f32;
        let mut max_step = 0.0_f32;
        for frame in xfade.as_chunks::<2>().0 {
            max_step = max_step.max((frame[0] - prev_l).abs());
            prev_l = frame[0];
        }
        assert!(
            max_step < 0.01,
            "hard cut detected at crossfade_ms=0 (mandatory 20ms floor failed): max_step={max_step}"
        );
        assert!((xfade[xfade.len() - 2] + 0.7).abs() < 1e-4);

        // 3. While fully paused, crossfade_ms = 0 uses 0 fade frames.
        assert!(tx_f.try_push(MixerCmd::SetPaused(true)).is_ok());
        let mut pause_buf = vec![0.0_f32; ((rate as usize * 250) / 1000) * 2];
        mixer_f.process(&mut pause_buf);
        let v3 = make_dc_voice(3, rate as usize, 0.5);
        assert!(
            tx_f.try_push(MixerCmd::CrossfadeTo {
                voice: v3,
                crossfade_ms: 0,
            })
            .is_ok()
        );
        let mut paused_tick = vec![0.0_f32; 64 * 2];
        mixer_f.process(&mut paused_tick);
        assert_eq!(tel_f.active_voice_count.load(Ordering::Relaxed), 1);
        assert_eq!(tel_f.active_generation.load(Ordering::Relaxed), 3);

        // 4. Non-EOF underrun micro-decay + 2 ms recovery fade avoids hard step clicks.
        let cmd_rb2 = HeapRb::<MixerCmd>::new(8);
        let (mut tx2, rx2) = cmd_rb2.split();
        let tel2 = Arc::new(MixerTelemetry::new());
        let mut mixer2 = MultiVoiceMixer::new(rate, rx2, tel2, 1.0);

        let rb_u = HeapRb::<f32>::new(4_096);
        let (mut prod_u, cons_u) = rb_u.split();
        prod_u.push_slice(&vec![0.6_f32; 480 * 2]);
        let eof_u = Arc::new(AtomicBool::new(false));
        let vu = Box::new(Voice::new(1, cons_u, Arc::clone(&eof_u), 0, 1_000));
        assert!(tx2.try_push(MixerCmd::AddVoice { voice: vu, fade_in_ms: 0 }).is_ok());

        let mut u_out = vec![0.0_f32; 720 * 2]; // 480 valid + 240 underrun frames (5 ms)
        mixer2.process(&mut u_out);
        prod_u.push_slice(&vec![0.6_f32; 480 * 2]);
        let mut u_rec = vec![0.0_f32; 480 * 2];
        mixer2.process(&mut u_rec);

        let lat2 = mixer2.limiter.lookahead_frames();
        let combined: Vec<f32> = u_out.iter().chain(u_rec.iter()).copied().collect();
        let mut prev_u = combined[lat2 * 2];
        let mut max_u_step = 0.0_f32;
        for frame in combined.as_chunks::<2>().0.iter().skip(lat2) {
            max_u_step = max_u_step.max((frame[0] - prev_u).abs());
            prev_u = frame[0];
        }
        assert!(
            max_u_step < 0.06,
            "underrun decay/recovery produced click: max_step={max_u_step}"
        );
    }

    #[test]
    fn leading_silence_hysteresis_rejects_single_sample_click_and_snaps_zero_crossing() {
        let rate = 48_000u32;

        // 200 ms of -66 dBFS noise (< -60 dBFS) with an isolated full-scale 0.90 1-sample click at 50 ms,
        // followed by a gentle ramp crossing zero (-0.0004 -> 0.0 -> +0.003 -> +0.008 -> tone).
        let pre_frames = (rate as usize * 200) / 1000; // 9,600 frames
        let click_frame = (rate as usize * 50) / 1000; // 2,400
        let tone_frames = (rate as usize * 200) / 1000;

        let mut pcm = Vec::with_capacity((pre_frames + 4 + tone_frames) * 2);
        for f in 0..pre_frames {
            let s = if f == click_frame {
                0.90_f32
            } else if f + 1 == pre_frames {
                -0.0004_f32
            } else {
                0.0005_f32
            };
            pcm.push(s);
            pcm.push(s);
        }
        // Zero-crossing right at `pre_frames`: 0.0 -> +0.003 -> +0.008 -> sustained 440 Hz @ 0.25.
        for &ramp in &[0.0_f32, 0.003, 0.008] {
            pcm.push(ramp);
            pcm.push(ramp);
        }
        for i in 0..tone_frames {
            let s = ((TAU * 440.0 * ((i + 3) as f64)) / f64::from(rate)).sin() as f32 * 0.25;
            pcm.push(s);
            pcm.push(s);
        }

        let rb = HeapRb::<f32>::new(pcm.len() + 16);
        let (mut prod, cons) = rb.split();
        prod.push_slice(&pcm);

        let mut voice = Voice::new(1, cons, Arc::new(AtomicBool::new(true)), 0, 500);
        let (trimmed, hit) = voice.trim_buffered_leading_silence(rate, 120_000);
        assert!(hit);
        // Must ignore the 0.90 click at frame 2,400 and snap backward to zero-crossing at `pre_frames`!
        assert_eq!(
            trimmed, pre_frames as u64,
            "expected trim past click to zero-crossing {pre_frames}, got {trimmed}"
        );

        let mut first_pair = [0.0_f32; 2];
        voice.pcm_rx.pop_slice(&mut first_pair);
        assert!(
            first_pair[0].abs() < 1e-6,
            "expected zero-crossing frame 0.0 after snap, got {}",
            first_pair[0]
        );
    }

    #[test]
    fn rms_level_bits_smooths_with_attack_release_and_decays_to_zero_when_paused() {
        let rate = 48_000u32;
        let cmd_rb = HeapRb::<MixerCmd>::new(8);
        let (mut cmd_tx, cmd_rx) = cmd_rb.split();
        let telemetry = Arc::new(MixerTelemetry::new());
        let mut mixer = MultiVoiceMixer::new(rate, cmd_rx, Arc::clone(&telemetry), 1.0);

        let rb = HeapRb::<f32>::new(40_000);
        let (mut prod, cons) = rb.split();
        // 1024 stereo frames = 2048 samples at amplitude 0.5 -> window RMS = 0.5 -> 0.5 * 0.6 = 0.30.
        prod.push_slice(&vec![0.5_f32; 4096 * 2]);
        let voice = Box::new(Voice::new(1, cons, Arc::new(AtomicBool::new(false)), 0, 10_000));
        assert!(cmd_tx.try_push(MixerCmd::AddVoice { voice, fade_in_ms: 0 }).is_ok());

        let mut out = vec![0.0_f32; 1024 * 2];
        mixer.process(&mut out);
        let after_first_attack = f32::from_bits(telemetry.level_bits.load(Ordering::Relaxed));
        assert!(
            (after_first_attack - 0.3).abs() < 0.02,
            "expected ~0.30 (0.5 * 0.6 attack), got {after_first_attack}"
        );

        mixer.process(&mut out);
        let after_second_attack = f32::from_bits(telemetry.level_bits.load(Ordering::Relaxed));
        assert!(after_second_attack > after_first_attack && after_second_attack <= 0.5);

        // Pause -> ramp down -> release decays slowly (0.08) then reaches 0.0.
        assert!(cmd_tx.try_push(MixerCmd::SetPaused(true)).is_ok());
        let mut pause_fade = vec![0.0_f32; 12_000 * 2];
        mixer.process(&mut pause_fade);
        let decaying = f32::from_bits(telemetry.level_bits.load(Ordering::Relaxed));
        assert!(decaying < after_second_attack);

        let mut silent = vec![0.0_f32; 1024 * 2];
        for _ in 0..160 {
            mixer.process(&mut silent);
        }
        assert_eq!(
            f32::from_bits(telemetry.level_bits.load(Ordering::Relaxed)),
            0.0,
            "RMS level must decay cleanly to 0.0 when paused"
        );

        // Unpause with audio, then verify `pause_immediately` zeros `level_bits` immediately.
        assert!(cmd_tx.try_push(MixerCmd::SetPaused(false)).is_ok());
        prod.push_slice(&vec![0.5_f32; 4096 * 2]);
        let mut resume_buf = vec![0.0_f32; 12_000 * 2];
        mixer.process(&mut resume_buf);
        assert!(f32::from_bits(telemetry.level_bits.load(Ordering::Relaxed)) > 0.0);
        mixer.pause_immediately();
        assert_eq!(f32::from_bits(telemetry.level_bits.load(Ordering::Relaxed)), 0.0);
    }

    fn make_kick_pcm(
        sample_rate: u32,
        duration_ms: usize,
        period_ms: usize,
        first_kick_ms: usize,
        amp: f32,
    ) -> Vec<f32> {
        let total_frames = (sample_rate as usize * duration_ms) / 1000;
        let period_frames = (sample_rate as usize * period_ms) / 1000;
        let first_frames = (sample_rate as usize * first_kick_ms) / 1000;
        let kick_len_frames = (sample_rate as usize * 70) / 1000;
        let mut pcm = Vec::with_capacity(total_frames * 2);
        for f in 0..total_frames {
            let s = if f >= first_frames && period_frames > 0 {
                let phase = (f - first_frames) % period_frames;
                if phase < kick_len_frames {
                    let t = phase as f64 / f64::from(sample_rate);
                    let env = (-t * 35.0).exp() as f32;
                    let tone = (TAU * 75.0 * t).sin() as f32;
                    tone * env * amp
                } else {
                    0.0
                }
            } else {
                0.0
            };
            pcm.push(s);
            pcm.push(s);
        }
        pcm
    }

    #[test]
    fn hold_until_ready_keeps_deck_a_at_unity_until_deck_b_arrives_and_rapid_skip_cancels_cleanly() {
        use ringbuf::traits::Observer;

        let rate = 48_000u32;
        let (mut cmd_tx, cmd_rx) = HeapRb::<MixerCmd>::new(32).split();
        let telemetry = Arc::new(MixerTelemetry::new());
        let mut mixer = MultiVoiceMixer::new(rate, cmd_rx, Arc::clone(&telemetry), 1.0);

        // Deck A steady at 0.6.
        let (mut prod_a, cons_a) = HeapRb::<f32>::new(rate as usize * 4 * 2 + 16).split();
        prod_a.push_slice(&vec![0.6_f32; rate as usize * 4 * 2]);
        let voice_a = Box::new(Voice::new(1, cons_a, Arc::new(AtomicBool::new(false)), 0, 4_000));
        assert!(
            cmd_tx
                .try_push(MixerCmd::AddVoice {
                    voice: voice_a,
                    fade_in_ms: 0,
                })
                .is_ok()
        );
        let mut warm = vec![0.0_f32; (rate as usize * 50 / 1000) * 2];
        mixer.process(&mut warm);

        // 1. Push unprimed Deck B (0 PCM buffered, not EOF): Deck A must stay at 100% unity gain!
        let (prod_b, cons_b) = HeapRb::<f32>::new(rate as usize * 3 * 2 + 16).split();
        let voice_b = Box::new(Voice::new(2, cons_b, Arc::new(AtomicBool::new(false)), 0, 3_000));
        assert!(
            cmd_tx
                .try_push(MixerCmd::AutoMixTo {
                    voice: voice_b,
                    crossfade_ms: 4_000,
                    style: CrossfadeStyle::AutoDj,
                    loudness_match: false,
                })
                .is_ok()
        );

        let mut wait_buf = vec![0.0_f32; (rate as usize * 250 / 1000) * 2];
        mixer.process(&mut wait_buf);
        for (i, frame) in wait_buf.as_chunks::<2>().0.iter().enumerate() {
            assert!(
                (frame[0] - 0.6).abs() < 1e-5,
                "Deck A dipped while holding for unprimed Deck B at frame {i}: {}",
                frame[0]
            );
        }
        assert_eq!(telemetry.active_voice_count.load(Ordering::Relaxed), 1);
        assert!(!telemetry.is_crossfading.load(Ordering::Relaxed));
        assert_eq!(telemetry.active_generation.load(Ordering::Relaxed), 1);

        // 2. Rapid skip while Deck B is still pending -> Deck B cancels & drops immediately,
        //    Deck C enters with snappy RAPID_SKIP_CROSSFADE_MS (250 ms) cut.
        let (mut prod_c, cons_c) = HeapRb::<f32>::new(rate as usize * 2 * 2 + 16).split();
        prod_c.push_slice(&vec![0.5_f32; rate as usize * 2 * 2]);
        let voice_c = Box::new(Voice::new(3, cons_c, Arc::new(AtomicBool::new(false)), 0, 2_000));
        assert!(
            cmd_tx
                .try_push(MixerCmd::AutoMixTo {
                    voice: voice_c,
                    crossfade_ms: RAPID_SKIP_CROSSFADE_MS,
                    style: CrossfadeStyle::Smooth,
                    loudness_match: false,
                })
                .is_ok()
        );
        let mut quick_start = vec![0.0_f32; (rate as usize * 20 / 1000) * 2];
        mixer.process(&mut quick_start);
        assert!(
            !prod_b.read_is_held(),
            "superseded pending Deck B must drop immediately on rapid skip"
        );
        assert_eq!(telemetry.active_voice_count.load(Ordering::Relaxed), 2);
        assert!(telemetry.is_crossfading.load(Ordering::Relaxed));
        assert_eq!(telemetry.active_generation.load(Ordering::Relaxed), 3);

        // Finish 750 ms rapid crossfade -> Deck A drops cleanly, Deck C plays steady at 0.5.
        let mut quick_finish =
            vec![0.0_f32; (rate as usize * (RAPID_SKIP_CROSSFADE_MS as usize + 20) / 1000) * 2];
        mixer.process(&mut quick_finish);
        assert!(!prod_a.read_is_held(), "Deck A must drop after rapid skip crossfade");
        assert_eq!(telemetry.active_voice_count.load(Ordering::Relaxed), 1);
        assert!(!telemetry.is_crossfading.load(Ordering::Relaxed));
        assert!((quick_finish[quick_finish.len() - 2] - 0.5).abs() < 1e-4);

        // 3. Now push unprimed Deck D, hold Deck C at unity, then supply PCM -> immediate crossfade!
        let (mut prod_d, cons_d) = HeapRb::<f32>::new(rate as usize * 2 * 2 + 16).split();
        let voice_d = Box::new(Voice::new(4, cons_d, Arc::new(AtomicBool::new(false)), 0, 2_000));
        assert!(
            cmd_tx
                .try_push(MixerCmd::AutoMixTo {
                    voice: voice_d,
                    crossfade_ms: 400,
                    style: CrossfadeStyle::Smooth,
                    loudness_match: false,
                })
                .is_ok()
        );
        let mut hold_c = vec![0.0_f32; (rate as usize * 150 / 1000) * 2];
        mixer.process(&mut hold_c);
        for frame in hold_c.as_chunks::<2>().0 {
            assert!((frame[0] - 0.5).abs() < 1e-4);
        }
        assert_eq!(telemetry.active_voice_count.load(Ordering::Relaxed), 1);

        // Deck D produces first PCM frames -> crossfade begins on the very next block!
        prod_d.push_slice(&vec![0.5_f32; rate as usize * 2]);
        let mut enter_d = vec![0.0_f32; (rate as usize * 30 / 1000) * 2];
        mixer.process(&mut enter_d);
        assert_eq!(telemetry.active_voice_count.load(Ordering::Relaxed), 2);
        assert!(telemetry.is_crossfading.load(Ordering::Relaxed));
        assert_eq!(telemetry.active_generation.load(Ordering::Relaxed), 4);
        drop(prod_b);
    }

    #[test]
    fn leading_silence_trim_skips_sub_45dbfs_and_respects_max_skip_bound() {
        let rate = 48_000u32;
        assert!((LEADING_SILENCE_THRESHOLD_DBFS - (-45.0)).abs() < 1e-6);
        assert!(
            (LEADING_SILENCE_THRESHOLD_LINEAR - 10.0_f32.powf(-45.0 / 20.0)).abs() < 1e-6,
            "linear threshold must match -45 dBFS"
        );

        // 500 ms of -50 dBFS near-silence (0.0031 < -45 dBFS = 0.00562) + 300 ms of -30 dBFS tone (0.032).
        let silent_frames = (rate as usize * 500) / 1000;
        let tone_frames = (rate as usize * 300) / 1000;
        let mut pcm = Vec::with_capacity((silent_frames + tone_frames) * 2);
        for _ in 0..silent_frames {
            pcm.push(0.0031_f32);
            pcm.push(-0.0031_f32);
        }
        for i in 0..tone_frames {
            let s = ((TAU * 440.0 * ((i + 5) as f64)) / f64::from(rate)).sin() as f32 * 0.032;
            pcm.push(s);
            pcm.push(s);
        }
        let trimmed = count_leading_silent_frames(&pcm, rate, MAX_LEADING_SILENCE_TRIM_MS);
        assert_eq!(
            trimmed, silent_frames,
            "must trim -50 dBFS (< -45 dBFS) leading dead air"
        );

        // 4,000 ms of -48 dBFS quiet ambient hum caps strictly at MAX_LEADING_SILENCE_TRIM_MS (2,500 ms).
        let ambient_frames = (rate as usize * 4_000) / 1000;
        let max_trim_frames = (rate as usize * MAX_LEADING_SILENCE_TRIM_MS as usize) / 1000;
        let quiet_ambient = vec![0.004_f32; ambient_frames * 2];
        assert_eq!(
            count_leading_silent_frames(&quiet_ambient, rate, MAX_LEADING_SILENCE_TRIM_MS),
            max_trim_frames,
            "quiet ambient track must never skip past 2.5s safety bound"
        );
    }

    #[test]
    fn auto_dj_kick_onset_phase_alignment_aligns_periodic_kicks_and_bypasses_ambient() {
        let rate = 48_000u32;
        let max_align_frames = (u64::from(AUTO_DJ_MAX_ALIGN_DELAY_MS) * u64::from(rate)) / 1000;

        // 1. Direct phase math check: bounded strictly within 0..=min(450 ms, period).
        let p500 = (500 * u64::from(rate)) / 1000;
        let d_exact = compute_kick_alignment_delay_frames(
            (300 * u64::from(rate)) / 1000,
            p500,
            (100 * u64::from(rate)) / 1000,
            max_align_frames,
        );
        assert_eq!(d_exact, (200 * u64::from(rate)) / 1000);
        let p650 = (650 * u64::from(rate)) / 1000;
        for next_ms in (0..650).step_by(25) {
            for b_ms in (0..650).step_by(50) {
                let d = compute_kick_alignment_delay_frames(
                    (next_ms * u64::from(rate)) / 1000,
                    p650,
                    (b_ms * u64::from(rate)) / 1000,
                    max_align_frames,
                );
                assert!(d <= max_align_frames && d <= p650);
            }
        }

        // 2. End-to-end periodic kick alignment:
        //    Deck A: 120 BPM (500 ms period), kicks at 0, 500, 1000, 1500, 2000... ms.
        //    Advance Deck A to 1,750 ms (next kick at 2,000 ms => ~250 ms away).
        //    Deck B: 120 BPM (500 ms period), first kick right at 0 ms (post-silence-trim).
        //    Mixer must hold Deck A at unity for ~250 ms (within 0..=450 ms), then enter Deck B on beat!
        let (mut cmd_tx, cmd_rx) = HeapRb::<MixerCmd>::new(16).split();
        let telemetry = Arc::new(MixerTelemetry::new());
        let mut mixer = MultiVoiceMixer::new(rate, cmd_rx, Arc::clone(&telemetry), 1.0);

        let pcm_a = make_kick_pcm(rate, 7_000, 500, 0, 0.75);
        let (mut prod_a, cons_a) = HeapRb::<f32>::new(pcm_a.len() + 16).split();
        prod_a.push_slice(&pcm_a);
        let voice_a = Box::new(Voice::new(1, cons_a, Arc::new(AtomicBool::new(true)), 0, 7_000));
        assert!(cmd_tx.try_push(MixerCmd::AddVoice { voice: voice_a, fade_in_ms: 0 }).is_ok());

        let mut pre_a = vec![0.0_f32; (rate as usize * 1_750 / 1000) * 2];
        mixer.process(&mut pre_a);
        assert_eq!(telemetry.active_voice_count.load(Ordering::Relaxed), 1);

        let pcm_b = make_kick_pcm(rate, 6_000, 500, 0, 0.75);
        let (mut prod_b, cons_b) = HeapRb::<f32>::new(pcm_b.len() + 16).split();
        prod_b.push_slice(&pcm_b);
        let voice_b = Box::new(Voice::new(2, cons_b, Arc::new(AtomicBool::new(true)), 0, 6_000));
        assert!(
            cmd_tx
                .try_push(MixerCmd::AutoMixTo {
                    voice: voice_b,
                    crossfade_ms: 4_500,
                    style: CrossfadeStyle::AutoDj,
                    loudness_match: false,
                })
                .is_ok()
        );

        // Step in 10 ms slices to measure exact alignment hold duration while Deck A plays at unity.
        let mut hold_ms = 0u32;
        let mut slice = vec![0.0_f32; (rate as usize * 10 / 1000) * 2];
        while hold_ms < 500 {
            mixer.process(&mut slice);
            if telemetry.active_voice_count.load(Ordering::Relaxed) >= 2 {
                break;
            }
            hold_ms += 10;
        }
        assert!(
            (180..=320).contains(&hold_ms),
            "expected ~250 ms kick alignment hold (0..=450 ms), got {hold_ms} ms"
        );
        assert!(telemetry.is_crossfading.load(Ordering::Relaxed));

        // Process the full 4.5s weave and confirm finite click-free output.
        let mut weave = vec![0.0_f32; (rate as usize * 4_600 / 1000) * 2];
        mixer.process(&mut weave);
        for f in weave.as_chunks::<2>().0 {
            assert!(f[0].is_finite() && f[1].is_finite());
        }
        assert_eq!(telemetry.active_voice_count.load(Ordering::Relaxed), 1);
        assert_eq!(telemetry.active_generation.load(Ordering::Relaxed), 2);

        // 3. Ambient / flat signal fallback -> MUST start immediately with 0 ms delay!
        let (mut cmd_tx2, cmd_rx2) = HeapRb::<MixerCmd>::new(16).split();
        let telemetry2 = Arc::new(MixerTelemetry::new());
        let mut mixer2 = MultiVoiceMixer::new(rate, cmd_rx2, Arc::clone(&telemetry2), 1.0);

        // Deck A = percussive 120 BPM kicks, Deck B = flat ambient 80 Hz drone.
        let (mut prod_a2, cons_a2) = HeapRb::<f32>::new(pcm_a.len() + 16).split();
        prod_a2.push_slice(&pcm_a);
        let voice_a2 = Box::new(Voice::new(1, cons_a2, Arc::new(AtomicBool::new(true)), 0, 7_000));
        assert!(cmd_tx2.try_push(MixerCmd::AddVoice { voice: voice_a2, fade_in_ms: 0 }).is_ok());
        mixer2.process(&mut pre_a);

        let ambient_b = make_sine_voice(2, rate, rate as usize * 3, 80.0, 0.25);
        assert!(
            ambient_b.detect_initial_kick_onset(rate).is_none(),
            "flat ambient drone must not trigger false kick onset"
        );
        assert!(
            cmd_tx2
                .try_push(MixerCmd::AutoMixTo {
                    voice: ambient_b,
                    crossfade_ms: 4_500,
                    style: CrossfadeStyle::AutoDj,
                    loudness_match: false,
                })
                .is_ok()
        );
        let mut first_block = vec![0.0_f32; 480 * 2];
        mixer2.process(&mut first_block);
        assert_eq!(
            telemetry2.active_voice_count.load(Ordering::Relaxed),
            2,
            "ambient incoming track must start immediately with 0 ms alignment delay"
        );
        assert!(telemetry2.is_crossfading.load(Ordering::Relaxed));
    }

    #[test]
    fn stacked_fade_with_low_outgoing_rms_ramps_past_the_declick() {
        let mut voice = make_dc_voice(1, 1, 0.6);
        let total_frames = u64::from(RAPID_SKIP_CROSSFADE_MS) * 48;
        let declick_frames = u64::from(STACKED_DECLICK_MS) * 48;
        let mut gain = |elapsed_frames, out_rms| {
            voice.fade = VoiceFadeState::EqualPowerFadeIn {
                elapsed_frames,
                total_frames,
                out_rms,
                declick_frames,
            };
            voice.current_gain()
        };
        for out_rms in [0.0, 0.2] {
            assert_eq!(gain(0, out_rms), 0.0);
            let at_declick = gain(declick_frames, out_rms);
            assert!(at_declick < 0.05, "gain at 10 ms jumped to {at_declick}");
            assert!((at_declick - gain(declick_frames - 1, out_rms)).abs() < 0.001);
            let later = gain(declick_frames * 5, out_rms);
            assert!(later > at_declick && later < 0.3);
            assert!(gain(total_frames / 4, out_rms) > 0.95);
            assert!((gain(total_frames, out_rms) - 1.0).abs() < 1e-6);
        }
    }

    #[test]
    fn stacked_mid_fade_switch_a_to_b_to_c_keeps_smooth_crossfade_without_hard_cut() {
        let rate = 48_000u32;
        let (mut cmd_tx, cmd_rx) = HeapRb::<MixerCmd>::new(16).split();
        let telemetry = Arc::new(MixerTelemetry::new());
        let mut mixer = MultiVoiceMixer::new(rate, cmd_rx, Arc::clone(&telemetry), 1.0);

        // Track A steady at +0.6 DC.
        let voice_a = make_dc_voice(1, rate as usize * 4, 0.6);
        assert!(
            cmd_tx
                .try_push(MixerCmd::AddVoice {
                    voice: voice_a,
                    fade_in_ms: 0,
                })
                .is_ok()
        );
        let mut warm = vec![0.0_f32; (rate as usize * 50 / 1000) * 2];
        mixer.process(&mut warm);

        // Start a 2500 ms crossfade A -> B (-0.4 DC).
        let voice_b = make_dc_voice(2, rate as usize * 4, -0.4);
        assert!(
            cmd_tx
                .try_push(MixerCmd::AutoMixTo {
                    voice: voice_b,
                    crossfade_ms: 2_500,
                    style: CrossfadeStyle::Smooth,
                    loudness_match: false,
                })
                .is_ok()
        );

        // Advance only 100 ms into A -> B: Track A is still the dominant audible voice (~99% gain).
        let mut mid_ab = vec![0.0_f32; (rate as usize * 100 / 1000) * 2];
        mixer.process(&mut mid_ab);
        assert_eq!(telemetry.active_voice_count.load(Ordering::Relaxed), 2);
        assert!(telemetry.is_crossfading.load(Ordering::Relaxed));
        let mut prev_l = mid_ab[mid_ab.len() - 2];

        // Trigger Track C (+0.5 DC) mid-fade with equal-power stacked crossfade (550 ms).
        assert_eq!(RAPID_SKIP_CROSSFADE_MS, 550);
        let voice_c = make_dc_voice(3, rate as usize * 4, 0.5);
        assert!(
            cmd_tx
                .try_push(MixerCmd::AutoMixTo {
                    voice: voice_c,
                    crossfade_ms: RAPID_SKIP_CROSSFADE_MS,
                    style: CrossfadeStyle::Smooth,
                    loudness_match: false,
                })
                .is_ok()
        );

        // Step 250 ms into the 550 ms C transition:
        // Track A must STILL be smoothly fading out alongside B and C (3 concurrent voices, never hard-cut!).
        let mut first_250ms = vec![0.0_f32; (rate as usize * 250 / 1000) * 2];
        mixer.process(&mut first_250ms);
        assert_eq!(
            telemetry.active_voice_count.load(Ordering::Relaxed),
            3,
            "dominant outgoing Track A must continue smoothly fading across 550 ms RAPID_SKIP_CROSSFADE_MS alongside B and C"
        );
        assert!(telemetry.is_crossfading.load(Ordering::Relaxed));
        assert_eq!(telemetry.active_generation.load(Ordering::Relaxed), 3);

        // Complete the remaining 350 ms of the 550 ms crossfade and measure sample continuity.
        let mut rest = vec![0.0_f32; (rate as usize * 350 / 1000) * 2];
        mixer.process(&mut rest);

        let mut max_step = 0.0_f32;
        for frame in first_250ms
            .as_chunks::<2>()
            .0
            .iter()
            .chain(rest.as_chunks::<2>().0.iter())
        {
            max_step = max_step.max((frame[0] - prev_l).abs());
            prev_l = frame[0];
        }
        assert!(
            max_step < 0.005,
            "abrupt cut/click detected during stacked A -> B -> C mid-fade switch: max_step={max_step}"
        );
        assert_eq!(telemetry.active_voice_count.load(Ordering::Relaxed), 1);
        assert!(!telemetry.is_crossfading.load(Ordering::Relaxed));
        assert_eq!(telemetry.active_generation.load(Ordering::Relaxed), 3);
        assert!(
            (rest[rest.len() - 2] - 0.5).abs() < 1e-4,
            "Track C must settle cleanly at 0.5 after stacked crossfade, got {}",
            rest[rest.len() - 2]
        );
    }

    #[test]
    fn stacked_auto_dj_mid_fade_switch_a_to_b_to_c_preserves_3_voices_with_zero_bass_jump() {
        let rate = 48_000u32;
        let (mut cmd_tx, cmd_rx) = HeapRb::<MixerCmd>::new(16).split();
        let telemetry = Arc::new(MixerTelemetry::new());
        let mut mixer = MultiVoiceMixer::new(rate, cmd_rx, Arc::clone(&telemetry), 1.0);

        // Track A: bass-heavy 90 Hz sine; Track B: 110 Hz sine; Track C: 140 Hz sine.
        let voice_a = make_sine_voice(1, rate, rate as usize * 5, 90.0, 0.55);
        assert!(
            cmd_tx
                .try_push(MixerCmd::AddVoice {
                    voice: voice_a,
                    fade_in_ms: 0,
                })
                .is_ok()
        );
        let mut warm = vec![0.0_f32; (rate as usize * 100 / 1000) * 2];
        mixer.process(&mut warm);

        // Start a 3,000 ms AutoDj crossfade A -> B and advance 1,950 ms (x = 0.65, past bass swap
        // where A has bass=0.0, full=0.28 and B has bass=1.0, full=0.72 — maximum band divergence).
        let voice_b = make_sine_voice(2, rate, rate as usize * 5, 110.0, 0.55);
        assert!(
            cmd_tx
                .try_push(MixerCmd::AutoMixTo {
                    voice: voice_b,
                    crossfade_ms: 3_000,
                    style: CrossfadeStyle::AutoDj,
                    loudness_match: false,
                })
                .is_ok()
        );
        let mut mid_ab = vec![0.0_f32; (rate as usize * 1_950 / 1000) * 2];
        mixer.process(&mut mid_ab);
        assert_eq!(telemetry.active_voice_count.load(Ordering::Relaxed), 2);
        let mut prev_l = mid_ab[mid_ab.len() - 2];

        // Interrupt mid-AutoDj-swap with Track C using 550 ms Equal-Power stacked crossfade.
        let voice_c = make_sine_voice(3, rate, rate as usize * 4, 140.0, 0.55);
        assert!(
            cmd_tx
                .try_push(MixerCmd::AutoMixTo {
                    voice: voice_c,
                    crossfade_ms: RAPID_SKIP_CROSSFADE_MS,
                    style: CrossfadeStyle::Smooth,
                    loudness_match: false,
                })
                .is_ok()
        );

        let mut mid_abc = vec![0.0_f32; (rate as usize * 250 / 1000) * 2];
        mixer.process(&mut mid_abc);
        assert_eq!(
            telemetry.active_voice_count.load(Ordering::Relaxed),
            3,
            "AutoDj A + B and incoming C must coexist as 3 voices during 550 ms stacked fade"
        );

        let mut finish = vec![0.0_f32; (rate as usize * 350 / 1000) * 2];
        mixer.process(&mut finish);

        // 90/110/140 Hz sines at 0.55 amplitude have max per-sample delta <= ~0.015;
        // an abrupt LR4/bass-gain cut would produce a step >> 0.10.
        let mut max_step = 0.0_f32;
        for frame in mid_abc
            .as_chunks::<2>()
            .0
            .iter()
            .chain(finish.as_chunks::<2>().0.iter())
        {
            assert!(frame[0].is_finite() && frame[1].is_finite());
            max_step = max_step.max((frame[0] - prev_l).abs());
            prev_l = frame[0];
        }
        assert!(
            max_step < 0.03,
            "bass/amplitude discontinuity on AutoDj -> EqualPower stacked switch: max_step={max_step}"
        );
        assert_eq!(telemetry.active_voice_count.load(Ordering::Relaxed), 1);
        assert_eq!(telemetry.active_generation.load(Ordering::Relaxed), 3);
    }

    #[test]
    fn stacked_mid_fade_a_to_b_to_c_equal_power_flat_rms_and_hold_until_ready() {
        let rate = 48_000u32;
        let (mut cmd_tx, cmd_rx) = HeapRb::<MixerCmd>::new(16).split();
        let telemetry = Arc::new(MixerTelemetry::new());
        let mut mixer = MultiVoiceMixer::new(rate, cmd_rx, Arc::clone(&telemetry), 1.0);

        let amp = 0.45_f32;
        let steady_rms = amp / 2.0_f32.sqrt();

        // Three uncorrelated tones (mutually incommensurate frequencies) at equal steady RMS.
        let voice_a = make_sine_voice(1, rate, rate as usize * 5, 220.0, amp);
        assert!(
            cmd_tx
                .try_push(MixerCmd::AddVoice {
                    voice: voice_a,
                    fade_in_ms: 0,
                })
                .is_ok()
        );
        let mut warm = vec![0.0_f32; (rate as usize * 50 / 1000) * 2];
        mixer.process(&mut warm);

        // Start a 2500 ms A -> B crossfade and advance to its midpoint (1250 ms),
        // where the perceptual blend has gains of 0.9 for A and 0.1 for B.
        let voice_b = make_sine_voice(2, rate, rate as usize * 5, 337.0, amp);
        assert!(
            cmd_tx
                .try_push(MixerCmd::AutoMixTo {
                    voice: voice_b,
                    crossfade_ms: 2_500,
                    style: CrossfadeStyle::Smooth,
                    loudness_match: false,
                })
                .is_ok()
        );
        let mut to_mid = vec![0.0_f32; (rate as usize * 1_250 / 1000) * 2];
        mixer.process(&mut to_mid);
        assert_eq!(telemetry.active_voice_count.load(Ordering::Relaxed), 2);
        assert!(telemetry.is_crossfading.load(Ordering::Relaxed));

        // 1. Strict Hold-Until-Ready: push unprimed Track C (0 PCM buffered) and render 150 ms.
        //    Track A and B must NOT prematurely fade out before Track C has decoded PCM frames!
        let (mut prod_c, cons_c) = HeapRb::<f32>::new(rate as usize * 4 * 2 + 16).split();
        let voice_c = Box::new(Voice::new(3, cons_c, Arc::new(AtomicBool::new(false)), 0, 4_000));
        assert!(
            cmd_tx
                .try_push(MixerCmd::AutoMixTo {
                    voice: voice_c,
                    crossfade_ms: RAPID_SKIP_CROSSFADE_MS,
                    style: CrossfadeStyle::Smooth,
                    loudness_match: false,
                })
                .is_ok()
        );
        let mut hold_buf = vec![0.0_f32; (rate as usize * 150 / 1000) * 2];
        mixer.process(&mut hold_buf);
        assert_eq!(
            telemetry.active_voice_count.load(Ordering::Relaxed),
            2,
            "Hold-Until-Ready must keep Track A+B untouched while Track C has 0 PCM"
        );
        assert_eq!(telemetry.active_generation.load(Ordering::Relaxed), 2);
        let hold_rms = (hold_buf
            .as_chunks::<2>()
            .0
            .iter()
            .map(|f| f64::from(f[0]) * f64::from(f[0]))
            .sum::<f64>()
            / (hold_buf.len() as f64 / 2.0))
            .sqrt() as f32;
        assert!(
            hold_rms > steady_rms * 0.65,
            "Hold-Until-Ready volume sag while waiting for Track C PCM: hold_rms={hold_rms}"
        );

        // 2. Supply Track C PCM (523 Hz uncorrelated sine) -> equal-power 550 ms stacked crossfade commits!
        let c_frames = rate as usize * 3;
        let mut c_pcm = Vec::with_capacity(c_frames * 2);
        for i in 0..c_frames {
            let s = (2.0 * std::f64::consts::PI * 523.0 * (i as f64) / f64::from(rate)).sin()
                as f32
                * amp;
            c_pcm.push(s);
            c_pcm.push(s);
        }
        prod_c.push_slice(&c_pcm);

        let block_ms = 25usize;
        let block_frames = (rate as usize * block_ms) / 1000;
        let total_blocks = 26usize; // 650 ms (> 550 ms crossfade + 100 ms steady C)
        let mut prev_l = hold_buf[hold_buf.len() - 2];
        let mut max_step = 0.0_f32;
        let mut max_peak = 0.0_f32;
        let mut min_rms_db = f32::INFINITY;
        let mut max_rms_db = f32::NEG_INFINITY;
        let mut saw_three_voices = false;

        for b in 0..total_blocks {
            let mut block = vec![0.0_f32; block_frames * 2];
            mixer.process(&mut block);
            if b == 10 {
                // 250 ms into 550 ms stacked crossfade: A, B, and C all coexist on synchronized fade clock.
                assert_eq!(telemetry.active_voice_count.load(Ordering::Relaxed), 3);
                assert_eq!(telemetry.active_generation.load(Ordering::Relaxed), 3);
                saw_three_voices = true;
            }
            let mut energy = 0.0_f64;
            for frame in block.as_chunks::<2>().0 {
                assert!(frame[0].is_finite() && frame[1].is_finite());
                max_step = max_step.max((frame[0] - prev_l).abs());
                max_peak = max_peak.max(frame[0].abs().max(frame[1].abs()));
                prev_l = frame[0];
                energy += f64::from(frame[0]) * f64::from(frame[0]);
            }
            let rms = (energy / block_frames as f64).sqrt() as f32;
            let rms_db = 20.0 * (rms / steady_rms).max(1e-6).log10();
            min_rms_db = min_rms_db.min(rms_db);
            max_rms_db = max_rms_db.max(rms_db);
        }

        assert!(saw_three_voices);
        assert!(
            min_rms_db > -1.5,
            "volume valley > 1.5 dB during A -> B -> C equal-power crossfade: min_rms_db={min_rms_db:.2} dB"
        );
        assert!(
            max_rms_db < 1.5,
            "RMS overshoot > 1.5 dB during A -> B -> C equal-power crossfade: max_rms_db={max_rms_db:.2} dB"
        );
        assert!(
            max_peak <= 1.05,
            "clipping detected during A -> B -> C equal-power crossfade: max_peak={max_peak:.4}"
        );
        // Natural max per-sample delta of 523 Hz sine at 0.45 amp is ~0.031; click would exceed 0.08.
        assert!(
            max_step < 0.06,
            "sample discontinuity during A -> B -> C equal-power crossfade: max_step={max_step:.4}"
        );
        assert_eq!(telemetry.active_voice_count.load(Ordering::Relaxed), 1);
        assert!(!telemetry.is_crossfading.load(Ordering::Relaxed));
        assert_eq!(telemetry.active_generation.load(Ordering::Relaxed), 3);
    }

    #[test]
    fn deliberate_mid_weave_click_at_3s_preserves_full_5500ms_auto_dj_weave_and_smooth_multi_voice_glide() {
        let rate = 48_000u32;
        let (mut cmd_tx, cmd_rx) = HeapRb::<MixerCmd>::new(16).split();
        let telemetry = Arc::new(MixerTelemetry::new());
        let mut mixer = MultiVoiceMixer::new(rate, cmd_rx, Arc::clone(&telemetry), 1.0);

        // Track A (90 Hz bass) & Track B (110 Hz bass) -> 5,500 ms Auto DJ weave.
        let voice_a = make_sine_voice(1, rate, rate as usize * 8, 90.0, 0.50);
        assert!(
            cmd_tx
                .try_push(MixerCmd::AddVoice {
                    voice: voice_a,
                    fade_in_ms: 0,
                })
                .is_ok()
        );
        let mut warm = vec![0.0_f32; (rate as usize * 100 / 1000) * 2];
        mixer.process(&mut warm);

        let voice_b = make_sine_voice(2, rate, rate as usize * 10, 110.0, 0.50);
        assert!(
            cmd_tx
                .try_push(MixerCmd::AutoMixTo {
                    voice: voice_b,
                    crossfade_ms: 5_500,
                    style: CrossfadeStyle::AutoDj,
                    loudness_match: false,
                })
                .is_ok()
        );

        // Advance 3,000 ms into the 5,500 ms Auto DJ weave (past bass swap).
        let mut mid_ab = vec![0.0_f32; (rate as usize * 3_000 / 1000) * 2];
        mixer.process(&mut mid_ab);
        assert_eq!(telemetry.active_voice_count.load(Ordering::Relaxed), 2);
        assert!(telemetry.is_crossfading.load(Ordering::Relaxed));
        let mut prev_l = mid_ab[mid_ab.len() - 2];

        // User clicks Track C (quiet 0:00-0:02 intro, then 140 Hz body) 3.0s into the 5.5s weave:
        // full 5,500 ms Auto DJ weave must run (NOT 550 ms chop), keeping audio continuous through C's quiet intro!
        let c_total_frames = rate as usize * 8;
        let (mut prod_c, cons_c) = HeapRb::<f32>::new(c_total_frames * 2 + 16).split();
        let mut c_pcm = Vec::with_capacity(c_total_frames * 2);
        for i in 0..c_total_frames {
            let amp = if i < rate as usize * 2 { 0.05_f32 } else { 0.50_f32 };
            let s = (2.0 * std::f64::consts::PI * 140.0 * (i as f64) / f64::from(rate)).sin()
                as f32
                * amp;
            c_pcm.push(s);
            c_pcm.push(s);
        }
        prod_c.push_slice(&c_pcm);
        let voice_c = Box::new(
            Voice::new(3, cons_c, Arc::new(AtomicBool::new(true)), 0, 8_000)
                .with_sample_rate(rate),
        );
        assert!(
            cmd_tx
                .try_push(MixerCmd::AutoMixTo {
                    voice: voice_c,
                    crossfade_ms: 5_500,
                    style: CrossfadeStyle::AutoDj,
                    loudness_match: false,
                })
                .is_ok()
        );

        // 1,000 ms into Track C (> 550 ms rapid-skip window!): all 3 voices must still be gliding smoothly
        // with zero bass snap and non-silent RMS carrying across Track C's quiet intro.
        let mut first_sec = vec![0.0_f32; (rate as usize * 1_000 / 1000) * 2];
        mixer.process(&mut first_sec);
        assert_eq!(
            telemetry.active_voice_count.load(Ordering::Relaxed),
            3,
            "deliberate mid-weave switch at 3.0s must keep A, B, and C gliding smoothly past 550 ms"
        );
        assert!(telemetry.is_crossfading.load(Ordering::Relaxed));

        let mut max_step = 0.0_f32;
        let mut intro_energy = 0.0_f64;
        for frame in first_sec.as_chunks::<2>().0 {
            assert!(frame[0].is_finite() && frame[1].is_finite());
            max_step = max_step.max((frame[0] - prev_l).abs());
            prev_l = frame[0];
            intro_energy += f64::from(frame[0]) * f64::from(frame[0]);
        }
        let intro_rms = (intro_energy / (first_sec.len() as f64 / 2.0)).sqrt() as f32;
        assert!(
            max_step < 0.03,
            "zero bass snap / discontinuity when switching mid-AutoDj-weave: max_step={max_step}"
        );
        assert!(
            intro_rms > 0.12,
            "outgoing weave must sustain audible level across Track C's quiet intro (no dead hole): intro_rms={intro_rms}"
        );

        // At 3,000 ms into Track C: Track A finished its remaining 2.5s tail cleanly, while B -> C is still weaving!
        let mut mid_bc = vec![0.0_f32; (rate as usize * 2_000 / 1000) * 2];
        mixer.process(&mut mid_bc);
        assert_eq!(telemetry.active_voice_count.load(Ordering::Relaxed), 2);
        assert!(telemetry.is_crossfading.load(Ordering::Relaxed));

        // After full 5,500 ms weave finishes (+100 ms margin): only Track C remains steady.
        let mut finish = vec![0.0_f32; (rate as usize * 2_600 / 1000) * 2];
        mixer.process(&mut finish);
        assert_eq!(telemetry.active_voice_count.load(Ordering::Relaxed), 1);
        assert!(!telemetry.is_crossfading.load(Ordering::Relaxed));
        assert_eq!(telemetry.active_generation.load(Ordering::Relaxed), 3);
    }

    #[test]
    fn rapid_burst_skip_gen_n_to_n_plus_3_commits_latest_without_pending_crossfade_deadlock() {
        let rate = 48_000u32;
        let (mut cmd_tx, cmd_rx) = HeapRb::<MixerCmd>::new(32).split();
        let telemetry = Arc::new(MixerTelemetry::new());
        let mut mixer = MultiVoiceMixer::new(rate, cmd_rx, Arc::clone(&telemetry), 1.0);

        // Start gen=1 steady with 100ms of PCM (will enter non-EOF underrun if drained).
        let (mut prod1, cons1) = HeapRb::<f32>::new(rate as usize * 2 + 16).split();
        prod1.push_slice(&vec![0.4_f32; (rate as usize * 100 / 1000) * 2]);
        let v1 = Box::new(Voice::new(1, cons1, Arc::new(AtomicBool::new(false)), 0, 5_000));
        assert!(cmd_tx.try_push(MixerCmd::AddVoice { voice: v1, fade_in_ms: 0 }).is_ok());
        let mut warm = vec![0.0_f32; (rate as usize * 20 / 1000) * 2];
        mixer.process(&mut warm);
        assert_eq!(telemetry.active_generation.load(Ordering::Relaxed), 1);

        // 1. Rapid burst gen=1 -> 2 (unprimed) -> 3 (unprimed) -> 4 (primed) in one burst.
        let (_prod2, cons2) = HeapRb::<f32>::new(1024).split();
        let v2 = Box::new(Voice::new(2, cons2, Arc::new(AtomicBool::new(false)), 0, 5_000));
        let (_prod3, cons3) = HeapRb::<f32>::new(1024).split();
        let v3 = Box::new(Voice::new(3, cons3, Arc::new(AtomicBool::new(false)), 0, 5_000));
        let (mut prod4, cons4) = HeapRb::<f32>::new(rate as usize * 2 + 16).split();
        // Give gen=4 only 60ms of PCM (non-EOF) so it will run into underrun after 60ms.
        prod4.push_slice(&vec![0.5_f32; (rate as usize * 60 / 1000) * 2]);
        let v4 = Box::new(Voice::new(4, cons4, Arc::new(AtomicBool::new(false)), 0, 5_000));

        assert!(cmd_tx.try_push(MixerCmd::AutoMixTo { voice: v2, crossfade_ms: RAPID_SKIP_CROSSFADE_MS, style: CrossfadeStyle::Smooth, loudness_match: false }).is_ok());
        assert!(cmd_tx.try_push(MixerCmd::AutoMixTo { voice: v3, crossfade_ms: RAPID_SKIP_CROSSFADE_MS, style: CrossfadeStyle::Smooth, loudness_match: false }).is_ok());
        assert!(cmd_tx.try_push(MixerCmd::AutoMixTo { voice: v4, crossfade_ms: RAPID_SKIP_CROSSFADE_MS, style: CrossfadeStyle::Smooth, loudness_match: false }).is_ok());

        let mut burst_out = vec![0.0_f32; (rate as usize * 800 / 1000) * 2];
        mixer.process(&mut burst_out);
        assert_eq!(telemetry.active_generation.load(Ordering::Relaxed), 4);
        assert_eq!(telemetry.active_voice_count.load(Ordering::Relaxed), 1);

        // 2. Now gen=4 is in non-EOF underrun (0 PCM buffered, silent). Sending unprimed gen=5
        //    must NOT deadlock behind silent gen=4; gen=5 must commit immediately so as soon as
        //    PCM arrives it plays cleanly!
        let (mut prod5, cons5) = HeapRb::<f32>::new(rate as usize * 2 + 16).split();
        let v5 = Box::new(Voice::new(5, cons5, Arc::new(AtomicBool::new(false)), 0, 5_000));
        assert!(cmd_tx.try_push(MixerCmd::AutoMixTo { voice: v5, crossfade_ms: 400, style: CrossfadeStyle::Smooth, loudness_match: false }).is_ok());
        let mut step_buf = vec![0.0_f32; (rate as usize * 20 / 1000) * 2];
        mixer.process(&mut step_buf);
        assert_eq!(
            telemetry.active_generation.load(Ordering::Relaxed),
            5,
            "unprimed gen=5 must not deadlock in pending_crossfade behind an underrunning silent voice"
        );
        assert_eq!(telemetry.active_voice_count.load(Ordering::Relaxed), 1);

        // Supply PCM to gen=5 and verify audible output after the 220 ms cold-start fade-in.
        prod5.push_slice(&vec![0.45_f32; (rate as usize * (COLD_START_FADE_MS as usize + 120) / 1000) * 2]);
        let mut play5 = vec![0.0_f32; (rate as usize * (COLD_START_FADE_MS as usize + 40) / 1000) * 2];
        mixer.process(&mut play5);
        assert!(play5[play5.len() - 2] > 0.35, "gen=5 should be audible once PCM arrives");

        // 3. Pause immediately while gen=6 is in pending_crossfade -> gen=6 must be promoted
        //    rather than stranded when all fading-out voices are dropped.
        let (mut prod6, cons6) = HeapRb::<f32>::new(rate as usize * 2 + 16).split();
        let v6 = Box::new(Voice::new(6, cons6, Arc::new(AtomicBool::new(false)), 0, 5_000));
        assert!(cmd_tx.try_push(MixerCmd::AutoMixTo { voice: v6, crossfade_ms: 400, style: CrossfadeStyle::Smooth, loudness_match: false }).is_ok());
        mixer.drain_commands();
        mixer.pause_immediately();
        let mut paused_buf = vec![0.0_f32; (rate as usize * 10 / 1000) * 2];
        mixer.process(&mut paused_buf);
        assert_eq!(
            telemetry.active_generation.load(Ordering::Relaxed),
            6,
            "pause_immediately must promote pending_crossfade so latest voice is never stranded"
        );
        assert_eq!(telemetry.active_voice_count.load(Ordering::Relaxed), 1);

        // Unpause and supply PCM to gen=6 -> ramps smoothly over COLD_START_FADE_MS (700 ms) and plays cleanly!
        prod6.push_slice(&vec![0.5_f32; (rate as usize * (COLD_START_FADE_MS as usize + 120) / 1000) * 2]);
        assert!(cmd_tx.try_push(MixerCmd::SetPaused(false)).is_ok());
        let mut resume6 = vec![0.0_f32; (rate as usize * (COLD_START_FADE_MS as usize + 40) / 1000) * 2];
        mixer.process(&mut resume6);
        assert!(resume6[resume6.len() - 2] > 0.4, "gen=6 must play cleanly after resume");

        // 4. Empty EOF voice gen=7 committed and evicted inside one process() call must still
        //    advance telemetry.active_generation to 7 so engine telemetry never wedges on gen=6.
        let (_prod7, cons7) = HeapRb::<f32>::new(64).split();
        let v7 = Box::new(Voice::new(7, cons7, Arc::new(AtomicBool::new(true)), 0, 5_000));
        assert!(cmd_tx.try_push(MixerCmd::AutoMixTo { voice: v7, crossfade_ms: 20, style: CrossfadeStyle::Smooth, loudness_match: false }).is_ok());
        let mut drain7 = vec![0.0_f32; (rate as usize * 60 / 1000) * 2];
        mixer.process(&mut drain7);
        assert_eq!(telemetry.active_voice_count.load(Ordering::Relaxed), 0);
        assert!(telemetry.active_voice_eof.load(Ordering::Relaxed));
        assert_eq!(
            telemetry.active_generation.load(Ordering::Relaxed),
            7,
            "empty EOF gen=7 evicted inside one process() block must still update active_generation"
        );
    }

    #[test]
    fn rapid_voice_pushes_bound_storage_and_defer_retirement() {
        let (mut commands, rx) = HeapRb::new(RETIRED_VOICE_CAPACITY * 2).split();
        let mut mixer = MultiVoiceMixer::new(48_000, rx, Arc::new(MixerTelemetry::new()), 1.0);
        let mut retired = mixer.take_retired_consumer();
        let storage = mixer.voices.as_ptr();
        for generation in 1..=(RETIRED_VOICE_CAPACITY as u64 + 1) {
            let voice = make_dc_voice(generation, 8, 0.1);
            assert!(commands
                .try_push(MixerCmd::AddVoice {
                    voice,
                    fade_in_ms: 0
                })
                .is_ok());
        }
        mixer.drain_commands();
        assert_eq!(mixer.voices.len(), MAX_ACTIVE_VOICES);
        assert_eq!(mixer.voices.as_ptr(), storage);
        assert_eq!(
            mixer.last_committed_generation_id,
            RETIRED_VOICE_CAPACITY as u64
        );
        for generation in 1..=(RETIRED_VOICE_CAPACITY - MAX_ACTIVE_VOICES) as u64 {
            assert_eq!(retired.try_pop().unwrap().generation_id, generation);
        }
        assert!(retired.try_pop().is_none());
        mixer.drain_commands();
        assert_eq!(
            retired.try_pop().unwrap().generation_id,
            (RETIRED_VOICE_CAPACITY - MAX_ACTIVE_VOICES + 1) as u64
        );
        assert_eq!(
            mixer.last_committed_generation_id,
            RETIRED_VOICE_CAPACITY as u64 + 1
        );
        assert_eq!(mixer.voices.as_ptr(), storage);
    }

    #[test]
    fn cold_start_220ms_fade_in_and_hotswap_dsp_chain_preserve_params() {
        let rate = 48_000u32;
        let (mut cmd_tx, cmd_rx) = HeapRb::<MixerCmd>::new(16).split();
        let telemetry = Arc::new(MixerTelemetry::new());
        let dsp = Arc::new(DspParams::default());
        let mut cfg = AudioDspConfig {
            eq_enabled: true,
            eq_gains: crate::audio::eq::PRESETS[1].1, // Bass boost
            eq_no_clip: false,
            dynamic_loudness: true,
            late_night: true,
            peak_limiter: true,
            taskbar_thumbbar: true,
        };
        dsp.apply_config(&cfg);
        let mut mixer = MultiVoiceMixer::new_with_dsp(
            rate,
            cmd_rx,
            Arc::clone(&telemetry),
            0.3,
            Arc::clone(&dsp),
        );

        let handles = (
            Arc::strong_count(&dsp.eq),
            Arc::strong_count(&dsp.loudness),
            Arc::strong_count(&dsp.late_night),
            Arc::strong_count(&dsp.limiter_on),
        );
        mixer.prepare_sample_rate(192_000);
        mixer.reconfigure_sample_rate(192_000);
        assert_eq!(mixer.limiter.lookahead_frames(), 384);
        let mut silence = [f32::NAN; 1024];
        mixer.process(&mut silence);
        assert!(silence.iter().all(|sample| *sample == 0.0));
        assert_eq!(
            handles,
            (
                Arc::strong_count(&dsp.eq),
                Arc::strong_count(&dsp.loudness),
                Arc::strong_count(&dsp.late_night),
                Arc::strong_count(&dsp.limiter_on),
            )
        );

        // 1. Hot-swap 48 kHz -> 44.1 kHz -> 48 kHz keeps all Arc<DspParams> active at target without pop/NaN.
        mixer.reconfigure_sample_rate(44_100);
        assert_eq!(mixer.sample_rate(), 44_100);
        assert!(mixer.eq.is_boosting());
        assert!(mixer.loudness.is_boosting());
        mixer.reconfigure_sample_rate(48_000);
        assert_eq!(mixer.sample_rate(), 48_000);

        // 2. Disable DSP to verify exact 700 ms cold-start smoothstep(t)^2 ramp from 0.0 to 1.0 with zero click.
        cfg = AudioDspConfig {
            peak_limiter: false,
            ..Default::default()
        };
        dsp.apply_config(&cfg);
        mixer.reconfigure_sample_rate(44_100);
        mixer.reconfigure_sample_rate(48_000);
        assert!(cmd_tx.try_push(MixerCmd::SetVolume(1.0)).is_ok());
        // Let volume slew finish before starting track.
        let mut settle = vec![0.0_f32; 480 * 2];
        mixer.process(&mut settle);

        let v = make_dc_voice(1, rate as usize, 0.8);
        assert!(
            cmd_tx
                .try_push(MixerCmd::CrossfadeTo {
                    voice: v,
                    crossfade_ms: 1_000,
                })
                .is_ok()
        );
        let lat = mixer.limiter.lookahead_frames();
        let cold_frames = (COLD_START_FADE_MS as usize * rate as usize) / 1000;
        let mut buf = vec![0.0_f32; (lat + cold_frames + 240) * 2];
        mixer.process(&mut buf);

        assert!(buf[lat * 2].abs() < 1e-4, "must start at 0.0");
        let mid_gain = buf[(lat + cold_frames / 2) * 2] / 0.8;
        assert!(
            (mid_gain - 0.1).abs() < 0.01,
            "expected perceptual_fade_in midpoint gain ~0.10 (-20 dB), got {mid_gain}"
        );
        let end = buf[(lat + cold_frames + 100) * 2];
        assert!(
            (end - 0.8).abs() < 1e-5,
            "expected unity 0.8 after 700 ms, got {end}"
        );
        let mut prev = 0.0_f32;
        for f in buf.as_chunks::<2>().0 {
            assert!(f[0].is_finite() && f[1].is_finite());
            assert!(
                (f[0] - prev).abs() < 0.002,
                "step discontinuity in cold-start ramp"
            );
            prev = f[0];
        }
    }

    #[test]
    fn cold_start_fade_waits_for_real_pcm_and_triggers_from_paused_but_not_active_crossfade() {
        let rate = 48_000u32;
        let cold_frames = (COLD_START_FADE_MS as usize * rate as usize) / 1000;
        let (mut cmd_tx, cmd_rx) = HeapRb::<MixerCmd>::new(16).split();
        let telemetry = Arc::new(MixerTelemetry::new());
        let dsp = Arc::new(DspParams::default());
        dsp.apply_config(&AudioDspConfig {
            peak_limiter: false,
            ..Default::default()
        });
        let mut mixer = MultiVoiceMixer::new_with_dsp(
            rate,
            cmd_rx,
            Arc::clone(&telemetry),
            1.0,
            Arc::clone(&dsp),
        );
        let lat = mixer.limiter.lookahead_frames();

        // (a) Cold-start with 250 ms empty underrun + 250 ms digital-zero pre-roll must stay at 0.0
        //     and must NOT consume the 700 ms fade before real PCM arrives.
        let (mut prod1, cons1) = HeapRb::<f32>::new(rate as usize * 3 * 2).split();
        let v1 = Box::new(Voice::new(1, cons1, Arc::new(AtomicBool::new(false)), 0, 5_000));
        assert!(
            cmd_tx
                .try_push(MixerCmd::AutoMixTo {
                    voice: v1,
                    crossfade_ms: 1_500,
                    style: CrossfadeStyle::Smooth,
                    loudness_match: false,
                })
                .is_ok()
        );

        let empty_frames = (rate as usize * 250) / 1000;
        let mut empty_out = vec![0.0_f32; empty_frames * 2];
        mixer.process(&mut empty_out);
        assert!(
            empty_out.iter().all(|&s| s == 0.0),
            "empty pre-roll must stay at exact 0.0"
        );

        let silent_frames = (rate as usize * 250) / 1000;
        prod1.push_slice(&vec![0.0_f32; silent_frames * 2]);
        let mut silent_out = vec![0.0_f32; silent_frames * 2];
        mixer.process(&mut silent_out);
        assert!(
            silent_out.iter().all(|&s| s == 0.0),
            "silent PCM pre-roll must stay at exact 0.0"
        );

        // Now push loud 0.8 DC PCM: full 700 ms smoothstep(t)^2 ramp must start from 0.0 here.
        prod1.push_slice(&vec![0.8_f32; (cold_frames + lat + 240) * 2]);
        let mut active_out = vec![0.0_f32; (cold_frames + lat + 240) * 2];
        mixer.process(&mut active_out);
        assert!(
            active_out[lat * 2].abs() < 1e-4,
            "first real PCM frame must start at 0.0 after silent pre-roll, got {}",
            active_out[lat * 2]
        );
        let mid_gain = active_out[(lat + cold_frames / 2) * 2] / 0.8;
        assert!(
            (mid_gain - 0.1).abs() < 0.01,
            "midpoint gain after pre-roll must be ~0.10 (-20 dB), got {mid_gain}"
        );
        assert!(
            (active_out[(lat + cold_frames + 100) * 2] - 0.8).abs() < 1e-5,
            "must reach exact unity 0.8 at 700 ms, got {}",
            active_out[(lat + cold_frames + 100) * 2]
        );

        // (c1) Crossfading between two ALREADY-PLAYING tracks must NOT trigger ColdStartFadeIn.
        let v2 = make_dc_voice(2, rate as usize * 2, 0.8);
        assert!(
            cmd_tx
                .try_push(MixerCmd::AutoMixTo {
                    voice: v2,
                    crossfade_ms: 1_500,
                    style: CrossfadeStyle::Smooth,
                    loudness_match: false,
                })
                .is_ok()
        );
        mixer.drain_commands();
        let v2_voice = mixer
            .voices
            .iter()
            .find(|v| v.generation_id == 2)
            .expect("gen 2 active");
        assert!(
            matches!(
                v2_voice.fade,
                VoiceFadeState::FadeIn {
                    style: CrossfadeStyle::Smooth,
                    ..
                }
            ),
            "active-to-active crossfade must use normal FadeIn, not ColdStartFadeIn: {:?}",
            v2_voice.fade
        );

        // (c2) Starting a new track from paused (even with instant_pause=true and AutoMixTo before SetPaused(false))
        //      MUST arm ColdStartFadeIn and swell via smoothstep(t)^2 over 700 ms instead of jolting in 5 ms.
        assert!(cmd_tx.try_push(MixerCmd::SetInstantPause(true)).is_ok());
        assert!(cmd_tx.try_push(MixerCmd::SetPaused(true)).is_ok());
        let mut pause_drain = vec![0.0_f32; (rate as usize * 20 / 1000) * 2];
        mixer.process(&mut pause_drain);
        assert!(mixer.is_fully_paused());

        let v3 = make_dc_voice(3, rate as usize * 2, 0.8);
        assert!(
            cmd_tx
                .try_push(MixerCmd::AutoMixTo {
                    voice: v3,
                    crossfade_ms: 1_500,
                    style: CrossfadeStyle::Smooth,
                    loudness_match: false,
                })
                .is_ok()
        );
        assert!(cmd_tx.try_push(MixerCmd::SetPaused(false)).is_ok());

        let mut from_paused = vec![0.0_f32; (cold_frames + lat + 240) * 2];
        mixer.process(&mut from_paused);
        assert!(
            from_paused[lat * 2].abs() < 1e-4,
            "new track from paused must start at 0.0, got {}",
            from_paused[lat * 2]
        );
        let paused_mid_gain = from_paused[(lat + cold_frames / 2) * 2] / 0.8;
        assert!(
            (paused_mid_gain - 0.1).abs() < 0.01,
            "new track from paused must use 700ms perceptual_fade_in ramp (midpoint ~0.10), got {paused_mid_gain}"
        );
        assert!(
            (from_paused[(lat + cold_frames + 100) * 2] - 0.8).abs() < 1e-5,
            "new track from paused must reach exact 0.8 at 700 ms, got {}",
            from_paused[(lat + cold_frames + 100) * 2]
        );
    }

    #[test]
    fn perceptual_fade_in_bounds_monotonicity_and_db_progression() {
        assert_eq!(perceptual_fade_in(-0.5), 0.0);
        assert_eq!(perceptual_fade_in(0.0), 0.0);
        assert_eq!(perceptual_fade_in(1.0), 1.0);
        assert_eq!(perceptual_fade_in(1.5), 1.0);

        // Strictly monotonic across [0, 1] with smooth zero-slope boundaries.
        let mut prev = -1.0_f32;
        for i in 0..=1000 {
            let t = i as f32 / 1000.0;
            let g = perceptual_fade_in(t);
            assert!(g.is_finite());
            assert!(g > prev, "non-monotonic at t={t}: {g} <= {prev}");
            prev = g;
        }
        assert!(perceptual_fade_in(0.005) < 5e-4, "must ease smoothly from 0");
        assert!(1.0 - perceptual_fade_in(0.995) < 5e-4, "must ease smoothly into 1");

        // No dead silence hole: enters -40 dB by 4%, -20 dB at 50%, -6.25 dB at 75%.
        let db = |t: f32| 20.0 * perceptual_fade_in(t).log10();
        assert!((db(0.04) - (-39.81)).abs() < 0.2, "t=0.04 dB={}", db(0.04));
        assert!((db(0.25) - (-33.75)).abs() < 0.1, "t=0.25 dB={}", db(0.25));
        assert!((db(0.50) - (-20.00)).abs() < 0.05, "t=0.50 dB={}", db(0.50));
        assert!((db(0.75) - (-6.25)).abs() < 0.1, "t=0.75 dB={}", db(0.75));
    }

    #[test]
    fn arm_cold_start_fade_preroll_and_single_fade_without_double_stacking() {
        let rate = 48_000u32;
        let cold_frames = (COLD_START_FADE_MS as usize * rate as usize) / 1000;
        let preroll_frames = (PREROLL_SILENCE_MS as usize * rate as usize) / 1000;
        let resume_frames = (RESUME_FADE_MS as usize * rate as usize) / 1000;
        assert_eq!(preroll_frames, 3_840);

        let (mut cmd_tx, cmd_rx) = HeapRb::<MixerCmd>::new(16).split();
        let telemetry = Arc::new(MixerTelemetry::new());
        let dsp = Arc::new(DspParams::default());
        dsp.apply_config(&AudioDspConfig {
            peak_limiter: false,
            ..Default::default()
        });
        let mut mixer = MultiVoiceMixer::new_with_dsp(
            rate,
            cmd_rx,
            Arc::clone(&telemetry),
            1.0,
            Arc::clone(&dsp),
        );
        let lat = mixer.limiter.lookahead_frames();

        // Play steady audio, then smooth-pause (instant_pause=false) until fully paused.
        let v1 = make_dc_voice(1, rate as usize * 4, 0.8);
        assert!(cmd_tx.try_push(MixerCmd::AddVoice { voice: v1, fade_in_ms: 0 }).is_ok());
        let mut warm = vec![0.0_f32; (lat + 480) * 2];
        mixer.process(&mut warm);
        assert!((warm[warm.len() - 2] - 0.8).abs() < 1e-5);

        assert!(cmd_tx.try_push(MixerCmd::SetPaused(true)).is_ok());
        let pause_frames = (PAUSE_FADE_MS as usize * rate as usize) / 1000;
        let mut pause_out = vec![0.0_f32; (pause_frames + lat + 240) * 2];
        mixer.process(&mut pause_out);
        assert!(mixer.is_fully_paused());

        // Simulate closed-stream reopen: arm_cold_start_fade() + SetPaused(false).
        mixer.arm_cold_start_fade();
        let occupied_before = mixer.voices[0].pcm_rx.occupied_len();
        assert!(cmd_tx.try_push(MixerCmd::SetPaused(false)).is_ok());

        // Exact 80 ms silent pre-roll: outputs 0.0, snaps pause_gain=1.0, consumes 0 voice PCM,
        // and leaves ColdStartFadeIn unstarted.
        let mut preroll_out = vec![0.0_f32; preroll_frames * 2];
        mixer.process(&mut preroll_out);
        assert_eq!(mixer.pause_gain, 1.0, "SetPaused(false) after arm_cold_start_fade must snap pause_gain=1.0");
        assert!(preroll_out.iter().all(|&s| s == 0.0), "80 ms pre-roll must output exact 0.0");
        assert_eq!(
            mixer.voices[0].pcm_rx.occupied_len(),
            occupied_before,
            "80 ms pre-roll must not consume voice PCM"
        );
        assert!(
            matches!(
                mixer.voices[0].fade,
                VoiceFadeState::ColdStartFadeIn {
                    elapsed_frames: 0,
                    started: false,
                    ..
                }
            ),
            "80 ms pre-roll must not advance ColdStartFadeIn: {:?}",
            mixer.voices[0].fade
        );

        // Next 700 ms executes the single perceptual_fade_in ramp with ZERO pause_gain double-stacking.
        let mut fade_out = vec![0.0_f32; (lat + cold_frames + 240) * 2];
        mixer.process(&mut fade_out);
        let q_gain = fade_out[(lat + cold_frames / 4) * 2] / 0.8;
        let expected_q = perceptual_fade_in(0.25);
        assert!(
            (q_gain - expected_q).abs() < 0.003,
            "quarter gain must match single 700ms perceptual_fade_in(0.25)={expected_q:.5} (double-stacking would crush it to ~0.0013), got {q_gain:.5}"
        );
        let mid_gain = fade_out[(lat + cold_frames / 2) * 2] / 0.8;
        assert!(
            (mid_gain - 0.1).abs() < 0.005,
            "midpoint gain must match single 700ms perceptual_fade_in(0.5)=0.10, got {mid_gain:.5}"
        );
        assert!(
            (fade_out[(lat + cold_frames + 100) * 2] - 0.8).abs() < 1e-5,
            "must reach exact 0.8 unity after 700 ms"
        );

        // Warm pause/resume (no arm_cold_start_fade) keeps voice Steady and uses single 400 ms pause_gain ramp with no 80 ms pre-roll.
        assert!(cmd_tx.try_push(MixerCmd::SetPaused(true)).is_ok());
        mixer.process(&mut pause_out);
        assert!(mixer.is_fully_paused());
        assert!(cmd_tx.try_push(MixerCmd::SetPaused(false)).is_ok());
        let mut warm_resume = vec![0.0_f32; (lat + resume_frames + 240) * 2];
        mixer.process(&mut warm_resume);
        let warm_mid_gain = warm_resume[(lat + resume_frames / 2) * 2] / 0.8;
        assert!(
            (warm_mid_gain - 0.1).abs() < 0.01,
            "warm resume must use single 400ms perceptual_fade_in (midpoint ~0.10), got {warm_mid_gain:.5}"
        );
        assert!((warm_resume[(lat + resume_frames + 100) * 2] - 0.8).abs() < 1e-5);
    }

    #[test]
    fn telemetry_seqlock_clears_tail_when_empty_and_atomic_volume_bypasses_cmd_queue() {
        let cmd_rb = HeapRb::<MixerCmd>::new(8);
        let (_cmd_tx, cmd_rx) = cmd_rb.split();
        let tel = Arc::new(MixerTelemetry::new());
        let dsp = Arc::new(DspParams::default());
        let mut mixer = MultiVoiceMixer::new_with_dsp(48_000, cmd_rx, Arc::clone(&tel), 1.0, Arc::clone(&dsp));

        // Seed a stale non-zero tail and verify empty publish_telemetry resets it to 0.
        tel.active_voice_tail_ms_plus1.store(500, Ordering::Relaxed);
        dsp.set_master_volume(0.5);
        dsp.set_instant_pause(true);
        let mut out = [0.0_f32; 64];
        mixer.process(&mut out);

        let snap = tel.snapshot();
        assert_eq!(snap.active_voice_count, 0);
        assert_eq!(snap.active_voice_tail_ms_plus1, 0);
        assert!((mixer.target_volume - volume_to_gain(0.5)).abs() < 1e-6);
        assert!(mixer.instant_pause);
    }

    #[test]
    fn warm_paused_new_track_and_seek_resume_avoid_double_stacked_envelopes_and_mid_fade_jumps() {
        let rate = 48_000u32;
        let cold_frames = (COLD_START_FADE_MS as usize * rate as usize) / 1000;
        let pause_frames = (PAUSE_FADE_MS as usize * rate as usize) / 1000;

        let (mut cmd_tx, cmd_rx) = HeapRb::<MixerCmd>::new(32).split();
        let tel = Arc::new(MixerTelemetry::new());
        let dsp = Arc::new(DspParams::default());
        dsp.apply_config(&AudioDspConfig {
            peak_limiter: false,
            ..Default::default()
        });
        let mut mixer = MultiVoiceMixer::new_with_dsp(
            rate,
            cmd_rx,
            Arc::clone(&tel),
            1.0,
            Arc::clone(&dsp),
        );
        let lat = mixer.limiter.lookahead_frames();

        // 1. Play Track 1 steady, then smooth-pause (instant_pause=false, warm stream still open).
        let v1 = make_dc_voice(1, rate as usize * 3, 0.8);
        assert!(cmd_tx.try_push(MixerCmd::AddVoice { voice: v1, fade_in_ms: 0 }).is_ok());
        let mut warm = vec![0.0_f32; (lat + 480) * 2];
        mixer.process(&mut warm);
        assert!((warm[warm.len() - 2] - 0.8).abs() < 1e-5);

        assert!(cmd_tx.try_push(MixerCmd::SetPaused(true)).is_ok());
        let mut pause_buf = vec![0.0_f32; (pause_frames + lat + 240) * 2];
        mixer.process(&mut pause_buf);
        assert!(mixer.is_fully_paused());
        assert!(!mixer.cold_reopen_armed);

        // 2. Switch to Track 2 while warm-paused (`AutoMixTo` + `SetPaused(false)`):
        //    Must snap pause_gain=1.0 and execute a SINGLE 700 ms perceptual_fade_in (no 400ms*700ms crush).
        let v2 = make_dc_voice(2, rate as usize * 3, 0.8);
        assert!(
            cmd_tx
                .try_push(MixerCmd::AutoMixTo {
                    voice: v2,
                    crossfade_ms: 2_000,
                    style: CrossfadeStyle::Smooth,
                    loudness_match: false,
                })
                .is_ok()
        );
        assert!(cmd_tx.try_push(MixerCmd::SetPaused(false)).is_ok());

        let mut switch_out = vec![0.0_f32; (lat + cold_frames + 240) * 2];
        mixer.process(&mut switch_out);
        assert_eq!(mixer.pause_gain, 1.0);
        assert!(switch_out[lat * 2].abs() < 1e-4, "must start cleanly at 0.0");
        let q_gain = switch_out[(lat + cold_frames / 4) * 2] / 0.8;
        let expected_q = perceptual_fade_in(0.25);
        assert!(
            (q_gain - expected_q).abs() < 0.004,
            "warm-paused track switch must match single 700ms perceptual_fade_in(0.25)={expected_q:.5}, got {q_gain:.5}"
        );
        let mid_gain = switch_out[(lat + cold_frames / 2) * 2] / 0.8;
        assert!(
            (mid_gain - 0.1).abs() < 0.005,
            "warm-paused track switch midpoint must be ~0.10, got {mid_gain:.5}"
        );
        assert!((switch_out[(lat + cold_frames + 100) * 2] - 0.8).abs() < 1e-5);

        // 3. Seek while paused (`AutoMixTo` stays paused, then later `SetPaused(false)`):
        //    Must also execute a single 700 ms perceptual_fade_in without double-stacking.
        assert!(cmd_tx.try_push(MixerCmd::SetPaused(true)).is_ok());
        mixer.process(&mut pause_buf);
        assert!(mixer.is_fully_paused());

        let v3 = make_dc_voice(3, rate as usize * 3, 0.8);
        assert!(
            cmd_tx
                .try_push(MixerCmd::AutoMixTo {
                    voice: v3,
                    crossfade_ms: SEEK_CROSSFADE_MS,
                    style: CrossfadeStyle::Smooth,
                    loudness_match: false,
                })
                .is_ok()
        );
        let mut paused_idle = vec![0.0_f32; 480 * 2];
        mixer.process(&mut paused_idle);
        assert!(paused_idle.iter().all(|&s| s == 0.0));

        assert!(cmd_tx.try_push(MixerCmd::SetPaused(false)).is_ok());
        let mut seek_resume = vec![0.0_f32; (lat + cold_frames + 240) * 2];
        mixer.process(&mut seek_resume);
        let seek_q = seek_resume[(lat + cold_frames / 4) * 2] / 0.8;
        assert!(
            (seek_q - expected_q).abs() < 0.004,
            "resume after paused seek must match single 700ms fade ({expected_q:.5}), got {seek_q:.5}"
        );

        // 4. Pausing mid-ColdStartFadeIn (elapsed > 0) and resuming must NOT snap pause_gain to 1.0 (zero click).
        assert!(cmd_tx.try_push(MixerCmd::SetPaused(true)).is_ok());
        mixer.process(&mut pause_buf);
        let v4 = make_dc_voice(4, rate as usize * 3, 0.8);
        assert!(
            cmd_tx
                .try_push(MixerCmd::AutoMixTo {
                    voice: v4,
                    crossfade_ms: 1_500,
                    style: CrossfadeStyle::Smooth,
                    loudness_match: false,
                })
                .is_ok()
        );
        assert!(cmd_tx.try_push(MixerCmd::SetPaused(false)).is_ok());
        let mut part_cold = vec![0.0_f32; (cold_frames / 2) * 2];
        mixer.process(&mut part_cold);
        assert!(cmd_tx.try_push(MixerCmd::SetPaused(true)).is_ok());
        mixer.process(&mut pause_buf);
        assert!(mixer.is_fully_paused());

        assert!(cmd_tx.try_push(MixerCmd::SetPaused(false)).is_ok());
        let mut mid_resume = vec![0.0_f32; (lat + 64) * 2];
        mixer.process(&mut mid_resume);
        assert!(
            mid_resume[lat * 2].abs() < 1e-3,
            "resuming after pausing mid-ColdStartFadeIn must ramp from 0.0 with zero jump, got {}",
            mid_resume[lat * 2]
        );

        // 5. Pausing during an armed 80ms pre-roll clears preroll_silence_frames cleanly.
        mixer.arm_cold_start_fade();
        assert!(mixer.preroll_silence_frames > 0);
        assert!(cmd_tx.try_push(MixerCmd::SetPaused(true)).is_ok());
        mixer.drain_commands();
        assert_eq!(mixer.preroll_silence_frames, 0);
    }

    #[test]
    fn auto_dj_partner_early_eof_preserves_adapted_bass_window_without_step_jump() {
        let rate = 48_000u32;
        let (mut cmd_tx, cmd_rx) = HeapRb::<MixerCmd>::new(16).split();
        let tel = Arc::new(MixerTelemetry::new());
        let dsp = Arc::new(DspParams::default());
        dsp.apply_config(&AudioDspConfig {
            peak_limiter: false,
            ..Default::default()
        });
        let mut mixer = MultiVoiceMixer::new_with_dsp(rate, cmd_rx, tel, 1.0, dsp);

        // Outgoing Track A is bass-heavy (80 Hz) and ends 600 ms into a 2000 ms AutoDj crossfade.
        let v_a = make_sine_voice(1, rate, (rate as usize * 650) / 1000, 80.0, 0.5);
        assert!(cmd_tx.try_push(MixerCmd::AddVoice { voice: v_a, fade_in_ms: 0 }).is_ok());
        let mut warm = vec![0.0_f32; (rate as usize * 50 / 1000) * 2];
        mixer.process(&mut warm);

        // Incoming Track B is bass-heavy (95 Hz) and lasts 3 s, so Track A drops early mid-fade.
        let v_b = make_sine_voice(2, rate, rate as usize * 3, 95.0, 0.5);
        assert!(
            cmd_tx
                .try_push(MixerCmd::AutoMixTo {
                    voice: v_b,
                    crossfade_ms: 2_000,
                    style: CrossfadeStyle::AutoDj,
                    loudness_match: false,
                })
                .is_ok()
        );
        // Seed an asymmetric beat-grid center so falling back to (0.38, 0.62) would step.
        mixer.drain_commands();
        mixer.auto_dj.seed_beat_swap_center(Some(0.60));

        let mut out = vec![0.0_f32; (rate as usize * 2_100 / 1000) * 2];
        mixer.process(&mut out);

        let mut max_step = 0.0_f32;
        for pair in out.as_chunks::<2>().0.windows(2) {
            max_step = max_step.max((pair[1][0] - pair[0][0]).abs());
        }
        assert!(
            max_step < 0.03,
            "AutoDj surviving voice must stay continuous across partner early EOF (max_step={max_step})"
        );
        assert_eq!(mixer.active_voice_count(), 1);
    }
}
