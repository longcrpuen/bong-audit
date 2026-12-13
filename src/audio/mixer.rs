use std::f32::consts::PI;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};

use ringbuf::HeapCons;
use ringbuf::traits::{Consumer, Observer};

use crate::audio::limiter::Limiter;
pub use crate::models::CrossfadeStyle;

/// Internal anti-click micro-ramp duration in milliseconds (20ms, cold-start & minimum floor).
pub const MICRO_RAMP_MS: u32 = 20;

/// Smooth pause/resume micro-fade duration in milliseconds (25ms, within 15–30ms de-click window).
pub const PAUSE_FADE_MS: u32 = 25;

/// Minimum pause/resume fade duration floor in milliseconds (5ms).
pub const PAUSE_FADE_FLOOR_MS: u32 = 5;

/// Overlap micro-crossfade duration in milliseconds for forward & backward seeks (32ms, within 25–40ms).
pub const SEEK_CROSSFADE_MS: u32 = 32;

/// Clean de-click fade duration in milliseconds when crossfade/AutoMix is disabled (30ms, within 25–40ms).
pub const DECLICK_FADE_MS: u32 = 30;

/// Symmetric manual track-switch crossfade duration in milliseconds when enabled (400ms, within 300–500ms).
pub const MANUAL_SWITCH_CROSSFADE_MS: u32 = 400;

/// Snappy crossfade duration in milliseconds for rapid consecutive skips (120ms).
pub const RAPID_SKIP_CROSSFADE_MS: u32 = 120;

/// Default fade-out duration in milliseconds for manual stop / sweep helpers (350ms).
pub const MANUAL_SKIP_FADE_MS: u32 = 350;

/// Gentle 2nd-order Butterworth high-pass cutoff frequency in Hz for active crossfade Bass-Swap (120 Hz).
pub const BASS_SWAP_HPF_HZ: f32 = 120.0;

/// Near-silence threshold in dBFS (`-60.0 dBFS`) for incoming crossfade leading-silence trim.
pub const LEADING_SILENCE_THRESHOLD_DBFS: f32 = -60.0;

/// Linear amplitude threshold corresponding to `-60.0 dBFS` (`10^(-60/20)`).
pub const LEADING_SILENCE_THRESHOLD_LINEAR: f32 = 0.001;

/// Maximum leading silence trimmed when arming an incoming track (2,500ms).
pub const MAX_LEADING_SILENCE_TRIM_MS: u32 = 2_500;

/// Smart Outro silence threshold in dBFS (`-35.0 dBFS`) for early AutoMix triggering.
pub const OUTRO_SILENCE_THRESHOLD_DBFS: f32 = -35.0;

/// Linear RMS threshold corresponding to `-35.0 dBFS` (`10^(-35/20)`).
pub const OUTRO_SILENCE_THRESHOLD_LINEAR: f32 = 0.017_782_794;

/// Bounded Smart Outro trigger window bounds in milliseconds (8–15s near track end).
pub const OUTRO_WINDOW_MIN_MS: u64 = 8_000;
pub const OUTRO_WINDOW_MAX_MS: u64 = 15_000;

/// Maximum static per-track loudness matching gain adjustment in dB (`±6.0 dB`).
pub const MAX_LOUDNESS_MATCH_DB: f32 = 6.0;

/// Gated body loudness floor (`-30 dBFS` mean-square) so quiet outro tails do not skew track matching.
const LOUDNESS_GATE_THRESHOLD_MS: f64 = 0.001;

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

impl BiquadCoeffs {
    /// 2nd-order Butterworth high-pass filter (`Q = 1 / sqrt(2)`) at `cutoff_hz`.
    fn high_pass_butterworth(cutoff_hz: f64, sample_rate: u32) -> Self {
        let rate = f64::from(sample_rate.max(1));
        let f = cutoff_hz.clamp(10.0, rate * 0.45);
        let w0 = 2.0 * std::f64::consts::PI * f / rate;
        let (sin_w0, cos_w0) = w0.sin_cos();
        let alpha = sin_w0 / std::f64::consts::SQRT_2;
        let a0 = 1.0 + alpha;
        Self {
            b0: ((1.0 + cos_w0) * 0.5) / a0,
            b1: -(1.0 + cos_w0) / a0,
            b2: ((1.0 + cos_w0) * 0.5) / a0,
            a1: (-2.0 * cos_w0) / a0,
            a2: (1.0 - alpha) / a0,
        }
    }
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
    gated_sum_ms: f64,
    gated_frames: u64,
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
            gated_sum_ms: 0.0,
            gated_frames: 0,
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
        self.gated_sum_ms = temp.gated_sum_ms;
        self.gated_frames = temp.gated_frames;
        self.frames_seen = temp.frames_seen;
        self.prescanned = true;
    }

    #[inline]
    pub fn is_prescanned(&self) -> bool {
        self.prescanned
    }

    /// Processes one stereo frame into K-weighted dual-EMA (`400 ms` / `1000 ms`), gated body
    /// loudness, and unweighted `50 ms` trackers.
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
        if kw_ms >= LOUDNESS_GATE_THRESHOLD_MS {
            self.gated_sum_ms += kw_ms;
            self.gated_frames += 1;
        }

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

    /// Returns gated body K-weighted RMS so quiet outro tails do not distort incoming track matching.
    #[inline]
    pub fn track_rms(&self) -> f32 {
        if self.gated_frames > 0 {
            (self.gated_sum_ms / (self.gated_frames as f64))
                .max(0.0)
                .sqrt() as f32
        } else {
            self.current_rms()
        }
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

/// Smoothstep curve: `x * x * (3.0 - 2.0 * x)` for `x in [0.0, 1.0]`.
#[inline]
pub fn smoothstep(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Symmetric equal-power fade-in gain (`sin(x * pi/2)`).
#[inline]
pub fn equal_power_in(x: f32) -> f32 {
    (x.clamp(0.0, 1.0) * std::f32::consts::FRAC_PI_2).sin()
}

/// Symmetric equal-power fade-out gain (`cos(x * pi/2)` for fade-out progress `x in [0.0, 1.0]`).
#[inline]
pub fn equal_power_out(x: f32) -> f32 {
    (x.clamp(0.0, 1.0) * std::f32::consts::FRAC_PI_2).cos()
}

/// Asymmetric S-curve fade-in gain: confident early-mid incoming entry with zero-slope endpoints.
#[inline]
pub fn asymmetric_s_curve_in(x: f32) -> f32 {
    let u = smoothstep(x.clamp(0.0, 1.0).powf(0.82));
    (u * std::f32::consts::FRAC_PI_2).sin()
}

/// Asymmetric S-curve fade-out gain for fade-out progress `x in [0.0, 1.0]`: natural musical tail
/// decay with zero mid-crossfade dip (`g_in^2 + g_out^2 >= 1.0`) and zero-slope endpoints.
#[inline]
pub fn asymmetric_s_curve_out(x: f32) -> f32 {
    let u = smoothstep(x.clamp(0.0, 1.0).powf(1.12));
    ((1.0 - u) * std::f32::consts::FRAC_PI_2).sin()
}

/// Crossfade envelope shape used by a voice transition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FadeCurve {
    EqualPower,
    AsymmetricS,
}

impl FadeCurve {
    #[inline]
    pub fn gain_in(self, progress: f32) -> f32 {
        match self {
            Self::EqualPower => equal_power_in(progress),
            Self::AsymmetricS => asymmetric_s_curve_in(progress),
        }
    }

    #[inline]
    pub fn gain_out(self, progress: f32) -> f32 {
        match self {
            Self::EqualPower => equal_power_out(progress),
            Self::AsymmetricS => asymmetric_s_curve_out(progress),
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
        curve: FadeCurve,
    },
    FadeOut {
        start_gain: f32,
        elapsed_frames: u64,
        total_frames: u64,
        curve: FadeCurve,
        bass_swap: bool,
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
    pub static_gain: f32,
    pub loudness: LoudnessMeter,
    bass_hpf: [BiquadState; 2],
    last_output: [f32; 2],
    underrun_hold: [f32; 2],
    underrun_active: bool,
    underrun_recovery_elapsed: u32,
    underrun_recovery_total: u32,
}

impl Voice {
    /// Creates a new `Voice` initialized in `VoiceFadeState::Steady` at unity static gain.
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
            static_gain: 1.0,
            loudness: LoudnessMeter::new(48_000),
            bass_hpf: [BiquadState::default(); 2],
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

    /// Scans currently buffered stereo frames in `pcm_rx` and skips leading near-silence
    /// (`< -60 dBFS`) using `2 ms` RMS window hysteresis + backward zero-crossing snap,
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

    /// Returns the instantaneous envelope gain in `[0.0, 1.0]`.
    #[inline]
    pub fn current_gain(&self) -> f32 {
        match self.fade {
            VoiceFadeState::Steady => 1.0,
            VoiceFadeState::FadeIn {
                elapsed_frames,
                total_frames,
                curve,
            } => {
                if total_frames == 0 {
                    1.0
                } else {
                    curve.gain_in(elapsed_frames as f32 / total_frames as f32)
                }
            }
            VoiceFadeState::FadeOut {
                start_gain,
                elapsed_frames,
                total_frames,
                curve,
                ..
            } => {
                if total_frames == 0 {
                    0.0
                } else {
                    start_gain * curve.gain_out(elapsed_frames as f32 / total_frames as f32)
                }
            }
        }
    }

    /// Transitions this voice into symmetric equal-power `FadeOut`.
    pub fn begin_fade_out(&mut self, fade_out_frames: u64) {
        self.begin_fade_out_curved(fade_out_frames, FadeCurve::EqualPower, false);
    }

    /// Transitions this voice into `FadeOut` with `curve` and optional `120 Hz` Biquad Bass-Swap,
    /// capturing instantaneous gain so mid-fade interruptions never produce DC clicks.
    pub fn begin_fade_out_curved(&mut self, fade_out_frames: u64, curve: FadeCurve, bass_swap: bool) {
        if self.pre_delay_frames > 0 {
            self.pre_delay_frames = 0;
            self.fade = VoiceFadeState::FadeOut {
                start_gain: 0.0,
                elapsed_frames: 0,
                total_frames: 0,
                curve: FadeCurve::EqualPower,
                bass_swap: false,
            };
            return;
        }
        let start = self.current_gain();
        if fade_out_frames == 0 || start <= 1e-6 {
            self.fade = VoiceFadeState::FadeOut {
                start_gain: 0.0,
                elapsed_frames: 0,
                total_frames: 0,
                curve: FadeCurve::EqualPower,
                bass_swap: false,
            };
            return;
        }
        let (target_frames, keep_hpf_state) = match self.fade {
            VoiceFadeState::FadeOut {
                elapsed_frames,
                total_frames,
                bass_swap: prev_swap,
                ..
            } => (
                total_frames
                    .saturating_sub(elapsed_frames)
                    .min(fade_out_frames)
                    .max(1),
                prev_swap && bass_swap,
            ),
            _ => (fade_out_frames, false),
        };
        if bass_swap && !keep_hpf_state {
            self.bass_hpf = [BiquadState::default(); 2];
        }
        self.fade = VoiceFadeState::FadeOut {
            start_gain: start,
            elapsed_frames: 0,
            total_frames: target_frames,
            curve,
            bass_swap,
        };
    }

    /// Configures symmetric equal-power `FadeIn` envelope if `fade_in_frames > 0`, otherwise `Steady`.
    pub fn begin_fade_in(&mut self, fade_in_frames: u64) {
        self.begin_fade_in_curved(fade_in_frames, FadeCurve::EqualPower);
    }

    /// Configures `FadeIn` envelope with the requested [`FadeCurve`].
    pub fn begin_fade_in_curved(&mut self, fade_in_frames: u64, curve: FadeCurve) {
        if fade_in_frames == 0 {
            self.fade = VoiceFadeState::Steady;
        } else {
            self.fade = VoiceFadeState::FadeIn {
                elapsed_frames: 0,
                total_frames: fade_in_frames,
                curve,
            };
        }
    }

    /// Renders one stereo frame `([L, R], keep_alive)`.
    #[inline]
    fn render_frame(&mut self, sample_rate: u32, bass_hpf_coeffs: &BiquadCoeffs) -> ([f32; 2], bool) {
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

        if self.pcm_rx.occupied_len() >= 2 {
            let mut pair = [0.0_f32; 2];
            self.pcm_rx.pop_slice(&mut pair);
            self.played_frames += 1;

            if self.static_gain != 1.0 {
                pair[0] *= self.static_gain;
                pair[1] *= self.static_gain;
            }

            self.loudness.ensure_sample_rate(rate);
            self.loudness.process_frame(pair);

            let gain = self.current_gain();
            // Gentle 120 Hz Biquad HPF runs ONLY on the outgoing voice during active overlap;
            // completely bypassed with zero overhead in steady playback or non-bass-swap fades.
            let shaped = match self.fade {
                VoiceFadeState::FadeOut {
                    elapsed_frames,
                    total_frames,
                    bass_swap: true,
                    ..
                } if total_frames > 0 => {
                    let progress = (elapsed_frames as f32) / (total_frames as f32);
                    let mix = smoothstep((progress / 0.65).clamp(0.0, 1.0));
                    let hp_l = self.bass_hpf[0].process(f64::from(pair[0]), bass_hpf_coeffs) as f32;
                    let hp_r = self.bass_hpf[1].process(f64::from(pair[1]), bass_hpf_coeffs) as f32;
                    [
                        pair[0] + mix * (hp_l - pair[0]),
                        pair[1] + mix * (hp_r - pair[1]),
                    ]
                }
                _ => pair,
            };

            let mut out = [shaped[0] * gain, shaped[1] * gain];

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
                } => {
                    *elapsed_frames += 1;
                    if *elapsed_frames >= *total_frames {
                        self.fade = VoiceFadeState::Steady;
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
            VoiceFadeState::Steady | VoiceFadeState::FadeIn { .. } => true,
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
        curve: FadeCurve,
        bass_swap: bool,
        loudness_match: bool,
    },
    SetPaused(bool),
    SetVolume(f32),
    StopAll {
        fade_out_ms: u32,
    },
}

/// Atomic telemetry written by the real-time mixer and read by the UI/monitor loop.
#[derive(Debug, Default)]
pub struct MixerTelemetry {
    pub position_ms: AtomicU64,
    pub active_generation: AtomicU64,
    pub active_voice_count: AtomicUsize,
    pub is_master_paused: AtomicBool,
    pub is_crossfading: AtomicBool,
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
}

/// Lock-free multi-voice audio mixer executing on the `cpal` callback thread.
pub struct MultiVoiceMixer {
    sample_rate: u32,
    bass_hpf_coeffs: BiquadCoeffs,
    cmd_rx: HeapCons<MixerCmd>,
    telemetry: Arc<MixerTelemetry>,
    voices: Vec<Voice>,
    limiter: Limiter,
    latest_generation_id: u64,
    pause_gain: f32,
    paused_target: bool,
    pause_step: f32,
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
        let rate = sample_rate.max(1);
        let vol = volume_to_gain(initial_volume);
        // 5 ms full-scale volume slew avoids zipper noise when dragging volume sliders.
        let slew_frames = ((rate as f32) * 0.005).max(1.0);
        let pause_fade_ms = PAUSE_FADE_MS.max(PAUSE_FADE_FLOOR_MS);
        let pause_frames = ((u64::from(rate) * u64::from(pause_fade_ms)) / 1000).max(1) as f32;
        let bass_hpf_coeffs = BiquadCoeffs::high_pass_butterworth(f64::from(BASS_SWAP_HPF_HZ), rate);
        Self {
            sample_rate: rate,
            bass_hpf_coeffs,
            cmd_rx,
            telemetry,
            voices: Vec::with_capacity(4),
            limiter: Limiter::new(rate),
            latest_generation_id: 0,
            pause_gain: 1.0,
            paused_target: false,
            pause_step: 1.0 / pause_frames,
            current_volume: vol,
            target_volume: vol,
            volume_slew_step: 1.0 / slew_frames,
            rms_acc: 0.0,
            rms_samples: 0,
            rms_smooth: 0.0,
        }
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

    /// Reconfigures the mixer's internal sample rate and rate-dependent DSP constants.
    pub fn reconfigure_sample_rate(&mut self, new_rate: u32) {
        let rate = new_rate.max(1);
        if self.sample_rate == rate {
            return;
        }
        let slew_frames = ((rate as f32) * 0.005).max(1.0);
        let pause_fade_ms = PAUSE_FADE_MS.max(PAUSE_FADE_FLOOR_MS);
        let pause_frames = ((u64::from(rate) * u64::from(pause_fade_ms)) / 1000).max(1) as f32;
        self.sample_rate = rate;
        self.bass_hpf_coeffs = BiquadCoeffs::high_pass_butterworth(f64::from(BASS_SWAP_HPF_HZ), rate);
        self.pause_step = 1.0 / pause_frames;
        self.volume_slew_step = 1.0 / slew_frames;
        self.limiter = Limiter::new(rate);
    }

    /// Immediately pauses at zero gain and clears lookahead delay so switching away from
    /// a lost output device never leaks audio onto a fallback endpoint.
    pub fn pause_immediately(&mut self) {
        self.paused_target = true;
        self.pause_gain = 0.0;
        self.voices
            .retain(|v| !matches!(v.fade, VoiceFadeState::FadeOut { .. }));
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

    fn has_audible_outgoing_for(&self, incoming_gen: u64) -> bool {
        !self.is_fully_paused()
            && self.voices.iter().any(|v| {
                v.generation_id != incoming_gen
                    && v.pre_delay_frames == 0
                    && v.current_gain() > 1e-4
                    && (v.pcm_rx.occupied_len() >= 2 || !v.eof.load(Ordering::Relaxed))
            })
    }

    pub fn drain_commands(&mut self) {
        while let Some(cmd) = self.cmd_rx.try_pop() {
            match cmd {
                MixerCmd::AddVoice {
                    mut voice,
                    fade_in_ms,
                } => {
                    if voice.generation_id < self.latest_generation_id {
                        continue;
                    }
                    self.latest_generation_id = self.latest_generation_id.max(voice.generation_id);
                    if voice.sample_rate > 0 && voice.sample_rate != self.sample_rate {
                        self.voices.clear();
                        self.reconfigure_sample_rate(voice.sample_rate);
                    }
                    let fade_frames = self.ms_to_frames(fade_in_ms);
                    voice.begin_fade_in(fade_frames);
                    self.voices.push(*voice);
                }
                MixerCmd::BeginFadeOutOthers {
                    keep_generation,
                    fade_out_ms,
                } => {
                    self.latest_generation_id = self.latest_generation_id.max(keep_generation);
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
                        continue;
                    }
                    self.latest_generation_id = self.latest_generation_id.max(voice.generation_id);

                    let rate_mismatch =
                        voice.sample_rate > 0 && voice.sample_rate != self.sample_rate;
                    if rate_mismatch {
                        self.voices.clear();
                        self.reconfigure_sample_rate(voice.sample_rate);
                    }

                    if self.is_fully_paused() {
                        for v in &mut self.voices {
                            if v.generation_id != voice.generation_id {
                                v.begin_fade_out(0);
                            }
                        }
                        voice.begin_fade_in(0);
                    } else if self.has_audible_outgoing_for(voice.generation_id) {
                        let fade_frames = self.ms_to_frames(crossfade_ms.max(MICRO_RAMP_MS)).max(1);
                        let declick_frames = self.ms_to_frames(DECLICK_FADE_MS).max(1);
                        for v in &mut self.voices {
                            if v.generation_id != voice.generation_id {
                                if matches!(v.fade, VoiceFadeState::FadeOut { .. }) {
                                    v.begin_fade_out(declick_frames);
                                } else {
                                    v.begin_fade_out(fade_frames);
                                }
                            }
                        }
                        voice.begin_fade_in(fade_frames);
                    } else {
                        for v in &mut self.voices {
                            if v.generation_id != voice.generation_id {
                                v.begin_fade_out(0);
                            }
                        }
                        let anti_click_frames = self.ms_to_frames(MICRO_RAMP_MS).max(1);
                        voice.begin_fade_in(anti_click_frames);
                    }
                    self.voices.push(*voice);
                }
                MixerCmd::AutoMixTo {
                    mut voice,
                    crossfade_ms,
                    curve,
                    bass_swap,
                    loudness_match,
                } => {
                    if voice.generation_id < self.latest_generation_id {
                        continue;
                    }
                    self.latest_generation_id = self.latest_generation_id.max(voice.generation_id);

                    let rate_mismatch =
                        voice.sample_rate > 0 && voice.sample_rate != self.sample_rate;
                    if rate_mismatch {
                        self.voices.clear();
                        self.reconfigure_sample_rate(voice.sample_rate);
                    }

                    // Static per-track loudness match computed once at deck entry (zero mid-track slewing).
                    if loudness_match {
                        let outgoing_rms = self
                            .voices
                            .iter()
                            .filter(|v| v.generation_id != voice.generation_id)
                            .max_by_key(|v| {
                                (
                                    u8::from(!matches!(v.fade, VoiceFadeState::FadeOut { .. })),
                                    v.generation_id,
                                )
                            })
                            .map(|v| v.loudness.track_rms())
                            .unwrap_or(0.0);
                        if outgoing_rms > 1e-4 {
                            if !voice.loudness.is_prescanned() {
                                voice.prescan_incoming_loudness(self.sample_rate);
                            }
                            let incoming_rms = voice.loudness.track_rms();
                            if incoming_rms > 1e-4 {
                                let db = compute_match_gain_db(outgoing_rms, incoming_rms);
                                voice.static_gain = 10.0_f32.powf(db / 20.0);
                            }
                        }
                    }

                    if self.is_fully_paused() {
                        for v in &mut self.voices {
                            if v.generation_id != voice.generation_id {
                                v.begin_fade_out(0);
                            }
                        }
                        voice.begin_fade_in(0);
                    } else if self.has_audible_outgoing_for(voice.generation_id) {
                        let fade_frames = self.ms_to_frames(crossfade_ms.max(MICRO_RAMP_MS)).max(1);
                        let declick_frames = self.ms_to_frames(DECLICK_FADE_MS).max(1);
                        let use_bass_swap = bass_swap && crossfade_ms > DECLICK_FADE_MS;
                        for v in &mut self.voices {
                            if v.generation_id != voice.generation_id {
                                // Accelerate any older already-fading tails so rapid skips never pile up.
                                if matches!(v.fade, VoiceFadeState::FadeOut { .. }) {
                                    v.begin_fade_out_curved(
                                        declick_frames,
                                        FadeCurve::EqualPower,
                                        false,
                                    );
                                } else {
                                    v.begin_fade_out_curved(fade_frames, curve, use_bass_swap);
                                }
                            }
                        }
                        voice.begin_fade_in_curved(fade_frames, curve);
                    } else {
                        for v in &mut self.voices {
                            if v.generation_id != voice.generation_id {
                                v.begin_fade_out(0);
                            }
                        }
                        let anti_click_frames = self.ms_to_frames(MICRO_RAMP_MS).max(1);
                        voice.begin_fade_in_curved(anti_click_frames, FadeCurve::EqualPower);
                    }

                    self.voices.push(*voice);
                }
                MixerCmd::SetPaused(paused) => {
                    self.paused_target = paused;
                }
                MixerCmd::SetVolume(vol) => {
                    self.target_volume = volume_to_gain(vol);
                }
                MixerCmd::StopAll { fade_out_ms } => {
                    let fade_frames = self.ms_to_frames(fade_out_ms);
                    for v in &mut self.voices {
                        v.begin_fade_out(fade_frames);
                    }
                }
            }
        }
    }

    /// Renders interleaved stereo `f32` samples into `out`, draining queued commands first.
    pub fn process(&mut self, out: &mut [f32]) {
        self.drain_commands();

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
                // so seeking or skipping while paused never retains superseded ring buffers.
                self.voices
                    .retain(|v| !matches!(v.fade, VoiceFadeState::FadeOut { .. }));
                self.push_rms_frame(0.0, 0.0);
                let limited = self.limiter.process_frame_gated([0.0, 0.0], false);
                frame[0] = limited[0];
                frame[1] = limited[1];
                continue;
            }

            let pause_scale = smoothstep(self.pause_gain);
            if self.paused_target {
                self.pause_gain = (self.pause_gain - self.pause_step).max(0.0);
            } else if self.pause_gain < 1.0 {
                self.pause_gain = (self.pause_gain + self.pause_step).min(1.0);
            }

            let mut sum_l = 0.0_f32;
            let mut sum_r = 0.0_f32;
            let active_before = self.voices.len();
            let mut any_boosted = false;

            let mut idx = 0;
            while idx < self.voices.len() {
                if self.voices[idx].static_gain > 1.0001 {
                    any_boosted = true;
                }
                let (sample, keep) =
                    self.voices[idx].render_frame(self.sample_rate, &self.bass_hpf_coeffs);
                sum_l += sample[0];
                sum_r += sample[1];
                if keep {
                    idx += 1;
                } else {
                    self.voices.swap_remove(idx);
                }
            }

            self.push_rms_frame(sum_l * pause_scale, sum_r * pause_scale);
            let gain = pause_scale * self.current_volume;
            let engage_limiter = active_before > 1 || gain > 1.0 || any_boosted;
            let limited = self
                .limiter
                .process_frame_gated([sum_l * gain, sum_r * gain], engage_limiter);
            frame[0] = limited[0];
            frame[1] = limited[1];
        }

        self.publish_telemetry();
    }

    fn publish_telemetry(&self) {
        let count = self.voices.len();
        self.telemetry
            .active_voice_count
            .store(count, Ordering::Relaxed);
        self.telemetry
            .is_master_paused
            .store(self.paused_target, Ordering::Relaxed);
        self.telemetry
            .is_crossfading
            .store(count > 1, Ordering::Relaxed);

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
            self.telemetry
                .active_voice_eof
                .store(true, Ordering::Relaxed);
            self.telemetry
                .active_voice_rms_bits
                .store(0.0_f32.to_bits(), Ordering::Relaxed);
        }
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
    fn asymmetric_s_curve_and_120hz_biquad_bass_swap_activate_in_overlap_and_bypass_outside() {
        // 1. Asymmetric S-Curve profile: zero-slope endpoints, genuinely asymmetric, no mid-fade dip or clip.
        assert_eq!(asymmetric_s_curve_in(0.0), 0.0);
        assert!((asymmetric_s_curve_in(1.0) - 1.0).abs() < 1e-6);
        assert!((asymmetric_s_curve_out(0.0) - 1.0).abs() < 1e-6);
        assert!(asymmetric_s_curve_out(1.0).abs() < 1e-6);
        assert!(
            asymmetric_s_curve_in(0.25) > asymmetric_s_curve_out(0.75) + 0.03,
            "incoming entry must be asymmetric relative to outgoing tail decay"
        );
        let mut prev_in = -1.0_f32;
        let mut prev_out = 2.0_f32;
        for i in 0..=100 {
            let x = (i as f32) / 100.0;
            let g_in = asymmetric_s_curve_in(x);
            let g_out = asymmetric_s_curve_out(x);
            assert!(g_in >= prev_in - 1e-6, "in curve not monotonic at x={x}");
            assert!(g_out <= prev_out + 1e-6, "out curve not monotonic at x={x}");
            prev_in = g_in;
            prev_out = g_out;
            let power_sum = g_in * g_in + g_out * g_out;
            assert!(
                (0.999..=1.30).contains(&power_sum),
                "asymmetric S-curve power sum out of [1.0, 1.30] at x={x}: {power_sum}"
            );
        }

        // 2. Equal-power sin/cos law for symmetric seek & manual switch curves.
        for i in 0..=100 {
            let x = (i as f32) / 100.0;
            let g_in = equal_power_in(x);
            let g_out = equal_power_out(x);
            assert!(
                ((g_in * g_in + g_out * g_out) - 1.0).abs() < 1e-5,
                "equal-power mismatch at x={x}"
            );
        }

        // 3. 120 Hz Biquad Bass-Swap: bypassed with zero overhead in steady playback,
        //    and progressively high-passes outgoing sub-bass (60 Hz) during active overlap only.
        let rate = 48_000u32;
        let measure_outgoing_rms = |freq_hz: f64, bass_swap: bool| -> (f32, bool) {
            let (mut tx, rx) = HeapRb::<MixerCmd>::new(16).split();
            let tel = Arc::new(MixerTelemetry::new());
            let mut mixer = MultiVoiceMixer::new(rate, rx, tel, 1.0);

            let v_out = make_sine_voice(1, rate, rate as usize * 2, freq_hz, 0.7);
            assert!(tx.try_push(MixerCmd::AddVoice { voice: v_out, fade_in_ms: 0 }).is_ok());
            let mut steady = vec![0.0_f32; 4_800 * 2];
            mixer.process(&mut steady);
            // Outside overlap, biquad state must stay zeroed (100% bypassed).
            let steady_hpf_untouched = mixer.voices[0].bass_hpf[0].z1 == 0.0
                && mixer.voices[0].bass_hpf[0].z2 == 0.0;

            let v_in = make_dc_voice(2, rate as usize * 2, 0.0);
            assert!(
                tx.try_push(MixerCmd::AutoMixTo {
                    voice: v_in,
                    crossfade_ms: 1_000,
                    curve: FadeCurve::AsymmetricS,
                    bass_swap,
                    loudness_match: false,
                })
                .is_ok()
            );

            // Advance to [500ms..750ms] where outgoing Bass-Swap HPF mix is near/at 1.0.
            let mut pre = vec![0.0_f32; (rate as usize * 500 / 1000) * 2];
            mixer.process(&mut pre);
            let win_frames = rate as usize * 250 / 1000;
            let mut win = vec![0.0_f32; win_frames * 2];
            mixer.process(&mut win);
            let energy: f64 = win
                .as_chunks::<2>()
                .0
                .iter()
                .map(|f| f64::from(f[0]) * f64::from(f[0]))
                .sum();
            ((energy / (win_frames as f64)).sqrt() as f32, steady_hpf_untouched)
        };

        let (sub_swapped, untouched_sub) = measure_outgoing_rms(60.0, true);
        let (sub_bypass, _) = measure_outgoing_rms(60.0, false);
        let (hi_swapped, untouched_hi) = measure_outgoing_rms(2_000.0, true);
        let (hi_bypass, _) = measure_outgoing_rms(2_000.0, false);

        assert!(untouched_sub && untouched_hi, "biquad HPF must be completely bypassed outside overlap");
        assert!(
            sub_swapped < sub_bypass * 0.35,
            "expected 60 Hz outgoing sub-bass strongly attenuated by 120 Hz HPF: swapped={sub_swapped}, bypass={sub_bypass}"
        );
        assert!(
            (hi_swapped - hi_bypass).abs() < hi_bypass * 0.05,
            "expected 2 kHz highs transparent under 120 Hz HPF: swapped={hi_swapped}, bypass={hi_bypass}"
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

        // Outgoing track has exactly 1 s of audio left; incoming enters with a 1 s equal-power fade.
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
                    curve: FadeCurve::AsymmetricS,
                    bass_swap: true,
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
        let expected_mid = 0.8 * std::f32::consts::FRAC_1_SQRT_2;
        assert!(
            (out[mid_idx] - expected_mid).abs() < 0.01,
            "equal-power midpoint gain mismatch: got {}, expected {expected_mid}",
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

        // Cold-start via AutoMixTo with no outgoing voice must apply 20ms anti-click fade-in.
        let v1 = make_dc_voice(1, rate as usize * 4, 0.8);
        assert!(
            cmd_tx
                .try_push(MixerCmd::AutoMixTo {
                    voice: v1,
                    crossfade_ms: 400,
                    curve: FadeCurve::EqualPower,
                    bass_swap: false,
                    loudness_match: false,
                })
                .is_ok()
        );

        let cold_frames = (MICRO_RAMP_MS as usize * rate as usize) / 1000;
        let mut cold_buf = vec![0.0_f32; (cold_frames + latency + 480) * 2];
        mixer.process(&mut cold_buf);
        let mut prev = 0.0_f32;
        for frame in cold_buf.as_chunks::<2>().0 {
            assert!((frame[0] - prev).abs() < 0.005, "click during cold-start micro fade-in");
            prev = frame[0];
        }
        assert!((cold_buf[cold_buf.len() - 2] - 0.8).abs() < 1e-5);

        assert!((15..=30).contains(&PAUSE_FADE_MS), "pause/resume fade must be 15-30ms");
        let pause_frames = (PAUSE_FADE_MS as usize * rate as usize) / 1000;
        assert!(cmd_tx.try_push(MixerCmd::SetPaused(true)).is_ok());
        let mut pause_buf = vec![0.0_f32; (pause_frames + latency + 480) * 2];
        mixer.process(&mut pause_buf);

        prev = 0.8_f32;
        for frame in pause_buf.as_chunks::<2>().0 {
            assert!((frame[0] - prev).abs() < 0.005, "click during pause micro-fade");
            prev = frame[0];
        }
        assert!(
            (pause_buf[(latency + pause_frames / 2) * 2] - 0.4).abs() < 0.02,
            "pause midpoint mismatch: {}",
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
        let mut resume_buf = vec![0.0_f32; (pause_frames + latency + 480) * 2];
        mixer.process(&mut resume_buf);

        prev = 0.0;
        for frame in resume_buf.as_chunks::<2>().0 {
            assert!((frame[0] - prev).abs() < 0.005, "click during resume micro-fade");
            prev = frame[0];
        }
        assert!(
            (resume_buf[(latency + pause_frames / 2) * 2] - 0.4).abs() < 0.02,
            "resume midpoint mismatch: {}",
            resume_buf[(latency + pause_frames / 2) * 2]
        );
        assert!((resume_buf[(latency + pause_frames) * 2] - 0.8).abs() < 1e-5);
        assert!(!telemetry.is_master_paused.load(Ordering::Relaxed));
        assert!(telemetry.position_ms.load(Ordering::Relaxed) > pos_while_paused);

        // Mid-fade pause -> immediate resume reverses cleanly from partial pause_gain with zero click.
        assert!(cmd_tx.try_push(MixerCmd::SetPaused(true)).is_ok());
        let mut half_pause = vec![0.0_f32; (pause_frames / 2) * 2];
        mixer.process(&mut half_pause);
        assert!(cmd_tx.try_push(MixerCmd::SetPaused(false)).is_ok());
        let mut recover = vec![0.0_f32; (pause_frames + latency) * 2];
        mixer.process(&mut recover);
        prev = half_pause[half_pause.len() - 2];
        for frame in recover.as_chunks::<2>().0 {
            assert!((frame[0] - prev).abs() < 0.005, "click on mid-fade resume");
            prev = frame[0];
        }
        assert!((recover[recover.len() - 2] - 0.8).abs() < 1e-5);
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

        let mut tail = vec![0.0_f32; (rate as usize / 2) * 2];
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

        let crossfade_ms = MANUAL_SWITCH_CROSSFADE_MS;
        assert!((300..=500).contains(&crossfade_ms));
        let rb3 = HeapRb::<f32>::new(rate as usize * 3 * 2 + 16);
        let (mut prod3, cons3) = rb3.split();
        prod3.push_slice(&vec![0.6_f32; rate as usize * 3 * 2]);
        let v3 = Box::new(Voice::new(3, cons3, Arc::new(AtomicBool::new(true)), 0, 3_000));
        assert!(
            cmd_tx
                .try_push(MixerCmd::CrossfadeTo {
                    voice: v3,
                    crossfade_ms,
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
        let expected_mid = 0.6 * std::f32::consts::SQRT_2;
        assert!(
            (mid_sample - expected_mid).abs() < 0.01,
            "equal-power overlap midpoint mismatch: got {mid_sample}, expected {expected_mid}"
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

        // 1. 600 ms of -66 dBFS digital silence (0.0005 < 0.001) + 400 ms of -50 dBFS soft intro (0.0031 >= 0.001)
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
            let s = ((TAU * 440.0 * ((i + 5) as f64)) / f64::from(rate)).sin() as f32 * 0.004;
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
            "first post-trim frame must be >= -60 dBFS, got {}",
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
    fn static_loudness_match_computes_once_at_entry_with_zero_pumping_and_single_voice_bypasses_limiter() {
        let rate = 48_000u32;
        let (mut tx, rx) = HeapRb::<MixerCmd>::new(16).split();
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

        // 2. AutoMixTo with loudness_match=true matches a quieter incoming track (0.15) toward
        //    outgoing gated body loudness (~0.40) by a static gain computed ONCE at deck entry,
        //    with zero mid-track gain slewing or pumping even after a quiet outgoing outro tail.
        let (mut tx2, rx2) = HeapRb::<MixerCmd>::new(16).split();
        let tel2 = Arc::new(MixerTelemetry::new());
        let mut mixer2 = MultiVoiceMixer::new(rate, rx2, Arc::clone(&tel2), 1.0);

        // Outgoing track: 500ms loud body (0.40) + 400ms quiet outro tail (0.01 < -35 dBFS).
        let body_frames = rate as usize / 2;
        let tail_frames = (rate as usize * 400) / 1000;
        let rb_out = HeapRb::<f32>::new((body_frames + tail_frames) * 2 + 16);
        let (mut prod_out, cons_out) = rb_out.split();
        let mut pcm_out = Vec::with_capacity((body_frames + tail_frames) * 2);
        for i in 0..body_frames {
            let s = ((TAU * 1_000.0 * (i as f64)) / f64::from(rate)).sin() as f32 * 0.40;
            pcm_out.push(s);
            pcm_out.push(s);
        }
        for i in 0..tail_frames {
            let s = ((TAU * 1_000.0 * (i as f64)) / f64::from(rate)).sin() as f32 * 0.01;
            pcm_out.push(s);
            pcm_out.push(s);
        }
        prod_out.push_slice(&pcm_out);
        let v_out = Box::new(Voice::new(1, cons_out, Arc::new(AtomicBool::new(true)), 0, 900));
        assert!(tx2.try_push(MixerCmd::AddVoice { voice: v_out, fade_in_ms: 0 }).is_ok());
        let mut play_out = vec![0.0_f32; (body_frames + tail_frames / 2) * 2];
        mixer2.process(&mut play_out);

        // Incoming track: quieter steady 0.15 amplitude (diff ~ +8.5 dB, clamped to +6.0 dB = 1.995x).
        let v_in = make_sine_voice(2, rate, rate as usize * 3, 1_000.0, 0.15);
        assert!(
            tx2.try_push(MixerCmd::AutoMixTo {
                voice: v_in,
                crossfade_ms: 200,
                curve: FadeCurve::AsymmetricS,
                bass_swap: true,
                loudness_match: true,
            })
            .is_ok()
        );
        let mut xfade = vec![0.0_f32; ((rate as usize * 300) / 1000) * 2];
        mixer2.process(&mut xfade);

        let entry_gain = mixer2.voices[0].static_gain;
        assert!(
            entry_gain > 1.8 && entry_gain <= 2.01,
            "expected static boost clamped near +6 dB (~1.995x), got {entry_gain}"
        );

        let measure_rms = |buf: &[f32]| -> f32 {
            let sum: f64 = buf
                .as_chunks::<2>()
                .0
                .iter()
                .map(|f| f64::from(f[0]) * f64::from(f[0]))
                .sum();
            (sum / ((buf.len() / 2) as f64)).sqrt() as f32
        };

        let mut early = vec![0.0_f32; 9_600 * 2];
        mixer2.process(&mut early);
        let mut mid = vec![0.0_f32; 24_000 * 2];
        mixer2.process(&mut mid);
        let mut late = vec![0.0_f32; 9_600 * 2];
        mixer2.process(&mut late);

        let rms_early = measure_rms(&early);
        let rms_late = measure_rms(&late);
        assert_eq!(
            mixer2.voices[0].static_gain.to_bits(),
            entry_gain.to_bits(),
            "static_gain must never slew or change mid-track"
        );
        assert!(
            (rms_early - rms_late).abs() < 1e-4,
            "mid-track loudness drifted/pumped: early={rms_early}, late={rms_late}"
        );
    }

    #[test]
    fn bidirectional_seek_micro_crossfade_sample_continuity_zero_click() {
        let rate = 48_000u32;
        let (mut tx, rx) = HeapRb::<MixerCmd>::new(32).split();
        let tel = Arc::new(MixerTelemetry::new());
        let mut mixer = MultiVoiceMixer::new(rate, rx, Arc::clone(&tel), 1.0);
        assert!((25..=40).contains(&SEEK_CROSSFADE_MS), "seek crossfade must be 25-40ms");

        // Start playing positive DC (+0.65) -> forward seek to negative DC (-0.65) -> rapid backward seek back to +0.65.
        let v1 = make_dc_voice(1, rate as usize * 2, 0.65);
        assert!(tx.try_push(MixerCmd::AddVoice { voice: v1, fade_in_ms: 0 }).is_ok());
        let mut warm = vec![0.0_f32; 1_024 * 2];
        mixer.process(&mut warm);
        let mut prev_l = warm[warm.len() - 2];
        let mut max_step = 0.0_f32;

        // Forward seek (Gen 2): opposite polarity worst-case click stress test.
        let v_fwd = make_dc_voice(2, rate as usize * 2, -0.65);
        assert!(
            tx.try_push(MixerCmd::AutoMixTo {
                voice: v_fwd,
                crossfade_ms: SEEK_CROSSFADE_MS,
                curve: FadeCurve::EqualPower,
                bass_swap: false,
                loudness_match: false,
            })
            .is_ok()
        );
        let seek_frames = (rate as usize * SEEK_CROSSFADE_MS as usize) / 1000;
        let mut fwd_half = vec![0.0_f32; (seek_frames / 2) * 2];
        mixer.process(&mut fwd_half);
        for frame in fwd_half.as_chunks::<2>().0 {
            max_step = max_step.max((frame[0] - prev_l).abs());
            prev_l = frame[0];
        }

        // Rapid consecutive backward seek mid-fade (Gen 3): must cancel prior seek smoothly with zero pop.
        let v_bwd = make_dc_voice(3, rate as usize * 2, 0.65);
        assert!(
            tx.try_push(MixerCmd::AutoMixTo {
                voice: v_bwd,
                crossfade_ms: SEEK_CROSSFADE_MS,
                curve: FadeCurve::EqualPower,
                bass_swap: false,
                loudness_match: false,
            })
            .is_ok()
        );
        let mut bwd_settle = vec![0.0_f32; (seek_frames * 2 + 480) * 2];
        mixer.process(&mut bwd_settle);
        for frame in bwd_settle.as_chunks::<2>().0 {
            max_step = max_step.max((frame[0] - prev_l).abs());
            prev_l = frame[0];
        }

        assert!(
            max_step < 0.015,
            "step discontinuity/click during bidirectional rapid seek: max_step={max_step}"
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
                curve: FadeCurve::EqualPower,
                bass_swap: false,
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
}
