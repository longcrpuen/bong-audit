/// Streaming stereo resampler using 4-point cubic Hermite (Catmull-Rom) interpolation.
///
/// Converts arbitrary `(src_rate, src_channels)` PCM `f32` frames into interleaved
/// stereo `(dst_rate, 2)` frames with zero heap allocations after warmup and a
/// zero-copy fast path when `src_rate == dst_rate` and `src_channels == 2`.
pub struct StereoResampler {
    src_rate: u32,
    src_channels: usize,
    dst_rate: u32,
    step: f64,
    phase: f64,
    history: [[f32; 2]; 4],
    primed: usize,
    last_frame: [f32; 2],
}

impl StereoResampler {
    /// Creates a new `StereoResampler` for the given source and destination formats.
    pub fn new(src_rate: u32, src_channels: usize, dst_rate: u32) -> Self {
        let safe_src = src_rate.max(1);
        let safe_dst = dst_rate.max(1);
        Self {
            src_rate: safe_src,
            src_channels,
            dst_rate: safe_dst,
            step: f64::from(safe_src) / f64::from(safe_dst),
            phase: 0.0,
            history: [[0.0; 2]; 4],
            primed: 0,
            last_frame: [0.0; 2],
        }
    }

    /// Reconfigures source format if a stream changes sample rate or channel count.
    ///
    /// Resets filter history only if the source parameters actually changed.
    pub fn reconfigure(&mut self, src_rate: u32, src_channels: usize) {
        let safe_src = src_rate.max(1);
        if self.src_rate == safe_src && self.src_channels == src_channels {
            return;
        }
        self.src_rate = safe_src;
        self.src_channels = src_channels;
        self.step = f64::from(safe_src) / f64::from(self.dst_rate);
        self.phase = 0.0;
        self.history = [[0.0; 2]; 4];
        self.primed = 0;
        self.last_frame = [0.0; 2];
    }

    /// Resamples interleaved `input` frames and writes interleaved stereo `f32` samples into `out`.
    ///
    /// Clears `out` before writing.
    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        out.clear();
        if self.src_channels == 0 || input.is_empty() {
            return;
        }

        if self.src_rate == self.dst_rate {
            self.process_passthrough(input, out);
            return;
        }

        let frames_in = input.len() / self.src_channels;
        let estimated_out = ((frames_in as f64) / self.step).ceil() as usize + 4;
        out.reserve(estimated_out * 2);

        match self.src_channels {
            1 => {
                for &s in input {
                    self.push_stereo_frame([s, s], out);
                }
            }
            2 => {
                for &frame in input.as_chunks::<2>().0 {
                    self.push_stereo_frame(frame, out);
                }
            }
            ch => {
                for frame in input.chunks_exact(ch) {
                    self.push_stereo_frame([frame[0], frame[1]], out);
                }
            }
        }
    }

    /// Flushes remaining buffered lookahead frames at end-of-stream into `out`.
    ///
    /// Clears `out` before writing.
    pub fn flush(&mut self, out: &mut Vec<f32>) {
        out.clear();
        if self.src_rate == self.dst_rate || self.primed == 0 {
            return;
        }
        let tail = self.last_frame;
        if self.primed < 4 {
            // Ultra-short stream (< 3 input frames): pad remaining priming slots with last frame.
            while self.primed < 4 {
                self.push_stereo_frame(tail, out);
            }
        }
        // Advance past the final two lookahead frames (`k+1`, `k+2`).
        for _ in 0..2 {
            self.push_stereo_frame(tail, out);
        }
        self.primed = 0;
        self.phase = 0.0;
    }

    fn process_passthrough(&self, input: &[f32], out: &mut Vec<f32>) {
        match self.src_channels {
            1 => {
                out.reserve(input.len() * 2);
                for &s in input {
                    out.push(s);
                    out.push(s);
                }
            }
            2 => {
                let even_len = input.len() - (input.len() % 2);
                out.extend_from_slice(&input[..even_len]);
            }
            ch => {
                let frames = input.len() / ch;
                out.reserve(frames * 2);
                for frame in input.chunks_exact(ch) {
                    out.push(frame[0]);
                    out.push(frame[1]);
                }
            }
        }
    }

    #[inline]
    fn push_stereo_frame(&mut self, frame: [f32; 2], out: &mut Vec<f32>) {
        self.last_frame = frame;
        if self.primed < 4 {
            match self.primed {
                0 => {
                    self.history[0] = frame;
                    self.history[1] = frame;
                    self.primed = 2;
                    return;
                }
                2 => {
                    self.history[2] = frame;
                    self.primed = 3;
                    return;
                }
                _ => {
                    self.history[3] = frame;
                    self.primed = 4;
                }
            }
        } else {
            self.history[0] = self.history[1];
            self.history[1] = self.history[2];
            self.history[2] = self.history[3];
            self.history[3] = frame;
            self.phase -= 1.0;
        }

        while self.phase < 1.0 {
            let t = self.phase as f32;
            let l = catmull_rom(
                self.history[0][0],
                self.history[1][0],
                self.history[2][0],
                self.history[3][0],
                t,
            );
            let r = catmull_rom(
                self.history[0][1],
                self.history[1][1],
                self.history[2][1],
                self.history[3][1],
                t,
            );
            out.push(l);
            out.push(r);
            self.phase += self.step;
        }
    }
}

#[inline]
fn catmull_rom(y0: f32, y1: f32, y2: f32, y3: f32, t: f32) -> f32 {
    let a0 = -0.5 * y0 + 1.5 * y1 - 1.5 * y2 + 0.5 * y3;
    let a1 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
    let a2 = -0.5 * y0 + 0.5 * y2;
    let a3 = y1;
    ((a0 * t + a1) * t + a2) * t + a3
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    #[test]
    fn equal_rate_passthrough() {
        let mut resampler = StereoResampler::new(48_000, 2, 48_000);
        let input: Vec<f32> = (0..256)
            .flat_map(|i| {
                let v = (i as f32) / 256.0;
                [v, -v]
            })
            .collect();
        let mut out = Vec::new();
        resampler.process(&input, &mut out);
        assert_eq!(out, input);

        let mut flushed = Vec::new();
        resampler.flush(&mut flushed);
        assert!(flushed.is_empty());
    }

    #[test]
    fn upsample_44100_to_48000_sine_accuracy_and_frame_count() {
        let src_rate = 44_100u32;
        let dst_rate = 48_000u32;
        let freq = 440.0f64;

        let mut input = Vec::with_capacity(src_rate as usize * 2);
        for n in 0..src_rate as usize {
            let s = ((TAU * freq * (n as f64)) / f64::from(src_rate)).sin() as f32;
            input.push(s);
            input.push(s * 0.5);
        }

        let mut resampler = StereoResampler::new(src_rate, 2, dst_rate);
        let mut collected = Vec::with_capacity(dst_rate as usize * 2 + 16);
        let mut chunk_out = Vec::new();

        for chunk in input.chunks(1024 * 2) {
            resampler.process(chunk, &mut chunk_out);
            collected.extend_from_slice(&chunk_out);
        }
        resampler.flush(&mut chunk_out);
        collected.extend_from_slice(&chunk_out);

        let out_frames = collected.len() / 2;
        assert!(
            (out_frames as i64 - i64::from(dst_rate)).abs() <= 4,
            "expected ~48000 frames, got {out_frames}"
        );

        let mut max_err_l = 0.0f32;
        let mut max_err_r = 0.0f32;
        for n in 10..(out_frames - 10) {
            let expected = ((TAU * freq * (n as f64)) / f64::from(dst_rate)).sin() as f32;
            let err_l = (collected[n * 2] - expected).abs();
            let err_r = (collected[n * 2 + 1] - expected * 0.5).abs();
            max_err_l = max_err_l.max(err_l);
            max_err_r = max_err_r.max(err_r);
        }

        assert!(
            max_err_l < 1.5e-3,
            "left channel cubic error too high: {max_err_l}"
        );
        assert!(
            max_err_r < 1e-3,
            "right channel cubic error too high: {max_err_r}"
        );
    }

    #[test]
    fn mono_to_stereo_duplication() {
        // Equal-rate mono -> stereo
        let mut passthrough = StereoResampler::new(48_000, 1, 48_000);
        let mono: Vec<f32> = (0..100).map(|i| (i as f32) * 0.01).collect();
        let mut out = Vec::new();
        passthrough.process(&mono, &mut out);
        assert_eq!(out.len(), mono.len() * 2);
        for (i, &m) in mono.iter().enumerate() {
            assert_eq!(out[i * 2], m);
            assert_eq!(out[i * 2 + 1], m);
        }

        // Resampled mono -> stereo (44100 -> 48000)
        let mut resampled = StereoResampler::new(44_100, 1, 48_000);
        let mono_sine: Vec<f32> = (0..4410)
            .map(|i| ((TAU * 440.0 * (i as f64)) / 44_100.0).sin() as f32)
            .collect();
        resampled.process(&mono_sine, &mut out);
        assert!(!out.is_empty());
        assert_eq!(out.len() % 2, 0);
        for frame in out.as_chunks::<2>().0 {
            assert_eq!(frame[0], frame[1]);
        }
    }
}
