use std::f32::consts::{FRAC_PI_2, PI};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};

use ringbuf::HeapCons;
use ringbuf::traits::{Consumer, Observer};

/// Internal anti-click micro-ramp duration in milliseconds (20ms).
pub const MICRO_RAMP_MS: u32 = 20;

/// Smooth cosine fade-out duration in milliseconds when pausing (~200ms).
pub const PAUSE_FADE_OUT_MS: u32 = 200;

/// Smooth cosine fade-in duration in milliseconds when resuming (~160ms).
pub const RESUME_FADE_IN_MS: u32 = 160;

/// Overlap crossfade duration in milliseconds for intra-track fast seeks (25ms).
pub const SEEK_CROSSFADE_MS: u32 = 25;

/// Default crossfade duration in milliseconds for rapid skip transitions (250ms).
pub const RAPID_SKIP_CROSSFADE_MS: u32 = 250;

/// Default fade-out duration in milliseconds for manual track skips / sweeps (350ms).
pub const MANUAL_SKIP_FADE_MS: u32 = 350;

/// Minimum manual track-switch crossfade duration in milliseconds (450ms).
pub const MANUAL_SWITCH_MIN_MS: u32 = 450;

/// Maximum manual track-switch crossfade duration in milliseconds (800ms).
pub const MANUAL_SWITCH_MAX_MS: u32 = 800;

/// 4th-order Linkwitz-Riley crossover frequency in Hz for Bass-Swap low/high split (230 Hz).
pub const BASS_SWAP_CROSSOVER_HZ: f32 = 230.0;

/// Minimum crossfade overlap in milliseconds to engage Bass-Swap (1200ms).
pub const BASS_SWAP_MIN_OVERLAP_MS: u32 = 1200;

/// Ambient glue wet mix gain during natural auto-advance overlap (0.16).
pub const AMBIENT_GLUE_NATURAL_WET: f32 = 0.16;

/// Ambient glue wet mix gain during manual track-switch overlap (0.10).
pub const AMBIENT_GLUE_MANUAL_WET: f32 = 0.10;

/// Near-silence threshold in dBFS (`-45.0 dBFS`) for incoming leading-silence trim.
pub const LEADING_SILENCE_THRESHOLD_DBFS: f32 = -45.0;

/// Linear amplitude threshold corresponding to `-45.0 dBFS` (`10^(-45/20)`).
pub const LEADING_SILENCE_THRESHOLD_LINEAR: f32 = 0.005_623_413_3;

/// Maximum leading silence trimmed when arming an incoming track (2,500ms).
pub const MAX_LEADING_SILENCE_TRIM_MS: u32 = 2_500;

/// Outro silence threshold in dBFS (`-38.0 dBFS`) for adaptive early auto-mix detection.
pub const OUTRO_SILENCE_THRESHOLD_DBFS: f32 = -38.0;

/// Linear RMS threshold corresponding to `-38.0 dBFS` (`10^(-38/20)`).
pub const OUTRO_SILENCE_THRESHOLD_LINEAR: f32 = 0.012_589_254;

/// Soft-clip ceiling linear passthrough knee (0.92).
pub const MASTER_CEILING_KNEE: f32 = 0.92;

/// Maximum loudness matching gain adjustment in dB (`±6.0 dB`).
pub const MAX_LOUDNESS_MATCH_DB: f32 = 6.0;

/// Loudness match return slew rate in dB per second (`1.5 dB/s`).
pub const LOUDNESS_SLEW_DB_PER_SEC: f32 = 1.5;

const AMBIENT_GLUE_DELAY_L_MS: u32 = 73;
const AMBIENT_GLUE_DELAY_R_MS: u32 = 109;
const AMBIENT_GLUE_DAMPING_HZ: f32 = 3_000.0;
const AMBIENT_GLUE_CROSS_FEEDBACK: f32 = 0.22;
const AMBIENT_GLUE_DECAY_MS: u32 = 180;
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
}

/// Precomputed 4th-order Linkwitz-Riley (24 dB/oct) crossover coefficients (`Q = 1/sqrt(2)`).
#[derive(Debug, Clone, Copy)]
pub struct Lr4Coeffs {
    lp: BiquadCoeffs,
    hp: BiquadCoeffs,
}

impl Lr4Coeffs {
    /// Computes cascaded 2nd-order Butterworth (`Q = 1/sqrt(2)`) coefficients at `crossover_hz`.
    pub fn new(crossover_hz: f32, sample_rate: u32) -> Self {
        let rate = f64::from(sample_rate.max(1));
        let fc = f64::from(crossover_hz).clamp(1.0, rate * 0.45);
        let w0 = (2.0 * std::f64::consts::PI * fc) / rate;
        let (sin_w0, cos_w0) = w0.sin_cos();
        let alpha = sin_w0 / std::f64::consts::SQRT_2;
        let a0 = 1.0 + alpha;
        let a1 = (-2.0 * cos_w0) / a0;
        let a2 = (1.0 - alpha) / a0;

        let lp_b0 = (1.0 - cos_w0) / (2.0 * a0);
        let lp = BiquadCoeffs {
            b0: lp_b0,
            b1: 2.0 * lp_b0,
            b2: lp_b0,
            a1,
            a2,
        };

        let hp_b0 = (1.0 + cos_w0) / (2.0 * a0);
        let hp = BiquadCoeffs {
            b0: hp_b0,
            b1: -2.0 * hp_b0,
            b2: hp_b0,
            a1,
            a2,
        };

        Self { lp, hp }
    }
}

/// Stereo 4th-order Linkwitz-Riley crossover (`24 dB/oct`) using `f64` TDF-II biquads.
#[derive(Debug, Clone, Copy, Default)]
pub struct Lr4Crossover {
    lp: [[BiquadState; 2]; 2],
    hp: [[BiquadState; 2]; 2],
}

impl Lr4Crossover {
    pub fn new() -> Self {
        Self::default()
    }

    /// Splits one stereo frame into `(low, high)` bands whose sum `low + high` has flat `0 dB`
    /// all-pass magnitude across frequency.
    #[inline]
    pub fn process_stereo(
        &mut self,
        pair: [f32; 2],
        coeffs: &Lr4Coeffs,
    ) -> ([f32; 2], [f32; 2]) {
        let mut low = [0.0_f32; 2];
        let mut high = [0.0_f32; 2];
        for ch in 0..2 {
            let x = f64::from(pair[ch]);
            let l1 = self.lp[0][ch].process(x, &coeffs.lp);
            let l2 = self.lp[1][ch].process(l1, &coeffs.lp);
            let h1 = self.hp[0][ch].process(x, &coeffs.hp);
            let h2 = self.hp[1][ch].process(h1, &coeffs.hp);
            low[ch] = l2 as f32;
            high[ch] = h2 as f32;
        }
        (low, high)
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
    fn is_primed(&self) -> bool {
        self.frames_seen > 0 || self.prescanned
    }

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

/// Overlap-only prime-tap stereo delay (`73 ms` L / `109 ms` R, `~35 KB <= 48 KB` @ 48 kHz)
/// with warm LP damping and gentle stereo cross-feedback (`0.22`), fed only from outgoing highs
/// while both outgoing and incoming voices are simultaneously active.
pub struct AmbientGlueUnit {
    buf_l: Vec<f32>,
    buf_r: Vec<f32>,
    idx_l: usize,
    idx_r: usize,
    damp_alpha: f32,
    damp_l: f32,
    damp_r: f32,
    active: bool,
    current_wet_gain: f32,
    target_wet_gain: f32,
    attack_step: f32,
    decay_step: f32,
}

impl AmbientGlueUnit {
    pub fn new(sample_rate: u32) -> Self {
        let rate = sample_rate.max(1);
        let delay_l = ((u64::from(rate) * u64::from(AMBIENT_GLUE_DELAY_L_MS)) / 1000).max(1) as usize;
        let delay_r = ((u64::from(rate) * u64::from(AMBIENT_GLUE_DELAY_R_MS)) / 1000).max(1) as usize;

        let rate_f = rate as f32;
        let fc = AMBIENT_GLUE_DAMPING_HZ.clamp(1.0, rate_f * 0.45);
        let damp_alpha = (1.0 - (-2.0 * PI * fc / rate_f).exp()).clamp(0.0, 1.0);
        let attack_frames = ((u64::from(rate) * u64::from(MICRO_RAMP_MS)) / 1000).max(1) as f32;
        let decay_frames =
            ((u64::from(rate) * u64::from(AMBIENT_GLUE_DECAY_MS)) / 1000).max(1) as f32;

        Self {
            buf_l: vec![0.0; delay_l],
            buf_r: vec![0.0; delay_r],
            idx_l: 0,
            idx_r: 0,
            damp_alpha,
            damp_l: 0.0,
            damp_r: 0.0,
            active: false,
            current_wet_gain: 0.0,
            target_wet_gain: 0.0,
            attack_step: 1.0 / attack_frames,
            decay_step: 1.0 / decay_frames,
        }
    }

    #[inline]
    pub fn is_active(&self) -> bool {
        self.active
    }

    /// Returns allocated delay-line storage in bytes.
    pub fn buffer_bytes(&self) -> usize {
        (self.buf_l.len() + self.buf_r.len()) * std::mem::size_of::<f32>()
    }

    fn set_target_wet(&mut self, wet_gain: f32) {
        let clamped = wet_gain.clamp(0.0, 1.0);
        self.target_wet_gain = clamped;
        if clamped > 1e-6 {
            self.active = true;
        }
    }

    fn fade_out_fast(&mut self, fade_frames: u64) {
        self.target_wet_gain = 0.0;
        if !self.active {
            return;
        }
        if fade_frames == 0 || self.current_wet_gain <= 1e-6 {
            self.clear();
        } else {
            self.decay_step = (self.current_wet_gain / (fade_frames as f32)).max(self.decay_step);
        }
    }

    pub fn clear(&mut self) {
        self.active = false;
        self.current_wet_gain = 0.0;
        self.target_wet_gain = 0.0;
        self.damp_l = 0.0;
        self.damp_r = 0.0;
        self.idx_l = 0;
        self.idx_r = 0;
        self.buf_l.fill(0.0);
        self.buf_r.fill(0.0);
    }

    /// Advances one stereo frame. Feeds `outgoing_highs` only while `overlap_active` is `true`
    /// and `target_wet_gain > 0`, smoothly decaying and clearing to `0.0` once single-voice.
    #[inline]
    pub fn step(&mut self, outgoing_highs: [f32; 2], overlap_active: bool) -> [f32; 2] {
        if !self.active {
            return [0.0, 0.0];
        }

        let feeding = overlap_active && self.target_wet_gain > 1e-6;
        if feeding {
            let step = (self.target_wet_gain * self.attack_step).max(1e-6);
            if (self.current_wet_gain - self.target_wet_gain).abs() <= step {
                self.current_wet_gain = self.target_wet_gain;
            } else if self.current_wet_gain < self.target_wet_gain {
                self.current_wet_gain += step;
            } else {
                self.current_wet_gain -= step;
            }
        } else {
            let step = self.decay_step.max(1e-6);
            self.current_wet_gain = (self.current_wet_gain - step).max(0.0);
            if self.current_wet_gain <= 1e-6 {
                self.clear();
                return [0.0, 0.0];
            }
        }

        let delayed_l = self.buf_l[self.idx_l];
        let delayed_r = self.buf_r[self.idx_r];

        self.damp_l += self.damp_alpha * (delayed_l - self.damp_l);
        self.damp_r += self.damp_alpha * (delayed_r - self.damp_r);

        let send = if feeding { outgoing_highs } else { [0.0, 0.0] };
        self.buf_l[self.idx_l] = send[0] + self.damp_r * AMBIENT_GLUE_CROSS_FEEDBACK;
        self.buf_r[self.idx_r] = send[1] + self.damp_l * AMBIENT_GLUE_CROSS_FEEDBACK;

        self.idx_l += 1;
        if self.idx_l >= self.buf_l.len() {
            self.idx_l = 0;
        }
        self.idx_r += 1;
        if self.idx_r >= self.buf_r.len() {
            self.idx_r = 0;
        }

        [
            self.damp_l * self.current_wet_gain,
            self.damp_r * self.current_wet_gain,
        ]
    }
}

/// Master soft-clip ceiling: linear passthrough for `|x| <= 0.92`, smooth `C^1` `tanh`
/// soft-knee compression above `0.92` asymptotically bounded by `±1.0`.
#[inline]
pub fn soft_clip_ceiling(x: f32) -> f32 {
    if x.is_nan() {
        return 0.0;
    }
    let abs_x = x.abs();
    if abs_x <= MASTER_CEILING_KNEE {
        x
    } else {
        let headroom = 1.0 - MASTER_CEILING_KNEE;
        let compressed =
            MASTER_CEILING_KNEE + headroom * ((abs_x - MASTER_CEILING_KNEE) / headroom).tanh();
        compressed.copysign(x).clamp(-1.0, 1.0)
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

/// Equal-power fade-in curve: `sin(t * pi / 2)` for `t in [0.0, 1.0]`.
#[inline]
pub fn equal_power_fade_in(t: f32) -> f32 {
    let clamped = t.clamp(0.0, 1.0);
    (clamped * FRAC_PI_2).sin()
}

/// Equal-power fade-out curve: `cos(t * pi / 2)` for `t in [0.0, 1.0]`.
#[inline]
pub fn equal_power_fade_out(t: f32) -> f32 {
    let clamped = t.clamp(0.0, 1.0);
    (clamped * FRAC_PI_2).cos()
}

/// Raised-cosine S-curve micro-ramp: `0.5 * (1 - cos(t * pi))` for `t in [0.0, 1.0]`.
#[inline]
pub fn cosine_micro_ramp(t: f32) -> f32 {
    let clamped = t.clamp(0.0, 1.0);
    0.5 * (1.0 - (clamped * PI).cos())
}

/// Aligned constant-power bass-swap progress: maps `t` smoothly over `[0.25, 0.75]`
/// via `cosine_micro_ramp` for `sin`/`cos` equal-power sub-bass handoff.
#[inline]
fn aligned_bass_swap_progress(t: f32) -> f32 {
    let w = ((t.clamp(0.0, 1.0) - 0.25) / 0.50).clamp(0.0, 1.0);
    cosine_micro_ramp(w)
}

/// Per-voice fade envelope state.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum VoiceFadeState {
    Steady,
    FadeIn {
        elapsed_frames: u64,
        total_frames: u64,
        bass_swap: bool,
    },
    FadeOut {
        start_low_gain: f32,
        start_high_gain: f32,
        elapsed_frames: u64,
        total_frames: u64,
        bass_swap: bool,
    },
}

/// Single active audio stream voice owned by the real-time mixer thread.
pub struct Voice {
    pub generation_id: u64,
    pub pcm_rx: HeapCons<f32>,
    pub eof: Arc<AtomicBool>,
    pub played_frames: u64,
    pub start_offset_frames: u64,
    pub duration_ms: u64,
    pub fade: VoiceFadeState,
    pub pre_delay_frames: u64,
    pub loudness: LoudnessMeter,
    crossover: Lr4Crossover,
    loudness_gain: f64,
    loudness_slew_factor: f64,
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
            pcm_rx,
            eof,
            played_frames: 0,
            start_offset_frames,
            duration_ms,
            fade: VoiceFadeState::Steady,
            pre_delay_frames: 0,
            loudness: LoudnessMeter::new(48_000),
            crossover: Lr4Crossover::new(),
            loudness_gain: 1.0,
            loudness_slew_factor: 1.0,
            last_output: [0.0; 2],
            underrun_hold: [0.0; 2],
            underrun_active: false,
            underrun_recovery_elapsed: 0,
            underrun_recovery_total: 0,
        }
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

    fn set_loudness_match_db(&mut self, gain_db: f32, sample_rate: u32) {
        let clamped_db = f64::from(gain_db.clamp(-MAX_LOUDNESS_MATCH_DB, MAX_LOUDNESS_MATCH_DB));
        if clamped_db.abs() <= 1e-4 {
            self.loudness_gain = 1.0;
            self.loudness_slew_factor = 1.0;
            return;
        }
        self.loudness_gain = 10.0_f64.powf(clamped_db / 20.0);
        let rate = f64::from(sample_rate.max(1));
        // Slew back toward 1.0 (0 dB) at 1.5 dB/s: positive step if gain < 1, negative if gain > 1.
        let signed_db_per_frame = if self.loudness_gain < 1.0 {
            f64::from(LOUDNESS_SLEW_DB_PER_SEC) / rate
        } else {
            -f64::from(LOUDNESS_SLEW_DB_PER_SEC) / rate
        };
        self.loudness_slew_factor = 10.0_f64.powf(signed_db_per_frame / 20.0);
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

    /// Returns `(low_band_gain, high_band_gain)` in `[0.0, 1.0]`.
    #[inline]
    pub fn current_band_gains(&self) -> (f32, f32) {
        match self.fade {
            VoiceFadeState::Steady => (1.0, 1.0),
            VoiceFadeState::FadeIn {
                elapsed_frames,
                total_frames,
                bass_swap,
            } => {
                if total_frames == 0 {
                    (1.0, 1.0)
                } else {
                    let t = elapsed_frames as f32 / total_frames as f32;
                    if bass_swap {
                        (
                            equal_power_fade_in(aligned_bass_swap_progress(t)),
                            equal_power_fade_in(t),
                        )
                    } else {
                        let g = equal_power_fade_in(t);
                        (g, g)
                    }
                }
            }
            VoiceFadeState::FadeOut {
                start_low_gain,
                start_high_gain,
                elapsed_frames,
                total_frames,
                bass_swap,
            } => {
                if total_frames == 0 {
                    (0.0, 0.0)
                } else {
                    let t = elapsed_frames as f32 / total_frames as f32;
                    if bass_swap {
                        (
                            start_low_gain * equal_power_fade_out(aligned_bass_swap_progress(t)),
                            start_high_gain * equal_power_fade_out(t),
                        )
                    } else {
                        let g = equal_power_fade_out(t);
                        (start_low_gain * g, start_high_gain * g)
                    }
                }
            }
        }
    }

    /// Returns the instantaneous full/high-band envelope gain `[0.0, 1.0]` for this voice.
    #[inline]
    pub fn current_gain(&self) -> f32 {
        let (low, high) = self.current_band_gains();
        low.max(high)
    }

    /// Transitions this voice into standard Equal-Power `FadeOut`.
    pub fn begin_fade_out(&mut self, fade_out_frames: u64) {
        self.begin_fade_out_styled(fade_out_frames, false);
    }

    /// Transitions this voice into `FadeOut` (optionally with 230 Hz LR4 Bass-Swap),
    /// capturing instantaneous band gains so mid-fade interruptions never produce DC clicks.
    pub fn begin_fade_out_styled(&mut self, fade_out_frames: u64, bass_swap: bool) {
        if self.pre_delay_frames > 0 {
            self.pre_delay_frames = 0;
            self.fade = VoiceFadeState::FadeOut {
                start_low_gain: 0.0,
                start_high_gain: 0.0,
                elapsed_frames: 0,
                total_frames: 0,
                bass_swap: false,
            };
            return;
        }
        let (start_low_gain, start_high_gain) = self.current_band_gains();
        if fade_out_frames == 0 || start_low_gain.max(start_high_gain) <= 1e-6 {
            self.fade = VoiceFadeState::FadeOut {
                start_low_gain: 0.0,
                start_high_gain: 0.0,
                elapsed_frames: 0,
                total_frames: 0,
                bass_swap: false,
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
        self.fade = VoiceFadeState::FadeOut {
            start_low_gain,
            start_high_gain,
            elapsed_frames: 0,
            total_frames: target_frames,
            bass_swap,
        };
    }

    /// Configures standard Equal-Power `FadeIn` envelope if `fade_in_frames > 0`, otherwise `Steady`.
    pub fn begin_fade_in(&mut self, fade_in_frames: u64) {
        self.begin_fade_in_styled(fade_in_frames, false);
    }

    /// Configures `FadeIn` envelope (optionally with 230 Hz LR4 Bass-Swap crossover).
    pub fn begin_fade_in_styled(&mut self, fade_in_frames: u64, bass_swap: bool) {
        if fade_in_frames == 0 {
            self.fade = VoiceFadeState::Steady;
        } else {
            self.fade = VoiceFadeState::FadeIn {
                elapsed_frames: 0,
                total_frames: fade_in_frames,
                bass_swap,
            };
        }
    }

    /// Renders one stereo frame `([L, R], high_band_for_ambient, keep_alive)`.
    #[inline]
    fn render_frame(
        &mut self,
        sample_rate: u32,
        crossover_coeffs: &Lr4Coeffs,
    ) -> ([f32; 2], [f32; 2], bool) {
        if let VoiceFadeState::FadeOut {
            elapsed_frames,
            total_frames,
            ..
        } = self.fade
        {
            if total_frames == 0 || elapsed_frames >= total_frames {
                return ([0.0, 0.0], [0.0, 0.0], false);
            }
        }

        if self.pre_delay_frames > 0 {
            self.pre_delay_frames -= 1;
            return ([0.0, 0.0], [0.0, 0.0], true);
        }

        let rate = sample_rate.max(1);
        let recovery_frames = ((u64::from(rate) * u64::from(UNDERRUN_RECOVERY_MS)) / 1000).max(1) as u32;

        if self.pcm_rx.occupied_len() >= 2 {
            let mut pair = [0.0_f32; 2];
            self.pcm_rx.pop_slice(&mut pair);
            self.played_frames += 1;

            self.loudness.ensure_sample_rate(rate);
            self.loudness.process_frame(pair);

            // Continuously warm LR4 crossover on every active frame so mid-stream Bass-Swap
            // transitions start with zero transient, while non-bass-swap playback passes direct.
            let (low, high) = self.crossover.process_stereo(pair, crossover_coeffs);
            let (low_gain, high_gain) = self.current_band_gains();

            let mut out = if (low_gain - high_gain).abs() <= 1e-6 {
                [pair[0] * high_gain, pair[1] * high_gain]
            } else {
                [
                    low[0] * low_gain + high[0] * high_gain,
                    low[1] * low_gain + high[1] * high_gain,
                ]
            };

            let l_gain = self.loudness_gain as f32;
            out[0] *= l_gain;
            out[1] *= l_gain;
            let high_out = [high[0] * high_gain * l_gain, high[1] * high_gain * l_gain];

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
                VoiceFadeState::Steady => {
                    if (self.loudness_gain - 1.0).abs() > 1e-9 {
                        if self.loudness_slew_factor > 1.0 {
                            self.loudness_gain =
                                (self.loudness_gain * self.loudness_slew_factor).min(1.0);
                        } else if self.loudness_slew_factor < 1.0 {
                            self.loudness_gain =
                                (self.loudness_gain * self.loudness_slew_factor).max(1.0);
                        }
                        if (self.loudness_gain - 1.0).abs() <= 1e-9 {
                            self.loudness_gain = 1.0;
                            self.loudness_slew_factor = 1.0;
                        }
                    }
                    true
                }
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
            return (out, high_out, keep);
        }

        if self.eof.load(Ordering::Acquire) {
            return ([0.0, 0.0], [0.0, 0.0], false);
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
        (self.last_output, [0.0, 0.0], keep)
    }
}

/// Master smooth cosine fade ramp (~200ms pause fade-out, ~160ms resume fade-in).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MasterRamp {
    Playing,
    Paused,
    RampingToPause {
        start_gain: f32,
        elapsed_frames: u64,
        total_frames: u64,
    },
    RampingToPlay {
        start_gain: f32,
        elapsed_frames: u64,
        total_frames: u64,
    },
}

impl MasterRamp {
    #[inline]
    pub fn current_gain(&self) -> f32 {
        match *self {
            Self::Playing => 1.0,
            Self::Paused => 0.0,
            Self::RampingToPause {
                start_gain,
                elapsed_frames,
                total_frames,
            } => {
                if total_frames == 0 {
                    0.0
                } else {
                    start_gain
                        * (1.0 - cosine_micro_ramp(elapsed_frames as f32 / total_frames as f32))
                }
            }
            Self::RampingToPlay {
                start_gain,
                elapsed_frames,
                total_frames,
            } => {
                if total_frames == 0 {
                    1.0
                } else {
                    start_gain
                        + (1.0 - start_gain)
                            * cosine_micro_ramp(elapsed_frames as f32 / total_frames as f32)
                }
            }
        }
    }

    pub fn set_paused(&mut self, paused: bool, ramp_frames: u64) {
        if paused {
            match *self {
                Self::Paused | Self::RampingToPause { .. } => {}
                Self::Playing | Self::RampingToPlay { .. } => {
                    let start_gain = self.current_gain();
                    if ramp_frames == 0 || start_gain <= 1e-6 {
                        *self = Self::Paused;
                    } else {
                        *self = Self::RampingToPause {
                            start_gain,
                            elapsed_frames: 0,
                            total_frames: ramp_frames,
                        };
                    }
                }
            }
        } else {
            match *self {
                Self::Playing | Self::RampingToPlay { .. } => {}
                Self::Paused | Self::RampingToPause { .. } => {
                    let start_gain = self.current_gain();
                    if ramp_frames == 0 {
                        *self = Self::Playing;
                    } else {
                        *self = Self::RampingToPlay {
                            start_gain,
                            elapsed_frames: 0,
                            total_frames: ramp_frames,
                        };
                    }
                }
            }
        }
    }

    /// Returns `None` when fully `Paused` (so voices freeze without advancing),
    /// or `Some(gain)` while playing / ramping.
    #[inline]
    fn next_gain_and_advance(&mut self) -> Option<f32> {
        match *self {
            Self::Paused => None,
            Self::Playing => Some(1.0),
            Self::RampingToPause {
                start_gain,
                elapsed_frames,
                total_frames,
            } => {
                let g = if total_frames == 0 {
                    0.0
                } else {
                    start_gain
                        * (1.0 - cosine_micro_ramp(elapsed_frames as f32 / total_frames as f32))
                };
                let next = elapsed_frames + 1;
                if next >= total_frames {
                    *self = Self::Paused;
                } else {
                    *self = Self::RampingToPause {
                        start_gain,
                        elapsed_frames: next,
                        total_frames,
                    };
                }
                Some(g)
            }
            Self::RampingToPlay {
                start_gain,
                elapsed_frames,
                total_frames,
            } => {
                let g = if total_frames == 0 {
                    1.0
                } else {
                    start_gain
                        + (1.0 - start_gain)
                            * cosine_micro_ramp(elapsed_frames as f32 / total_frames as f32)
                };
                let next = elapsed_frames + 1;
                if next >= total_frames {
                    *self = Self::Playing;
                } else {
                    *self = Self::RampingToPlay {
                        start_gain,
                        elapsed_frames: next,
                        total_frames,
                    };
                }
                Some(g)
            }
        }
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
        bass_swap: bool,
        ambient_wet_gain: f32,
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
}

impl MixerTelemetry {
    pub fn new() -> Self {
        Self::default()
    }
}

/// Lock-free multi-voice audio mixer executing on the `cpal` callback thread.
pub struct MultiVoiceMixer {
    sample_rate: u32,
    lr4_coeffs: Lr4Coeffs,
    cmd_rx: HeapCons<MixerCmd>,
    telemetry: Arc<MixerTelemetry>,
    voices: Vec<Voice>,
    ambient_glue: AmbientGlueUnit,
    latest_generation_id: u64,
    master_ramp: MasterRamp,
    current_volume: f32,
    target_volume: f32,
    volume_slew_step: f32,
}

impl MultiVoiceMixer {
    pub fn new(
        sample_rate: u32,
        cmd_rx: HeapCons<MixerCmd>,
        telemetry: Arc<MixerTelemetry>,
        initial_volume: f32,
    ) -> Self {
        let rate = sample_rate.max(1);
        let vol = initial_volume.clamp(0.0, 1.0);
        // 5 ms full-scale volume slew avoids zipper noise when dragging volume sliders.
        let slew_frames = ((rate as f32) * 0.005).max(1.0);
        Self {
            sample_rate: rate,
            lr4_coeffs: Lr4Coeffs::new(BASS_SWAP_CROSSOVER_HZ, rate),
            cmd_rx,
            telemetry,
            voices: Vec::with_capacity(4),
            ambient_glue: AmbientGlueUnit::new(rate),
            latest_generation_id: 0,
            master_ramp: MasterRamp::Playing,
            current_volume: vol,
            target_volume: vol,
            volume_slew_step: 1.0 / slew_frames,
        }
    }

    #[inline]
    fn ms_to_frames(&self, ms: u32) -> u64 {
        (u64::from(ms) * u64::from(self.sample_rate)) / 1000
    }

    fn has_audible_outgoing_for(&self, incoming_gen: u64) -> bool {
        !matches!(self.master_ramp, MasterRamp::Paused)
            && self.voices.iter().any(|v| {
                v.generation_id != incoming_gen
                    && v.pre_delay_frames == 0
                    && v.current_gain() > 1e-4
                    && (v.pcm_rx.occupied_len() >= 2 || !v.eof.load(Ordering::Relaxed))
            })
    }

    fn primary_outgoing_rms(&self, incoming_gen: u64) -> Option<f32> {
        self.voices
            .iter()
            .filter(|v| {
                v.generation_id != incoming_gen
                    && v.pre_delay_frames == 0
                    && v.current_gain() > 1e-4
                    && v.loudness.is_primed()
            })
            .max_by_key(|v| v.generation_id)
            .map(|v| v.loudness.current_rms())
    }

    fn drain_commands(&mut self) {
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
                    let fade_frames = self.ms_to_frames(fade_in_ms);
                    voice.begin_fade_in(fade_frames);
                    self.voices.push(*voice);
                }
                MixerCmd::BeginFadeOutOthers {
                    keep_generation,
                    fade_out_ms,
                } => {
                    self.latest_generation_id = self.latest_generation_id.max(keep_generation);
                    self.ambient_glue.set_target_wet(0.0);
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
                    self.ambient_glue.set_target_wet(0.0);

                    if matches!(self.master_ramp, MasterRamp::Paused) {
                        for v in &mut self.voices {
                            if v.generation_id != voice.generation_id {
                                v.begin_fade_out(0);
                            }
                        }
                        voice.begin_fade_in(0);
                        self.ambient_glue.clear();
                    } else if self.has_audible_outgoing_for(voice.generation_id) {
                        let fade_frames = self.ms_to_frames(crossfade_ms.max(MICRO_RAMP_MS)).max(1);
                        for v in &mut self.voices {
                            if v.generation_id != voice.generation_id {
                                v.begin_fade_out(fade_frames);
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
                    bass_swap,
                    ambient_wet_gain,
                    loudness_match,
                } => {
                    if voice.generation_id < self.latest_generation_id {
                        continue;
                    }
                    self.latest_generation_id = self.latest_generation_id.max(voice.generation_id);

                    if matches!(self.master_ramp, MasterRamp::Paused) {
                        for v in &mut self.voices {
                            if v.generation_id != voice.generation_id {
                                v.begin_fade_out(0);
                            }
                        }
                        voice.begin_fade_in(0);
                        self.ambient_glue.clear();
                    } else if self.has_audible_outgoing_for(voice.generation_id) {
                        let fade_frames = self.ms_to_frames(crossfade_ms.max(MICRO_RAMP_MS)).max(1);

                        if loudness_match {
                            if let Some(outgoing_rms) = self.primary_outgoing_rms(voice.generation_id)
                            {
                                if !voice.loudness.is_primed() {
                                    voice.prescan_incoming_loudness(self.sample_rate);
                                }
                                let incoming_rms = voice.loudness.current_rms();
                                let db = compute_match_gain_db(outgoing_rms, incoming_rms);
                                voice.set_loudness_match_db(db, self.sample_rate);
                            }
                        }

                        self.ambient_glue.set_target_wet(ambient_wet_gain);

                        for v in &mut self.voices {
                            if v.generation_id != voice.generation_id {
                                v.begin_fade_out_styled(fade_frames, bass_swap);
                            }
                        }
                        voice.begin_fade_in_styled(fade_frames, bass_swap);
                    } else {
                        for v in &mut self.voices {
                            if v.generation_id != voice.generation_id {
                                v.begin_fade_out(0);
                            }
                        }
                        self.ambient_glue.set_target_wet(0.0);
                        let anti_click_frames = self.ms_to_frames(MICRO_RAMP_MS).max(1);
                        voice.begin_fade_in(anti_click_frames);
                    }

                    self.voices.push(*voice);
                }
                MixerCmd::SetPaused(paused) => {
                    let ramp_ms = if paused {
                        PAUSE_FADE_OUT_MS
                    } else {
                        RESUME_FADE_IN_MS
                    };
                    let ramp_frames = self.ms_to_frames(ramp_ms);
                    self.master_ramp.set_paused(paused, ramp_frames);
                }
                MixerCmd::SetVolume(vol) => {
                    self.target_volume = vol.clamp(0.0, 1.0);
                }
                MixerCmd::StopAll { fade_out_ms } => {
                    let fade_frames = self.ms_to_frames(fade_out_ms);
                    self.ambient_glue.fade_out_fast(fade_frames);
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

            let Some(master_gain) = self.master_ramp.next_gain_and_advance() else {
                // While fully paused (0.0 master gain), drop any fading-out voices immediately
                // so seeking or skipping while paused never retains superseded ring buffers.
                self.voices
                    .retain(|v| !matches!(v.fade, VoiceFadeState::FadeOut { .. }));
                self.ambient_glue.clear();
                frame[0] = 0.0;
                frame[1] = 0.0;
                continue;
            };

            let mut outgoing_dry = [0.0_f32; 2];
            let mut outgoing_highs = [0.0_f32; 2];
            let mut incoming_dry = [0.0_f32; 2];
            let mut has_outgoing = false;
            let mut has_incoming = false;

            let mut idx = 0;
            while idx < self.voices.len() {
                let is_fading_out = matches!(self.voices[idx].fade, VoiceFadeState::FadeOut { .. });
                let (sample, high_band, keep) =
                    self.voices[idx].render_frame(self.sample_rate, &self.lr4_coeffs);
                if is_fading_out {
                    has_outgoing = true;
                    outgoing_dry[0] += sample[0];
                    outgoing_dry[1] += sample[1];
                    outgoing_highs[0] += high_band[0];
                    outgoing_highs[1] += high_band[1];
                } else {
                    has_incoming = true;
                    incoming_dry[0] += sample[0];
                    incoming_dry[1] += sample[1];
                }
                if keep {
                    idx += 1;
                } else {
                    self.voices.swap_remove(idx);
                }
            }

            let glue = self
                .ambient_glue
                .step(outgoing_highs, has_outgoing && has_incoming);

            let sum_l = outgoing_dry[0] + incoming_dry[0] + glue[0];
            let sum_r = outgoing_dry[1] + incoming_dry[1] + glue[1];

            let gain = master_gain * self.current_volume;
            frame[0] = soft_clip_ceiling(sum_l * gain);
            frame[1] = soft_clip_ceiling(sum_r * gain);
        }

        self.publish_telemetry();
    }

    fn publish_telemetry(&self) {
        let count = self.voices.len();
        self.telemetry
            .active_voice_count
            .store(count, Ordering::Relaxed);
        let is_paused = matches!(
            self.master_ramp,
            MasterRamp::Paused | MasterRamp::RampingToPause { .. }
        );
        self.telemetry
            .is_master_paused
            .store(is_paused, Ordering::Relaxed);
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

#[cfg(test)]
mod tests {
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
    fn equal_power_curve_constant_power() {
        assert!((equal_power_fade_in(0.0) - 0.0).abs() < 1e-6);
        assert!((equal_power_fade_in(1.0) - 1.0).abs() < 1e-6);
        assert!((equal_power_fade_out(0.0) - 1.0).abs() < 1e-6);
        assert!((equal_power_fade_out(1.0) - 0.0).abs() < 1e-6);

        for i in 0..=1000 {
            let t = (i as f32) / 1000.0;
            let fi = equal_power_fade_in(t);
            let fo = equal_power_fade_out(t);
            let power = fi * fi + fo * fo;
            assert!(
                (power - 1.0).abs() < 1e-5,
                "power not constant at t={t}: {power}"
            );
        }

        assert!((cosine_micro_ramp(0.0) - 0.0).abs() < 1e-6);
        assert!((cosine_micro_ramp(0.5) - 0.5).abs() < 1e-6);
        assert!((cosine_micro_ramp(1.0) - 1.0).abs() < 1e-6);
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
                (rms - expected_rms).abs() < 0.06,
                "block {b} RMS drifted: rms={rms}, expected={expected_rms}"
            );
        }

        assert!(max_step < 0.12, "unexpected jump during crossfade: {max_step}");
    }

    #[test]
    fn manual_skip_fades_out_never_hard_cuts() {
        let rate = 48_000u32;
        let cmd_rb = HeapRb::<MixerCmd>::new(32);
        let (mut cmd_tx, cmd_rx) = cmd_rb.split();
        let telemetry = Arc::new(MixerTelemetry::new());
        let mut mixer = MultiVoiceMixer::new(rate, cmd_rx, Arc::clone(&telemetry), 1.0);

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
        assert!((buf[0] - 0.8).abs() < 1e-5);

        assert!(
            cmd_tx
                .try_push(MixerCmd::BeginFadeOutOthers {
                    keep_generation: 2,
                    fade_out_ms: MANUAL_SKIP_FADE_MS
                })
                .is_ok()
        );

        let fade_frames = (u64::from(MANUAL_SKIP_FADE_MS) * u64::from(rate)) / 1000;
        let mut out = vec![0.0_f32; (fade_frames as usize + 480) * 2];
        mixer.process(&mut out);

        assert!(
            out[0] > 0.79,
            "voice hard-cut on frame 0 after manual skip: {}",
            out[0]
        );
        let mid_idx = (fade_frames as usize / 2) * 2;
        assert!(
            (out[mid_idx] - 0.8 * std::f32::consts::FRAC_1_SQRT_2).abs() < 0.01,
            "midpoint gain mismatch: {}",
            out[mid_idx]
        );
        let tail_idx = (fade_frames as usize + 10) * 2;
        assert!(out[tail_idx].abs() < 1e-6);
        assert_eq!(telemetry.active_voice_count.load(Ordering::Relaxed), 0);

        let mut prev = 0.8_f32;
        for frame in out.as_chunks::<2>().0 {
            assert!((frame[0] - prev).abs() < 0.002);
            prev = frame[0];
        }
    }

    #[test]
    fn pause_200ms_and_resume_160ms_cosine_fade_zero_clicks() {
        let rate = 48_000u32;
        let cmd_rb = HeapRb::<MixerCmd>::new(32);
        let (mut cmd_tx, cmd_rx) = cmd_rb.split();
        let telemetry = Arc::new(MixerTelemetry::new());
        let mut mixer = MultiVoiceMixer::new(rate, cmd_rx, Arc::clone(&telemetry), 1.0);

        let v1 = make_dc_voice(1, rate as usize * 3, 0.8);
        assert!(
            cmd_tx
                .try_push(MixerCmd::AddVoice {
                    voice: v1,
                    fade_in_ms: 0
                })
                .is_ok()
        );

        let mut steady = vec![0.0_f32; 480 * 2];
        mixer.process(&mut steady);
        assert!((steady[steady.len() - 2] - 0.8).abs() < 1e-5);

        let pause_frames = (PAUSE_FADE_OUT_MS as usize * rate as usize) / 1000;
        assert_eq!(pause_frames, 9_600);
        assert!(cmd_tx.try_push(MixerCmd::SetPaused(true)).is_ok());
        let mut pause_buf = vec![0.0_f32; (pause_frames + 480) * 2];
        mixer.process(&mut pause_buf);

        let mut prev = 0.8_f32;
        for frame in pause_buf.as_chunks::<2>().0 {
            assert!((frame[0] - prev).abs() < 0.002, "click during 200ms pause fade");
            prev = frame[0];
        }
        assert!(
            pause_buf[960 * 2] > 0.78,
            "pause cut too fast at 20ms: {}",
            pause_buf[960 * 2]
        );
        assert!(
            (pause_buf[(pause_frames / 2) * 2] - 0.4).abs() < 0.01,
            "pause 100ms midpoint mismatch: {}",
            pause_buf[(pause_frames / 2) * 2]
        );
        assert!((pause_buf[pause_frames * 2]).abs() < 1e-6);
        assert!((pause_buf[(pause_frames + 479) * 2]).abs() < 1e-6);
        assert!(telemetry.is_master_paused.load(Ordering::Relaxed));

        let pos_while_paused = telemetry.position_ms.load(Ordering::Relaxed);
        let mut silent = vec![0.0_f32; 4800 * 2];
        mixer.process(&mut silent);
        assert_eq!(
            telemetry.position_ms.load(Ordering::Relaxed),
            pos_while_paused
        );
        assert!(silent.iter().all(|&s| s == 0.0));

        let resume_frames = (RESUME_FADE_IN_MS as usize * rate as usize) / 1000;
        assert_eq!(resume_frames, 7_680);
        assert!(cmd_tx.try_push(MixerCmd::SetPaused(false)).is_ok());
        let mut resume_buf = vec![0.0_f32; (resume_frames + 480) * 2];
        mixer.process(&mut resume_buf);

        prev = 0.0;
        for frame in resume_buf.as_chunks::<2>().0 {
            assert!((frame[0] - prev).abs() < 0.002, "click during 160ms resume fade");
            prev = frame[0];
        }
        assert!(
            (resume_buf[(resume_frames / 2) * 2] - 0.4).abs() < 0.01,
            "resume 80ms midpoint mismatch: {}",
            resume_buf[(resume_frames / 2) * 2]
        );
        assert!((resume_buf[resume_frames * 2] - 0.8).abs() < 1e-5);
        assert!(!telemetry.is_master_paused.load(Ordering::Relaxed));
        assert!(telemetry.position_ms.load(Ordering::Relaxed) > pos_while_paused);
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
        for (idx, frame) in buffering_window.as_chunks::<2>().0.iter().enumerate() {
            assert!(
                (frame[0] - 0.6).abs() < 1e-5,
                "outgoing voice dipped during network buffering at frame {idx}: {}",
                frame[0]
            );
        }
        assert_eq!(telemetry.active_voice_count.load(Ordering::Relaxed), 1);
        assert_eq!(telemetry.active_generation.load(Ordering::Relaxed), 1);

        let crossfade_ms = 2500u32.clamp(MANUAL_SWITCH_MIN_MS, MANUAL_SWITCH_MAX_MS);
        assert_eq!(crossfade_ms, MANUAL_SWITCH_MAX_MS);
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
        let mid_sample = xfade_buf[(fade_frames / 2) * 2];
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
        assert!((post[0] - 0.6).abs() < 1e-5);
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
    fn leading_silence_trimmer_skips_sub_45dbfs_and_caps_at_max_trim() {
        let rate = 48_000u32;

        // 1. 600 ms of -50 dBFS noise + 400 ms of -12 dBFS 440 Hz tone
        let silent_frames = (rate as usize * 600) / 1000;
        let tone_frames = (rate as usize * 400) / 1000;
        let total_frames = silent_frames + tone_frames;

        let rb = HeapRb::<f32>::new(total_frames * 2 + 16);
        let (mut prod, cons) = rb.split();
        let mut pcm = Vec::with_capacity(total_frames * 2);
        for _ in 0..silent_frames {
            pcm.push(0.0031_f32);
            pcm.push(-0.0031_f32);
        }
        for i in 0..tone_frames {
            let s = ((TAU * 440.0 * ((i + 5) as f64)) / f64::from(rate)).sin() as f32 * 0.25;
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

        // 2. 3,200 ms of pure -60 dBFS quiet hum caps strictly at MAX_LEADING_SILENCE_TRIM_MS (2,500 ms)
        let long_silent_frames = (rate as usize * 3_200) / 1000;
        let max_trim_frames = (rate as usize * MAX_LEADING_SILENCE_TRIM_MS as usize) / 1000;
        let rb2 = HeapRb::<f32>::new(long_silent_frames * 2 + 16);
        let (mut prod2, cons2) = rb2.split();
        let quiet = vec![0.001_f32; long_silent_frames * 2];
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
    fn equal_power_bass_swap_smooth_energy_and_attenuates_outgoing_low_band() {
        // 1. Curve invariant: both low-band (aligned [0.25, 0.75] swap) and high-band
        // maintain constant combined power == 1.0 at every t in [0.0, 1.0].
        for i in 0..=1000 {
            let t = (i as f32) / 1000.0;
            let u = aligned_bass_swap_progress(t);
            let low_p = equal_power_fade_in(u).powi(2) + equal_power_fade_out(u).powi(2);
            let high_p = equal_power_fade_in(t).powi(2) + equal_power_fade_out(t).powi(2);
            assert!((low_p - 1.0).abs() < 1e-5, "low power drift at t={t}: {low_p}");
            assert!((high_p - 1.0).abs() < 1e-5, "high power drift at t={t}: {high_p}");
        }
        // In [0.0, 0.25], low band holds at 1.0; at t=0.65, outgoing low band is strongly attenuated vs high band.
        assert!((equal_power_fade_out(aligned_bass_swap_progress(0.20)) - 1.0).abs() < 1e-6);
        assert!(
            equal_power_fade_out(aligned_bass_swap_progress(0.65)) < 0.20
                && equal_power_fade_out(0.65) > 0.50,
            "expected outgoing low-band (<0.20) << high-band (>0.50) at t=0.65"
        );

        let rate = 48_000u32;

        // Measure outgoing tone RMS during [720ms, 960ms] (t in [0.60, 0.80]) of a 1200ms AutoMixTo Bass-Swap.
        let measure_outgoing_band_rms = |out_freq_hz: f64| -> f32 {
            let cmd_rb = HeapRb::<MixerCmd>::new(16);
            let (mut tx, rx) = cmd_rb.split();
            let tel = Arc::new(MixerTelemetry::new());
            let mut mixer = MultiVoiceMixer::new(rate, rx, tel, 1.0);

            let v_out = make_sine_voice(1, rate, rate as usize * 3, out_freq_hz, 0.7);
            let v_in = make_sine_voice(2, rate, rate as usize * 3, 1_100.0, 0.0);

            assert!(
                tx.try_push(MixerCmd::AddVoice {
                    voice: v_out,
                    fade_in_ms: 0,
                })
                .is_ok()
            );
            let mut warm = vec![0.0_f32; 4_800 * 2];
            mixer.process(&mut warm);

            assert!(
                tx.try_push(MixerCmd::AutoMixTo {
                    voice: v_in,
                    crossfade_ms: BASS_SWAP_MIN_OVERLAP_MS,
                    bass_swap: true,
                    ambient_wet_gain: 0.0,
                    loudness_match: false,
                })
                .is_ok()
            );

            let pre = (rate as usize * 900) / 1000;
            let win = (rate as usize * 200) / 1000;
            let mut skip_buf = vec![0.0_f32; pre * 2];
            mixer.process(&mut skip_buf);

            let mut win_buf = vec![0.0_f32; win * 2];
            mixer.process(&mut win_buf);
            let energy: f64 = win_buf
                .as_chunks::<2>()
                .0
                .iter()
                .map(|f| f64::from(f[0]) * f64::from(f[0]))
                .sum();
            (energy / (win as f64)).sqrt() as f32
        };

        let outgoing_sub_bass_60hz_rms = measure_outgoing_band_rms(60.0);
        let outgoing_mid_high_1500hz_rms = measure_outgoing_band_rms(1_500.0);
        assert!(
            outgoing_sub_bass_60hz_rms < outgoing_mid_high_1500hz_rms * 0.25,
            "expected outgoing 60 Hz sub-bass ({outgoing_sub_bass_60hz_rms}) << 1.5 kHz ({outgoing_mid_high_1500hz_rms})"
        );

        // Full two-deck composite mix (60 Hz + 750 Hz -> 80 Hz + 1050 Hz): smooth combined energy & zero clicks
        let make_composite_voice = |gen_id: u64, bass_hz: f64, high_hz: f64| -> Box<Voice> {
            let frames = rate as usize * 3;
            let rb = HeapRb::<f32>::new(frames * 2 + 16);
            let (mut prod, cons) = rb.split();
            let mut samples = Vec::with_capacity(frames * 2);
            for i in 0..frames {
                let t = (i as f64) / f64::from(rate);
                let s = ((TAU * bass_hz * t).sin() * 0.45 + (TAU * high_hz * t).sin() * 0.45) as f32;
                samples.push(s);
                samples.push(s);
            }
            prod.push_slice(&samples);
            Box::new(Voice::new(gen_id, cons, Arc::new(AtomicBool::new(true)), 0, 3_000))
        };

        let cmd_rb = HeapRb::<MixerCmd>::new(16);
        let (mut tx, rx) = cmd_rb.split();
        let tel = Arc::new(MixerTelemetry::new());
        let mut mixer = MultiVoiceMixer::new(rate, rx, tel, 1.0);

        assert!(
            tx.try_push(MixerCmd::AddVoice {
                voice: make_composite_voice(1, 60.0, 750.0),
                fade_in_ms: 0,
            })
            .is_ok()
        );
        let mut warmup = vec![0.0_f32; 4_800 * 2];
        mixer.process(&mut warmup);
        let mut prev_l = warmup[warmup.len() - 2];

        assert!(
            tx.try_push(MixerCmd::AutoMixTo {
                voice: make_composite_voice(2, 80.0, 1_050.0),
                crossfade_ms: BASS_SWAP_MIN_OVERLAP_MS,
                bass_swap: true,
                ambient_wet_gain: 0.0,
                loudness_match: false,
            })
            .is_ok()
        );

        let expected_rms = (0.45_f32.powi(2) / 2.0 + 0.45_f32.powi(2) / 2.0).sqrt();
        let block_frames = 2_400usize; // 50 ms
        let mut max_step = 0.0_f32;
        for b in 0..24 {
            let mut block = vec![0.0_f32; block_frames * 2];
            mixer.process(&mut block);
            let mut energy = 0.0_f64;
            for frame in block.as_chunks::<2>().0 {
                max_step = max_step.max((frame[0] - prev_l).abs());
                prev_l = frame[0];
                energy += f64::from(frame[0]) * f64::from(frame[0]);
            }
            let rms = (energy / (block_frames as f64)).sqrt() as f32;
            assert!(
                (rms - expected_rms).abs() < 0.11,
                "composite Bass-Swap block {b} RMS out of smooth range: got {rms}, expected ~{expected_rms}"
            );
        }
        assert!(max_step < 0.12, "click detected during Bass-Swap: {max_step}");
    }

    #[test]
    fn lr4_crossover_230hz_flat_unity_magnitude_sum_and_24db_slope() {
        let rate = 48_000u32;
        let coeffs = Lr4Coeffs::new(BASS_SWAP_CROSSOVER_HZ, rate);

        let measure_band_gains = |freq_hz: f64| -> (f32, f32, f32) {
            let mut xo = Lr4Crossover::new();
            let warmup = rate as usize / 2; // 500 ms
            let measure = rate as usize / 2; // 500 ms
            let amp = 0.8_f32;
            let mut sum_low_sq = 0.0_f64;
            let mut sum_high_sq = 0.0_f64;
            let mut sum_total_sq = 0.0_f64;
            let mut sum_in_sq = 0.0_f64;

            for i in 0..(warmup + measure) {
                let x = ((TAU * freq_hz * (i as f64)) / f64::from(rate)).sin() as f32 * amp;
                let (low, high) = xo.process_stereo([x, x], &coeffs);
                if i >= warmup {
                    let s = low[0] + high[0];
                    sum_low_sq += f64::from(low[0]) * f64::from(low[0]);
                    sum_high_sq += f64::from(high[0]) * f64::from(high[0]);
                    sum_total_sq += f64::from(s) * f64::from(s);
                    sum_in_sq += f64::from(x) * f64::from(x);
                }
            }
            let in_rms = (sum_in_sq / (measure as f64)).sqrt();
            (
                ((sum_low_sq / (measure as f64)).sqrt() / in_rms) as f32,
                ((sum_high_sq / (measure as f64)).sqrt() / in_rms) as f32,
                ((sum_total_sq / (measure as f64)).sqrt() / in_rms) as f32,
            )
        };

        // 1. Sum (low + high) has flat 0 dB unity magnitude across the entire audio spectrum.
        for &freq in &[40.0, 115.0, 230.0, 460.0, 1_000.0, 5_000.0, 12_000.0] {
            let (_, _, sum_mag) = measure_band_gains(freq);
            assert!(
                (sum_mag - 1.0).abs() < 0.005,
                "LR4 sum not flat 0 dB at {freq} Hz: {sum_mag}"
            );
        }

        // 2. At crossover 230 Hz, both low and high bands are -6 dB (0.5x) and in-phase.
        let (low_230, high_230, _) = measure_band_gains(230.0);
        assert!((low_230 - 0.5).abs() < 0.02, "expected -6 dB at 230 Hz low: {low_230}");
        assert!((high_230 - 0.5).abs() < 0.02, "expected -6 dB at 230 Hz high: {high_230}");

        // 3. 24 dB/oct roll-off slope verification (1 octave vs 2 octaves away from 230 Hz).
        let (_, hp_115, _) = measure_band_gains(115.0);
        let (_, hp_57_5, _) = measure_band_gains(57.5);
        let hp_slope_db = 20.0 * (hp_115 / hp_57_5.max(1e-9)).log10();
        assert!(
            (hp_slope_db - 24.0).abs() < 1.5,
            "HP stopband slope should be ~24 dB/oct, got {hp_slope_db:.2} dB/oct"
        );

        let (lp_460, _, _) = measure_band_gains(460.0);
        let (lp_920, _, _) = measure_band_gains(920.0);
        let lp_slope_db = 20.0 * (lp_460 / lp_920.max(1e-9)).log10();
        assert!(
            (lp_slope_db - 24.0).abs() < 1.5,
            "LP stopband slope should be ~24 dB/oct, got {lp_slope_db:.2} dB/oct"
        );
    }

    #[test]
    fn loudness_meter_clamps_plus_minus_6db_and_slews_at_1_5_db_per_sec() {
        assert!((compute_match_gain_db(0.5, 0.05) - MAX_LOUDNESS_MATCH_DB).abs() < 1e-5);
        assert!((compute_match_gain_db(0.05, 0.5) + MAX_LOUDNESS_MATCH_DB).abs() < 1e-5);
        assert!((compute_match_gain_db(0.3, 0.3) - 0.0).abs() < 1e-5);
        assert!((compute_match_gain_db(0.0, 0.3) - 0.0).abs() < 1e-5);
        assert!((compute_match_gain_db(f32::NAN, 0.3) - 0.0).abs() < 1e-5);

        let rate = 48_000u32;
        let cmd_rb = HeapRb::<MixerCmd>::new(16);
        let (mut tx, rx) = cmd_rb.split();
        let tel = Arc::new(MixerTelemetry::new());
        let mut mixer = MultiVoiceMixer::new(rate, rx, Arc::clone(&tel), 1.0);

        // Outgoing 1 kHz @ 0.5 amplitude (~+14 dB hotter than incoming 1 kHz @ 0.1 amplitude -> clamped to +6 dB).
        let v_out = make_sine_voice(1, rate, rate as usize * 2, 1_000.0, 0.5);
        let mut v_in = make_sine_voice(2, rate, rate as usize * 6, 1_000.0, 0.1);

        let before_occupied = v_in.pcm_rx.occupied_len();
        v_in.prescan_incoming_loudness(rate);
        assert_eq!(
            v_in.pcm_rx.occupied_len(),
            before_occupied,
            "prescan_incoming_loudness must peek without consuming PCM frames"
        );
        assert!(v_in.loudness.current_rms() > 0.05);

        assert!(
            tx.try_push(MixerCmd::AddVoice {
                voice: v_out,
                fade_in_ms: 0,
            })
            .is_ok()
        );
        let mut warm = vec![0.0_f32; (rate as usize / 2) * 2];
        mixer.process(&mut warm);

        assert!(
            tx.try_push(MixerCmd::AutoMixTo {
                voice: v_in,
                crossfade_ms: 200,
                bass_swap: false,
                ambient_wet_gain: 0.0,
                loudness_match: true,
            })
            .is_ok()
        );

        let measure_rms = |buf: &[f32]| -> f32 {
            let frames = buf.len() / 2;
            let energy: f64 = buf
                .as_chunks::<2>()
                .0
                .iter()
                .map(|f| f64::from(f[0]) * f64::from(f[0]))
                .sum();
            (energy / (frames as f64)).sqrt() as f32
        };

        // Finish 200 ms fade-in so incoming enters VoiceFadeState::Steady at +6.0 dB match gain (~2.0x).
        let mut xfade = vec![0.0_f32; ((rate as usize * 200) / 1000) * 2];
        mixer.process(&mut xfade);

        let base_in_rms = 0.1 / 2.0_f32.sqrt();
        let boost_6db_rms = base_in_rms * 10.0_f32.powf(6.0 / 20.0);
        let boost_3db_rms = base_in_rms * 10.0_f32.powf(3.0 / 20.0);

        let mut at_steady_start = vec![0.0_f32; 4_800 * 2]; // 100 ms
        mixer.process(&mut at_steady_start);
        let rms0 = measure_rms(&at_steady_start);
        assert!(
            (rms0 - boost_6db_rms).abs() < 0.01,
            "expected ~+6 dB matched incoming RMS ({boost_6db_rms}), got {rms0}"
        );

        // Advance 1.9 s -> total 2.0 s steady -> slewed down by 2.0 * 1.5 = 3.0 dB (to +3.0 dB).
        let mut advance_2s = vec![0.0_f32; ((rate as usize * 1_900) / 1000) * 2];
        mixer.process(&mut advance_2s);
        let mut at_2s = vec![0.0_f32; 4_800 * 2];
        mixer.process(&mut at_2s);
        let rms2 = measure_rms(&at_2s);
        assert!(
            (rms2 - boost_3db_rms).abs() < 0.01,
            "expected ~+3 dB after 2s slew at 1.5 dB/s ({boost_3db_rms}), got {rms2}"
        );

        // Advance another 2.5 s -> total 4.5 s steady (> 4.0 s needed for 6.0 dB) -> settled at 0 dB (1.0x).
        let mut advance_end = vec![0.0_f32; ((rate as usize * 2_500) / 1000) * 2];
        mixer.process(&mut advance_end);
        let mut at_end = vec![0.0_f32; 4_800 * 2];
        mixer.process(&mut at_end);
        let rms_end = measure_rms(&at_end);
        assert!(
            (rms_end - base_in_rms).abs() < 0.005,
            "expected 0 dB settled incoming RMS ({base_in_rms}), got {rms_end}"
        );
    }

    #[test]
    fn ambient_glue_overlap_only_and_silent_on_seek_or_single_voice() {
        let rate = 48_000u32;

        // 1. Bounded prime-tap buffer memory (~35 KB <= 48 KB @ 48 kHz).
        let unit = AmbientGlueUnit::new(rate);
        assert!(
            unit.buffer_bytes() <= 48 * 1024,
            "ambient glue delay buffer exceeded 48 KB budget: {} bytes",
            unit.buffer_bytes()
        );

        // 2. Single-voice playback & Seek (CrossfadeTo) emit zero ambient glue.
        let cmd_rb = HeapRb::<MixerCmd>::new(16);
        let (mut tx, rx) = cmd_rb.split();
        let tel = Arc::new(MixerTelemetry::new());
        let mut mixer = MultiVoiceMixer::new(rate, rx, Arc::clone(&tel), 1.0);

        let v1 = make_sine_voice(1, rate, rate as usize * 2, 2_000.0, 0.5);
        assert!(tx.try_push(MixerCmd::AddVoice { voice: v1, fade_in_ms: 0 }).is_ok());
        let mut single_buf = vec![0.0_f32; 4_800 * 2];
        mixer.process(&mut single_buf);
        assert!(!mixer.ambient_glue.is_active());

        // Seek via CrossfadeTo -> ambient glue stays inactive.
        let v_seek = make_sine_voice(2, rate, rate as usize * 2, 2_000.0, 0.5);
        assert!(
            tx.try_push(MixerCmd::CrossfadeTo {
                voice: v_seek,
                crossfade_ms: SEEK_CROSSFADE_MS,
            })
            .is_ok()
        );
        let mut seek_buf = vec![0.0_f32; 4_800 * 2];
        mixer.process(&mut seek_buf);
        assert!(!mixer.ambient_glue.is_active());

        // 3. AutoMixTo with AMBIENT_GLUE_NATURAL_WET activates ONLY during overlap,
        // then smoothly decays and clears to 0.0 once single-voice resumes.
        let v_out = make_sine_voice(3, rate, rate as usize * 2, 2_500.0, 0.6);
        let v_in_silent = make_dc_voice(4, rate as usize * 3, 0.0);
        assert!(
            tx.try_push(MixerCmd::CrossfadeTo {
                voice: v_out,
                crossfade_ms: 20,
            })
            .is_ok()
        );
        let mut warm = vec![0.0_f32; 4_800 * 2];
        mixer.process(&mut warm);

        assert!(
            tx.try_push(MixerCmd::AutoMixTo {
                voice: v_in_silent,
                crossfade_ms: 300,
                bass_swap: false,
                ambient_wet_gain: AMBIENT_GLUE_NATURAL_WET,
                loudness_match: false,
            })
            .is_ok()
        );

        let mut overlap_mid = vec![0.0_f32; ((rate as usize * 150) / 1000) * 2];
        mixer.process(&mut overlap_mid);
        assert!(mixer.ambient_glue.is_active());

        // Finish remaining 150ms crossfade + 250ms decay -> outgoing dropped, ambient glue decays & clears to 0.0.
        let mut finish_and_decay = vec![0.0_f32; ((rate as usize * 400) / 1000) * 2];
        mixer.process(&mut finish_and_decay);
        assert_eq!(tel.active_voice_count.load(Ordering::Relaxed), 1);
        assert!(!mixer.ambient_glue.is_active());

        // Incoming voice is 0.0, so trailing samples after decay must be exact 0.0.
        let tail = &finish_and_decay[finish_and_decay.len() - 480 * 2..];
        assert!(tail.iter().all(|&s| s.abs() < 1e-6));

        // 4. Paused immediately clears active ambient glue to 0.0.
        let v_out2 = make_sine_voice(5, rate, rate as usize * 2, 2_500.0, 0.6);
        let v_in2 = make_dc_voice(6, rate as usize * 2, 0.0);
        assert!(tx.try_push(MixerCmd::AddVoice { voice: v_out2, fade_in_ms: 0 }).is_ok());
        mixer.process(&mut warm);
        assert!(
            tx.try_push(MixerCmd::AutoMixTo {
                voice: v_in2,
                crossfade_ms: 400,
                bass_swap: false,
                ambient_wet_gain: AMBIENT_GLUE_MANUAL_WET,
                loudness_match: false,
            })
            .is_ok()
        );
        let mut partial = vec![0.0_f32; 4_800 * 2];
        mixer.process(&mut partial);
        assert!(mixer.ambient_glue.is_active());

        assert!(tx.try_push(MixerCmd::SetPaused(true)).is_ok());
        let mut pause_buf = vec![0.0_f32; ((rate as usize * 250) / 1000) * 2];
        mixer.process(&mut pause_buf);
        assert!(!mixer.ambient_glue.is_active());
        assert!(pause_buf[pause_buf.len() - 2].abs() < 1e-6);
    }

    #[test]
    fn soft_clip_ceiling_and_mandatory_20ms_floor_at_zero_crossfade() {
        // 1. Soft-clip ceiling invariants.
        for &x in &[-0.92, -0.5, 0.0, 0.42, 0.92] {
            assert!((soft_clip_ceiling(x) - x).abs() < 1e-7);
        }
        let mut prev = MASTER_CEILING_KNEE;
        for &x in &[0.95_f32, 1.0, 1.1, 1.25, 1.5] {
            let y = soft_clip_ceiling(x);
            assert!(y > prev && y < 1.0, "soft_clip_ceiling({x})={y} not strictly increasing/bounded");
            assert!((soft_clip_ceiling(-x) + y).abs() < 1e-6);
            prev = y;
        }
        for &x in &[3.0_f32, 10.0] {
            let y = soft_clip_ceiling(x);
            assert!(y >= prev && y <= 1.0, "soft_clip_ceiling({x})={y} out of [prev, 1.0]");
            assert!((soft_clip_ceiling(-x) + y).abs() < 1e-6);
            prev = y;
        }
        assert_eq!(soft_clip_ceiling(f32::NAN), 0.0);

        // 2. Mandatory 20 ms ramp floor on CrossfadeTo / AutoMixTo even when crossfade_ms == 0.
        let rate = 48_000u32;
        let cmd_rb = HeapRb::<MixerCmd>::new(16);
        let (mut tx, rx) = cmd_rb.split();
        let tel = Arc::new(MixerTelemetry::new());
        let mut mixer = MultiVoiceMixer::new(rate, rx, Arc::clone(&tel), 1.0);

        let v1 = make_dc_voice(1, rate as usize, 0.7);
        assert!(tx.try_push(MixerCmd::AddVoice { voice: v1, fade_in_ms: 0 }).is_ok());
        let mut steady = vec![0.0_f32; 480 * 2];
        mixer.process(&mut steady);

        // Opposite-polarity DC (-0.7) with crossfade_ms = 0 must still ramp over >= 20 ms!
        let v2 = make_dc_voice(2, rate as usize, -0.7);
        assert!(
            tx.try_push(MixerCmd::AutoMixTo {
                voice: v2,
                crossfade_ms: 0,
                bass_swap: false,
                ambient_wet_gain: 0.0,
                loudness_match: false,
            })
            .is_ok()
        );

        let floor_frames = (rate as usize * MICRO_RAMP_MS as usize) / 1000;
        let mut xfade = vec![0.0_f32; (floor_frames + 240) * 2];
        mixer.process(&mut xfade);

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

        // 3. While MasterRamp::Paused, crossfade_ms = 0 uses 0 fade frames.
        assert!(tx.try_push(MixerCmd::SetPaused(true)).is_ok());
        let mut pause_buf = vec![0.0_f32; ((rate as usize * 220) / 1000) * 2];
        mixer.process(&mut pause_buf);
        let v3 = make_dc_voice(3, rate as usize, 0.5);
        assert!(
            tx.try_push(MixerCmd::CrossfadeTo {
                voice: v3,
                crossfade_ms: 0,
            })
            .is_ok()
        );
        let mut paused_tick = vec![0.0_f32; 64 * 2];
        mixer.process(&mut paused_tick);
        assert_eq!(tel.active_voice_count.load(Ordering::Relaxed), 1);
        assert_eq!(tel.active_generation.load(Ordering::Relaxed), 3);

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

        let mut prev_u = u_out[0];
        let mut max_u_step = 0.0_f32;
        for frame in u_out.iter().chain(u_rec.iter()).copied().collect::<Vec<_>>().as_chunks::<2>().0 {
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

        // 200 ms of -52 dBFS noise with an isolated full-scale 0.90 1-sample click at 50 ms,
        // followed by a gentle ramp crossing zero (-0.002 -> 0.0 -> +0.003 -> +0.008 -> tone).
        let pre_frames = (rate as usize * 200) / 1000; // 9,600 frames
        let click_frame = (rate as usize * 50) / 1000; // 2,400
        let tone_frames = (rate as usize * 200) / 1000;

        let mut pcm = Vec::with_capacity((pre_frames + 4 + tone_frames) * 2);
        for f in 0..pre_frames {
            let s = if f == click_frame {
                0.90_f32
            } else if f + 1 == pre_frames {
                -0.002_f32
            } else {
                0.0025_f32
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
}
