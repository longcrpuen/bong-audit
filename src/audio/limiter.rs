use std::collections::VecDeque;

/// Output ceiling (`-1 dBFS` ≈ `0.891`). Audio below this threshold passes bit-clean.
pub const CEILING: f32 = 0.891;

/// Lookahead window duration in milliseconds (`2 ms`).
pub const LOOKAHEAD_MS: u32 = 2;

/// Gain recovery release time constant in milliseconds (`100 ms`).
pub const RELEASE_MS: f32 = 100.0;

/// Zero-allocation, lock-free stereo 2 ms lookahead peak limiter.
pub struct Limiter {
    delay: Vec<[f32; 2]>,
    write_pos: usize,
    sample_index: u64,
    engaged_until: u64,
    peaks: VecDeque<(u64, f32)>,
    gain: f64,
    attack_step: f64,
    release_coeff: f64,
}

impl Limiter {
    /// Creates a new `Limiter` pre-allocating all ring and peak-tracking buffers for `sample_rate`.
    pub fn new(sample_rate: u32) -> Self {
        let rate = sample_rate.max(1);
        let lookahead_frames = ((u64::from(rate) * u64::from(LOOKAHEAD_MS)) / 1000).max(1) as usize;
        let release_frames = (f64::from(RELEASE_MS) / 1000.0) * f64::from(rate);
        Self {
            delay: vec![[0.0_f32; 2]; lookahead_frames],
            write_pos: 0,
            sample_index: 0,
            engaged_until: 0,
            peaks: VecDeque::with_capacity(lookahead_frames + 2),
            gain: 1.0,
            attack_step: 1.0 / (lookahead_frames as f64),
            release_coeff: (-1.0 / release_frames.max(1.0)).exp(),
        }
    }

    /// Returns the fixed lookahead latency in stereo frames.
    #[inline]
    pub fn lookahead_frames(&self) -> usize {
        self.delay.len()
    }

    /// Clears buffered delay audio and resets gain reduction to unity without reallocating.
    pub fn reset(&mut self) {
        self.delay.fill([0.0_f32; 2]);
        self.peaks.clear();
        self.write_pos = 0;
        self.sample_index = 0;
        self.engaged_until = 0;
        self.gain = 1.0;
    }

    /// Processes one stereo frame through the 2 ms lookahead limiter with zero heap allocations.
    #[inline]
    pub fn process_frame(&mut self, input: [f32; 2]) -> [f32; 2] {
        self.process_frame_gated(input, true)
    }

    /// Processes one stereo frame, bypassing ceiling attenuation when `engage` is false and
    /// any previously engaged audio has cleared the lookahead delay line.
    #[inline]
    pub fn process_frame_gated(&mut self, input: [f32; 2], engage: bool) -> [f32; 2] {
        let clean = [
            if input[0].is_finite() { input[0] } else { 0.0 },
            if input[1].is_finite() { input[1] } else { 0.0 },
        ];

        let delayed = self.delay[self.write_pos];
        self.delay[self.write_pos] = clean;
        self.write_pos += 1;
        if self.write_pos >= self.delay.len() {
            self.write_pos = 0;
        }

        if engage {
            self.engaged_until = self
                .sample_index
                .saturating_add(self.delay.len() as u64 + 1);
        }
        let active = self.sample_index < self.engaged_until;

        let peak = clean[0].abs().max(clean[1].abs());
        let min_idx = self.sample_index.saturating_sub(self.delay.len() as u64);
        while let Some(&(idx, _)) = self.peaks.front() {
            if idx < min_idx {
                self.peaks.pop_front();
            } else {
                break;
            }
        }
        while let Some(&(_, back_peak)) = self.peaks.back() {
            if back_peak <= peak {
                self.peaks.pop_back();
            } else {
                break;
            }
        }
        self.peaks.push_back((self.sample_index, peak));
        self.sample_index = self.sample_index.saturating_add(1);

        let window_max = self.peaks.front().map_or(0.0, |&(_, p)| p);
        let target_gain = if active && window_max > CEILING {
            f64::from(CEILING) / f64::from(window_max)
        } else {
            1.0
        };

        if target_gain < self.gain {
            self.gain = (self.gain - self.attack_step).max(target_gain);
            if active {
                let delayed_peak = f64::from(delayed[0].abs().max(delayed[1].abs()));
                if delayed_peak * self.gain > f64::from(CEILING) {
                    self.gain = f64::from(CEILING) / delayed_peak;
                }
            }
        } else if target_gain > self.gain {
            self.gain = target_gain - (target_gain - self.gain) * self.release_coeff;
            if target_gain >= 1.0 && (1.0 - self.gain) < 1e-6 {
                self.gain = 1.0;
            }
        }

        if !active && self.gain == 1.0 {
            return [delayed[0].clamp(-1.0, 1.0), delayed[1].clamp(-1.0, 1.0)];
        }
        let g = self.gain as f32;
        [(delayed[0] * g).clamp(-1.0, 1.0), (delayed[1] * g).clamp(-1.0, 1.0)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn below_ceiling_passes_100_percent_bit_clean() {
        let rate = 48_000u32;
        let mut limiter = Limiter::new(rate);
        let latency = limiter.lookahead_frames();
        assert_eq!(latency, 96);

        let mut inputs = Vec::with_capacity(4096);
        let mut outputs = Vec::with_capacity(4096);
        for i in 0..4096 {
            let phase = (i as f32) * 0.05;
            let frame = [phase.sin() * 0.85, (phase * 1.3).cos() * CEILING];
            inputs.push(frame);
            outputs.push(limiter.process_frame(frame));
        }

        for i in latency..inputs.len() {
            let expected = inputs[i - latency];
            let actual = outputs[i];
            assert_eq!(
                actual[0].to_bits(),
                expected[0].to_bits(),
                "L altered below ceiling at frame {i}"
            );
            assert_eq!(
                actual[1].to_bits(),
                expected[1].to_bits(),
                "R altered below ceiling at frame {i}"
            );
        }
    }

    #[test]
    fn hot_transients_never_exceed_ceiling_and_release_cleanly() {
        let rate = 48_000u32;
        let mut limiter = Limiter::new(rate);
        let latency = limiter.lookahead_frames();
        let initial_cap = limiter.peaks.capacity();

        // Warm up with clean audio, then hit 2.0 transient, then return to quiet audio for 1.5s.
        let total = latency + 75_000; // ~1.56 s
        let mut max_out = 0.0_f32;
        let mut out_at_transient_ramp = Vec::new();
        let mut tail_outputs = Vec::new();

        for i in 0..total {
            let frame = if (1000..1200).contains(&i) {
                [1.8_f32, -2.0_f32]
            } else {
                [0.4_f32, -0.35_f32]
            };
            let out = limiter.process_frame(frame);
            max_out = max_out.max(out[0].abs()).max(out[1].abs());
            if (1000..1000 + latency).contains(&i) {
                out_at_transient_ramp.push(out);
            }
            if i >= total - 512 {
                tail_outputs.push(out);
            }
        }

        assert!(
            max_out <= CEILING + 1e-6,
            "limiter exceeded -1 dBFS ceiling: max_out={max_out}"
        );
        // Smooth pre-transient lookahead gain reduction starts before the transient exits delay.
        assert!(
            out_at_transient_ramp.last().expect("ramp")[0].abs() < 0.4,
            "expected lookahead attenuation before transient arrived"
        );
        // After ~1.5s (> 13 * 100ms release), unity gain 1.0 is restored bit-cleanly.
        for &frame in &tail_outputs {
            assert_eq!(frame[0].to_bits(), 0.4_f32.to_bits());
            assert_eq!(frame[1].to_bits(), (-0.35_f32).to_bits());
        }
        assert_eq!(
            limiter.peaks.capacity(),
            initial_cap,
            "monotonic peak deque must never reallocate after new()"
        );
    }

    #[test]
    fn unity_gain_bypass_passes_full_scale_peaks_bit_clean_when_not_engaged() {
        let rate = 48_000u32;
        let mut limiter = Limiter::new(rate);
        let latency = limiter.lookahead_frames();

        let mut inputs = Vec::with_capacity(2048);
        let mut outputs = Vec::with_capacity(2048);
        for i in 0..2048 {
            let phase = (i as f32) * 0.08;
            let frame = [phase.sin() * 0.995, (phase * 1.1).cos()];
            inputs.push(frame);
            outputs.push(limiter.process_frame_gated(frame, false));
        }

        for i in latency..inputs.len() {
            assert_eq!(outputs[i][0].to_bits(), inputs[i - latency][0].to_bits());
            assert_eq!(outputs[i][1].to_bits(), inputs[i - latency][1].to_bits());
        }

        // Engaging for multi-voice overlap clamps > CEILING cleanly.
        let mut max_engaged = 0.0_f32;
        for _ in 0..512 {
            let out = limiter.process_frame_gated([1.6, -1.6], true);
            max_engaged = max_engaged.max(out[0].abs()).max(out[1].abs());
        }
        assert!(max_engaged <= CEILING + 1e-6);
    }
}
