//! Lightweight master DSP stages:
//! 1. `DynamicLoudness` — ISO 226 equal-loudness 2-biquad shelf contour inversely scaled by volume.
//! 2. `LateNight` — soft-knee stereo-linked dynamic range compressor for quiet night listening.
//!
//! Both stages use lock-free atomics, zero heap allocations on the audio callback, smooth
//! anti-zipper/anti-click ramps, and zero-cost bypass when inactive.

use std::f64::consts::{PI, SQRT_2};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// Volume at or above which ISO 226 loudness compensation tapers to exact `0.0 dB` flat bypass.
pub const LOUDNESS_FLAT_VOLUME: f32 = 0.80;
/// Low-shelf centre frequency (Hz) for bass compensation.
const LOW_SHELF_HZ: f64 = 90.0;
/// High-shelf centre frequency (Hz) for treble compensation.
const HIGH_SHELF_HZ: f64 = 10_000.0;
/// Maximum bass boost (dB) at very low listening volume.
const MAX_LOW_BOOST_DB: f64 = 8.0;
/// Maximum treble boost (dB) at very low listening volume (ISO 226 requires ~half the bass boost).
const MAX_HIGH_BOOST_DB: f64 = 4.0;
/// Maximum intensity change per 1 ms control block (~67 ms full 0->1 glide; zero zipper noise).
const AMOUNT_SLEW_PER_MS: f32 = 0.015;

#[derive(Clone, Copy, Debug)]
struct ShelfCoefs {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
}

const IDENTITY_SHELF: ShelfCoefs = ShelfCoefs {
    b0: 1.0,
    b1: 0.0,
    b2: 0.0,
    a1: 0.0,
    a2: 0.0,
};

fn design_low_shelf(fc: f64, db: f64, rate: f64) -> ShelfCoefs {
    if db.abs() < 1e-4 || fc >= rate * 0.45 {
        return IDENTITY_SHELF;
    }
    let a = 10.0_f64.powf(db / 40.0);
    let w0 = 2.0 * PI * fc / rate;
    let (sin, cos) = w0.sin_cos();
    let alpha = sin * 0.5 * SQRT_2;
    let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;
    let ap1 = a + 1.0;
    let am1 = a - 1.0;
    let a0 = ap1 + am1 * cos + two_sqrt_a_alpha;
    ShelfCoefs {
        b0: a * (ap1 - am1 * cos + two_sqrt_a_alpha) / a0,
        b1: 2.0 * a * (am1 - ap1 * cos) / a0,
        b2: a * (ap1 - am1 * cos - two_sqrt_a_alpha) / a0,
        a1: -2.0 * (am1 + ap1 * cos) / a0,
        a2: (ap1 + am1 * cos - two_sqrt_a_alpha) / a0,
    }
}

fn design_high_shelf(fc: f64, db: f64, rate: f64) -> ShelfCoefs {
    if db.abs() < 1e-4 || fc >= rate * 0.45 {
        return IDENTITY_SHELF;
    }
    let a = 10.0_f64.powf(db / 40.0);
    let w0 = 2.0 * PI * fc / rate;
    let (sin, cos) = w0.sin_cos();
    let alpha = sin * 0.5 * SQRT_2;
    let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;
    let ap1 = a + 1.0;
    let am1 = a - 1.0;
    let a0 = ap1 - am1 * cos + two_sqrt_a_alpha;
    ShelfCoefs {
        b0: a * (ap1 + am1 * cos + two_sqrt_a_alpha) / a0,
        b1: -2.0 * a * (am1 + ap1 * cos) / a0,
        b2: a * (ap1 + am1 * cos - two_sqrt_a_alpha) / a0,
        a1: 2.0 * (am1 - ap1 * cos) / a0,
        a2: (ap1 - am1 * cos - two_sqrt_a_alpha) / a0,
    }
}

/// Lock-free parameters for [`DynamicLoudness`].
pub struct DynamicLoudnessParams {
    enabled: AtomicBool,
    volume_bits: AtomicU32,
}

impl Default for DynamicLoudnessParams {
    fn default() -> Self {
        Self {
            enabled: AtomicBool::new(false),
            volume_bits: AtomicU32::new(1.0_f32.to_bits()),
        }
    }
}

impl DynamicLoudnessParams {
    pub fn set_enabled(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Relaxed);
    }

    pub fn set_volume(&self, volume: f32) {
        let clamped = if volume.is_finite() {
            volume.clamp(0.0, 1.0)
        } else {
            1.0
        };
        self.volume_bits.store(clamped.to_bits(), Ordering::Relaxed);
    }

    fn target_amount(&self) -> f32 {
        if !self.enabled.load(Ordering::Relaxed) {
            return 0.0;
        }
        let vol = f32::from_bits(self.volume_bits.load(Ordering::Relaxed)).clamp(0.0, 1.0);
        if vol >= LOUDNESS_FLAT_VOLUME {
            return 0.0;
        }
        let u = ((LOUDNESS_FLAT_VOLUME - vol) / (LOUDNESS_FLAT_VOLUME - 0.05)).clamp(0.0, 1.0);
        u.powf(1.25)
    }
}

/// Stereo ISO 226 dynamic loudness stage (90 Hz low-shelf + 10 kHz high-shelf).
pub struct DynamicLoudness {
    params: Arc<DynamicLoudnessParams>,
    rate: f64,
    block: u32,
    frame: u32,
    amount: f32,
    low: ShelfCoefs,
    high: ShelfCoefs,
    /// Per-channel [low_z1, low_z2] and [high_z1, high_z2].
    low_state: [[f64; 2]; 2],
    high_state: [[f64; 2]; 2],
    active: bool,
}

impl DynamicLoudness {
    pub fn new(params: Arc<DynamicLoudnessParams>, sample_rate: u32) -> Self {
        let mut dsp = Self {
            params,
            rate: 0.0,
            block: 0,
            frame: 0,
            amount: 0.0,
            low: IDENTITY_SHELF,
            high: IDENTITY_SHELF,
            low_state: [[0.0; 2]; 2],
            high_state: [[0.0; 2]; 2],
            active: false,
        };
        dsp.reconfigure_sample_rate(sample_rate);
        dsp
    }

    pub fn reconfigure_sample_rate(&mut self, sample_rate: u32) {
        self.rate = f64::from(sample_rate.max(1));
        self.block = (self.rate / 1000.0).round().max(1.0) as u32;
        self.frame = 0;
        self.amount = self.params.target_amount();
        self.low = design_low_shelf(
            LOW_SHELF_HZ,
            MAX_LOW_BOOST_DB * f64::from(self.amount),
            self.rate,
        );
        self.high = design_high_shelf(
            HIGH_SHELF_HZ,
            MAX_HIGH_BOOST_DB * f64::from(self.amount),
            self.rate,
        );
        self.active = self.amount > 0.0;
        self.reset_state();
    }

    /// True while shelf boosts are non-zero so the downstream limiter protects peaks.
    #[inline]
    pub fn is_boosting(&self) -> bool {
        self.active && self.amount > 0.0
    }

    pub fn reset_state(&mut self) {
        self.low_state = [[0.0; 2]; 2];
        self.high_state = [[0.0; 2]; 2];
    }

    fn update_block(&mut self) {
        let target = self.params.target_amount();
        let diff = target - self.amount;
        if diff.abs() > 1e-6 {
            let next = if diff.abs() <= AMOUNT_SLEW_PER_MS {
                target
            } else {
                self.amount + AMOUNT_SLEW_PER_MS.copysign(diff)
            };
            self.amount = next.clamp(0.0, 1.0);
            self.low = design_low_shelf(
                LOW_SHELF_HZ,
                MAX_LOW_BOOST_DB * f64::from(self.amount),
                self.rate,
            );
            self.high = design_high_shelf(
                HIGH_SHELF_HZ,
                MAX_HIGH_BOOST_DB * f64::from(self.amount),
                self.rate,
            );
            self.active = true;
        }
        if self.active {
            let mut ringing = false;
            for d in self
                .low_state
                .iter_mut()
                .chain(self.high_state.iter_mut())
                .flatten()
            {
                if d.abs() < 1e-20 {
                    *d = 0.0;
                }
                ringing |= d.abs() > 1e-9;
            }
            if !ringing && self.amount == 0.0 && target == 0.0 {
                self.active = false;
                self.reset_state();
            }
        }
    }

    /// Processes one stereo frame in-place. Zero-cost bypass when off or flat.
    #[inline]
    pub fn process_stereo(&mut self, frame: [f32; 2]) -> [f32; 2] {
        if self.frame.is_multiple_of(self.block) {
            self.update_block();
        }
        self.frame = self.frame.wrapping_add(1);

        if !self.active {
            return frame;
        }

        let mut out = [0.0_f32; 2];
        for ch in 0..2 {
            let x = if frame[ch].is_finite() {
                f64::from(frame[ch])
            } else {
                0.0
            };
            let ls = &mut self.low_state[ch];
            let y1 = self.low.b0 * x + ls[0];
            ls[0] = self.low.b1 * x - self.low.a1 * y1 + ls[1];
            ls[1] = self.low.b2 * x - self.low.a2 * y1;

            let hs = &mut self.high_state[ch];
            let y2 = self.high.b0 * y1 + hs[0];
            hs[0] = self.high.b1 * y1 - self.high.a1 * y2 + hs[1];
            hs[1] = self.high.b2 * y1 - self.high.a2 * y2;

            let y = y2 as f32;
            if y.is_finite() {
                out[ch] = y;
            } else {
                *ls = [0.0; 2];
                *hs = [0.0; 2];
                out[ch] = 0.0;
            }
        }
        out
    }
}

/// Threshold in dBFS above which Late Night soft-knee compression engages.
pub const LATE_NIGHT_THRESHOLD_DB: f32 = -18.0;
/// Compression ratio (2.8:1) for smooth transient taming.
const LATE_NIGHT_RATIO: f32 = 2.8;
/// Soft-knee width in dB (`[-21 dBFS .. -15 dBFS]`).
const LATE_NIGHT_KNEE_DB: f32 = 6.0;
/// Fast attack time constant in milliseconds.
const LATE_NIGHT_ATTACK_MS: f64 = 10.0;
/// Smooth release time constant in milliseconds.
const LATE_NIGHT_RELEASE_MS: f64 = 150.0;
/// Dry/wet ramp duration in milliseconds on toggle (zero click).
const LATE_NIGHT_TOGGLE_RAMP_MS: f64 = 30.0;

/// Lock-free parameters for [`LateNight`].
#[derive(Default)]
pub struct LateNightParams {
    enabled: AtomicBool,
}

impl LateNightParams {
    pub fn set_enabled(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Relaxed);
    }
}

/// Soft-knee stereo-linked dynamic range compressor for late-night listening.
/// Keeps passages below the soft knee (`< -21 dBFS`) at strict unity while smoothly
/// attenuating loud transients above `-18 dBFS`.
pub struct LateNight {
    params: Arc<LateNightParams>,
    attack_coeff: f32,
    release_coeff: f32,
    mix_step: f32,
    mix: f32,
    env: f32,
}

impl LateNight {
    pub fn new(params: Arc<LateNightParams>, sample_rate: u32) -> Self {
        let mut dsp = Self {
            params,
            attack_coeff: 0.0,
            release_coeff: 0.0,
            mix_step: 0.0,
            mix: 0.0,
            env: 0.0,
        };
        dsp.reconfigure_sample_rate(sample_rate);
        dsp
    }

    pub fn reconfigure_sample_rate(&mut self, sample_rate: u32) {
        let rate = f64::from(sample_rate.max(1));
        self.attack_coeff = (1.0 - (-1000.0 / (LATE_NIGHT_ATTACK_MS * rate)).exp()) as f32;
        self.release_coeff = (1.0 - (-1000.0 / (LATE_NIGHT_RELEASE_MS * rate)).exp()) as f32;
        let mix_frames = (LATE_NIGHT_TOGGLE_RAMP_MS * rate / 1000.0).max(1.0);
        self.mix_step = (1.0 / mix_frames) as f32;
        self.mix = if self.params.enabled.load(Ordering::Relaxed) {
            1.0
        } else {
            0.0
        };
        self.reset_state();
    }

    pub fn reset_state(&mut self) {
        self.env = 0.0;
    }

    #[inline]
    fn gain_reduction_db(level_db: f32) -> f32 {
        let half_knee = LATE_NIGHT_KNEE_DB * 0.5;
        let slope = 1.0 - (1.0 / LATE_NIGHT_RATIO);
        let over = level_db - LATE_NIGHT_THRESHOLD_DB;
        if over <= -half_knee {
            0.0
        } else if over >= half_knee {
            -over * slope
        } else {
            let x = over + half_knee;
            -(slope * x * x) / (2.0 * LATE_NIGHT_KNEE_DB)
        }
    }

    /// Processes one stereo frame. Zero-cost bypass when disabled and settled.
    #[inline]
    pub fn process_stereo(&mut self, frame: [f32; 2]) -> [f32; 2] {
        let enabled = self.params.enabled.load(Ordering::Relaxed);
        if !enabled && self.mix <= 0.0 {
            self.env = 0.0;
            return frame;
        }

        if enabled {
            if self.mix < 1.0 {
                self.mix = (self.mix + self.mix_step).min(1.0);
            }
        } else {
            self.mix = (self.mix - self.mix_step).max(0.0);
            if self.mix == 0.0 {
                self.env = 0.0;
                return frame;
            }
        }

        let l = if frame[0].is_finite() { frame[0] } else { 0.0 };
        let r = if frame[1].is_finite() { frame[1] } else { 0.0 };
        let peak = l.abs().max(r.abs());
        let coeff = if peak > self.env {
            self.attack_coeff
        } else {
            self.release_coeff
        };
        self.env += (peak - self.env) * coeff;
        if self.env < 1e-12 {
            self.env = 0.0;
        }

        let wet_gain = if self.env > 1e-6 {
            let db = 20.0 * self.env.log10();
            let gr_db = Self::gain_reduction_db(db);
            if gr_db < 0.0 {
                10.0_f32.powf(gr_db / 20.0)
            } else {
                1.0
            }
        } else {
            1.0
        };

        let gain = 1.0 + (wet_gain - 1.0) * self.mix;
        let out_l = l * gain;
        let out_r = r * gain;
        [
            if out_l.is_finite() { out_l } else { 0.0 },
            if out_r.is_finite() { out_r } else { 0.0 },
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn measure_sine_gain_db(stage: &mut DynamicLoudness, freq_hz: f64, rate: u32) -> f64 {
        let n = rate as usize;
        let mut peak = 0.0_f64;
        for k in 0..n {
            let s = (2.0 * PI * freq_hz * k as f64 / f64::from(rate)).sin() as f32 * 0.25;
            let y = stage.process_stereo([s, s]);
            assert!(y[0].is_finite() && y[1].is_finite());
            if k > n / 2 {
                peak = peak.max(f64::from(y[0].abs()));
            }
        }
        20.0 * (peak / 0.25).log10()
    }

    #[test]
    fn dynamic_loudness_boosts_bass_and_treble_at_low_volume() {
        let params = Arc::new(DynamicLoudnessParams::default());
        params.set_enabled(true);
        params.set_volume(0.20);
        let mut dl = DynamicLoudness::new(params, 48_000);
        assert!(dl.is_boosting());

        let bass_db = measure_sine_gain_db(&mut dl, 50.0, 48_000);
        let mid_db = measure_sine_gain_db(&mut dl, 1_000.0, 48_000);
        let treble_db = measure_sine_gain_db(&mut dl, 14_000.0, 48_000);

        assert!(bass_db > 3.5, "expected noticeable bass boost at 20% volume, got {bass_db:.2} dB");
        assert!(treble_db > 1.5, "expected noticeable treble boost at 20% volume, got {treble_db:.2} dB");
        assert!(mid_db.abs() < 0.7, "expected midrange near flat, got {mid_db:.2} dB");
    }

    #[test]
    fn dynamic_loudness_exact_bypass_at_high_volume_and_when_off() {
        let params = Arc::new(DynamicLoudnessParams::default());
        params.set_enabled(true);
        params.set_volume(0.85);
        let mut dl = DynamicLoudness::new(Arc::clone(&params), 48_000);
        assert!(!dl.is_boosting());
        let sample = [0.345_f32, -0.678_f32];
        assert_eq!(dl.process_stereo(sample), sample);

        // Toggle off from low volume glides back to exact bypass with finite output.
        params.set_volume(0.15);
        for _ in 0..8_000 {
            let y = dl.process_stereo([0.2, -0.2]);
            assert!(y[0].is_finite() && y[1].is_finite());
        }
        assert!(dl.is_boosting());

        params.set_enabled(false);
        for _ in 0..24_000 {
            let y = dl.process_stereo([0.0, 0.0]);
            assert!(y[0].is_finite() && y[1].is_finite());
        }
        assert!(!dl.is_boosting());
        assert_eq!(dl.process_stereo(sample), sample);
    }

    #[test]
    fn dynamic_loudness_handles_nan_and_low_sample_rate() {
        let params = Arc::new(DynamicLoudnessParams::default());
        params.set_enabled(true);
        params.set_volume(0.10);
        let mut dl = DynamicLoudness::new(params, 22_050);
        let y = dl.process_stereo([f32::NAN, f32::INFINITY]);
        assert!(y[0].is_finite() && y[1].is_finite());
        for k in 0..2_000 {
            let s = (k as f32 * 0.05).sin() * 0.3;
            let o = dl.process_stereo([s, -s]);
            assert!(o[0].is_finite() && o[1].is_finite());
        }
    }

    #[test]
    fn late_night_attenuates_loud_peaks_and_preserves_unity_below_threshold() {
        let params = Arc::new(LateNightParams::default());
        params.set_enabled(true);
        let mut ln = LateNight::new(Arc::clone(&params), 48_000);

        // Quiet signal (-30 dBFS = 0.0316 < -21 dBFS knee start) passes at exact unity.
        let quiet_amp = 0.03_f32;
        let mut max_err = 0.0_f32;
        for k in 0..4_800 {
            let s = (2.0 * PI * 440.0 * k as f64 / 48_000.0).sin() as f32 * quiet_amp;
            let out = ln.process_stereo([s, -s]);
            max_err = max_err.max((out[0] - s).abs()).max((out[1] + s).abs());
        }
        assert!(max_err < 1e-6, "expected exact unity below threshold, max_err={max_err}");

        // Loud signal (0 dBFS = 0.95 >> -18 dBFS) is clearly attenuated after attack settles.
        let mut loud_peak = 0.0_f32;
        for k in 0..9_600 {
            let s = (2.0 * PI * 440.0 * k as f64 / 48_000.0).sin() as f32 * 0.95;
            let out = ln.process_stereo([s, s]);
            assert!(out[0].is_finite() && out[1].is_finite());
            if k > 4_800 {
                loud_peak = loud_peak.max(out[0].abs());
            }
        }
        assert!(
            loud_peak < 0.55 && loud_peak > 0.15,
            "expected strong soft-knee attenuation on loud peaks, got loud_peak={loud_peak}"
        );
    }

    #[test]
    fn late_night_bypasses_when_off_and_sanitizes_non_finite() {
        let params = Arc::new(LateNightParams::default());
        let mut ln = LateNight::new(Arc::clone(&params), 48_000);
        let hot = [0.95_f32, -0.95_f32];
        assert_eq!(ln.process_stereo(hot), hot);

        params.set_enabled(true);
        let y = ln.process_stereo([f32::NAN, f32::NEG_INFINITY]);
        assert!(y[0].is_finite() && y[1].is_finite());

        params.set_enabled(false);
        for _ in 0..4_800 {
            let _ = ln.process_stereo([0.5, -0.5]);
        }
        assert_eq!(ln.process_stereo(hot), hot);
    }
}
