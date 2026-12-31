use std::f64::consts::PI;

/// Half-width in input frames at `dst_rate >= src_rate` (32-tap kernel).
const BASE_HALF_TAPS: f64 = 16.0;
/// Upper bound on half-width when downsampling aggressively.
const MAX_HALF_TAPS: usize = 64;
/// Sub-sample table entries per tap (linearly interpolated).
const TABLE_RES: usize = 128;
/// Drain consumed history once this many stale frames accumulate.
const DRAIN_THRESHOLD: usize = 256;
/// -3.01 dB ITU-R BS.775 center/surround mixdown coefficient (`1 / sqrt(2)`).
const INV_SQRT2: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// Streaming Blackman-windowed sinc stereo resampler with ITU-R BS.775 multichannel downmix.
///
/// Converts arbitrary `(src_rate, src_channels)` PCM `f32` frames into interleaved
/// stereo `(dst_rate, 2)` frames with zero heap allocations after warmup and a
/// direct passthrough when `src_rate == dst_rate`.
pub struct StereoResampler {
    src_rate: u32,
    src_channels: usize,
    dst_rate: u32,
    step: f64,
    half: usize,
    table: Vec<f32>,
    history: Vec<[f32; 2]>,
    pos: f64,
}

impl StereoResampler {
    /// Creates a new `StereoResampler` for the given source and destination formats.
    pub fn new(src_rate: u32, src_channels: usize, dst_rate: u32) -> Self {
        let safe_src = src_rate.max(1);
        let safe_dst = dst_rate.max(1);
        let mut table = Vec::with_capacity(MAX_HALF_TAPS * TABLE_RES + 2);
        let half = build_kernel(safe_src, safe_dst, &mut table);
        let mut history = Vec::with_capacity(half * 2 + 2048);
        history.resize(half, [0.0; 2]);
        Self {
            src_rate: safe_src,
            src_channels,
            dst_rate: safe_dst,
            step: f64::from(safe_src) / f64::from(safe_dst),
            half,
            table,
            history,
            pos: half as f64,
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
        let rate_changed = self.src_rate != safe_src;
        self.src_rate = safe_src;
        self.src_channels = src_channels;
        self.step = f64::from(safe_src) / f64::from(self.dst_rate);
        if rate_changed && safe_src != self.dst_rate {
            self.half = build_kernel(safe_src, self.dst_rate, &mut self.table);
        }
        self.history.clear();
        self.history.resize(self.half, [0.0; 2]);
        self.pos = self.half as f64;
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
            process_passthrough(self.src_channels, input, out);
            return;
        }

        let frames_in = input.len() / self.src_channels;
        let estimated_out = ((frames_in as f64) / self.step).ceil() as usize + 8;
        out.reserve(estimated_out * 2);

        self.append_input(input);
        while let Some(frame) = self.next_frame() {
            out.extend_from_slice(&frame);
        }
        self.discard_consumed();
    }

    /// Reserves space for bounded callback input plus the retained sinc history.
    pub fn reserve_streaming_input(&mut self, frames: usize) {
        self.history
            .reserve(frames + 2 * MAX_HALF_TAPS + DRAIN_THRESHOLD);
    }

    /// Appends stereo input after the previous batch has been pulled as far as possible.
    pub fn push_stereo(&mut self, input: &[f32]) {
        self.history.extend_from_slice(input.as_chunks::<2>().0);
    }

    /// Pulls at most one device chunk. Unread frames stay in the sinc history.
    pub fn pull_stereo(&mut self, out: &mut [f32]) -> usize {
        let mut written = 0;
        for output in out.as_chunks_mut::<2>().0 {
            let Some(frame) = self.next_frame() else {
                break;
            };
            *output = frame;
            written += 2;
        }
        self.discard_consumed();
        written
    }

    fn append_input(&mut self, input: &[f32]) {
        match self.src_channels {
            1 => self.history.extend(input.iter().map(|&s| [s, s])),
            2 => self.history.extend_from_slice(input.as_chunks::<2>().0),
            ch => self
                .history
                .extend(input.chunks_exact(ch).map(downmix_to_stereo)),
        }
    }

    fn next_frame(&mut self) -> Option<[f32; 2]> {
        let safe_limit = (self.history.len() as f64) - (self.half as f64);
        if self.pos >= safe_limit {
            return None;
        }
        let frame = self.interpolate_at(self.pos);
        self.pos += self.step;
        Some(frame)
    }

    fn discard_consumed(&mut self) {
        let done = (self.pos.floor() as usize)
            .saturating_sub(self.half)
            .min(self.history.len());
        if done >= DRAIN_THRESHOLD {
            self.history.drain(..done);
            self.pos -= done as f64;
        }
    }

    /// Flushes remaining buffered lookahead frames at end-of-stream into `out`.
    ///
    /// Clears `out` before writing.
    pub fn flush(&mut self, out: &mut Vec<f32>) {
        out.clear();
        if self.src_rate == self.dst_rate || self.history.len() <= self.half {
            return;
        }

        let end_pos = self.history.len() as f64;
        self.history.resize(self.history.len() + self.half + 1, [0.0; 2]);
        while self.pos < end_pos {
            let frame = self.interpolate_at(self.pos);
            out.push(frame[0]);
            out.push(frame[1]);
            self.pos += self.step;
        }

        self.history.clear();
        self.history.resize(self.half, [0.0; 2]);
        self.pos = self.half as f64;
    }

    #[inline]
    fn interpolate_at(&self, pos: f64) -> [f32; 2] {
        let base = pos.floor() as usize;
        let lo = base.saturating_sub(self.half);
        let hi = (base + self.half).min(self.history.len() - 1);
        let mut l = 0.0_f32;
        let mut r = 0.0_f32;
        let mut sum = 0.0_f32;

        for (k, s) in self.history[lo..=hi].iter().enumerate() {
            let idx = lo + k;
            let w = self.kernel_at((idx as f64) - pos);
            sum += w;
            l += w * s[0];
            r += w * s[1];
        }

        if sum != 0.0 {
            let inv = 1.0 / sum;
            [l * inv, r * inv]
        } else {
            [0.0, 0.0]
        }
    }

    #[inline]
    fn kernel_at(&self, x: f64) -> f32 {
        let p = x.abs() * (TABLE_RES as f64);
        let i = p as usize;
        match (self.table.get(i), self.table.get(i + 1)) {
            (Some(&a), Some(&b)) => a + (b - a) * ((p - (i as f64)) as f32),
            _ => 0.0,
        }
    }
}

fn build_kernel(src_rate: u32, dst_rate: u32, table: &mut Vec<f32>) -> usize {
    let ratio_scale = (f64::from(dst_rate) / f64::from(src_rate)).min(1.0);
    let cutoff = 0.95 * ratio_scale;
    let width = (BASE_HALF_TAPS / ratio_scale).min(MAX_HALF_TAPS as f64);
    let half = (width.ceil() as usize).clamp(BASE_HALF_TAPS as usize, MAX_HALF_TAPS);
    let table_len = (half * TABLE_RES) + 2;
    table.clear();

    for i in 0..table_len {
        let x = (i as f64) / (TABLE_RES as f64);
        let val = if x < width {
            let arg = PI * cutoff * x;
            let sinc = if arg.abs() < 1e-12 {
                1.0
            } else {
                arg.sin() / arg
            };
            let u = PI * x / width;
            let blackman = 0.42 + 0.5 * u.cos() + 0.08 * (2.0 * u).cos();
            (cutoff * sinc * blackman) as f32
        } else {
            0.0
        };
        table.push(val);
    }

    half
}

fn process_passthrough(src_channels: usize, input: &[f32], out: &mut Vec<f32>) {
    match src_channels {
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
                let stereo = downmix_to_stereo(frame);
                out.push(stereo[0]);
                out.push(stereo[1]);
            }
        }
    }
}

/// ITU-R BS.775 stereo downmix for multichannel layouts (`[FL, FR, FC, LFE, BL, BR, SL, SR]`).
#[inline]
pub fn downmix_to_stereo(frame: &[f32]) -> [f32; 2] {
    match frame.len() {
        0 => [0.0, 0.0],
        1 => [frame[0], frame[0]],
        2 => [frame[0], frame[1]],
        3 => {
            // 3.0: [FL, FR, FC]
            let c = INV_SQRT2 * frame[2];
            [frame[0] + c, frame[1] + c]
        }
        4 => {
            // 4.0: [FL, FR, BL, BR]
            [frame[0] + INV_SQRT2 * frame[2], frame[1] + INV_SQRT2 * frame[3]]
        }
        5 => {
            // 5.0: [FL, FR, FC, BL, BR]
            let c = INV_SQRT2 * frame[2];
            [
                frame[0] + c + INV_SQRT2 * frame[3],
                frame[1] + c + INV_SQRT2 * frame[4],
            ]
        }
        6 => {
            // 5.1: [FL, FR, FC, LFE, BL, BR] — omit LFE per ITU-R BS.775-3.
            let c = INV_SQRT2 * frame[2];
            [
                frame[0] + c + INV_SQRT2 * frame[4],
                frame[1] + c + INV_SQRT2 * frame[5],
            ]
        }
        _ => {
            // 7.1: [FL, FR, FC, LFE, BL, BR, SL, SR]
            let c = INV_SQRT2 * frame[2];
            let l_surr = if frame.len() >= 8 {
                0.5 * INV_SQRT2 * (frame[4] + frame[6])
            } else {
                INV_SQRT2 * frame[4]
            };
            let r_surr = if frame.len() >= 8 {
                0.5 * INV_SQRT2 * (frame[5] + frame[7])
            } else {
                INV_SQRT2 * frame[5]
            };
            [frame[0] + c + l_surr, frame[1] + c + r_surr]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    #[test]
    fn bounded_stereo_pull_reuses_storage_after_rate_changes() {
        let mut resampler = StereoResampler::new(48_000, 2, 192_000);
        resampler.reserve_streaming_input(4096);
        let storage = (resampler.table.as_ptr(), resampler.history.as_ptr());
        let input: Vec<_> = (0..4096 * 2).map(|i| (i as f32 * 0.013).sin()).collect();
        let mut out = [0.0; 400];
        for rate in [12_000, 48_000, 384_000] {
            resampler.reconfigure(rate, 2);
            let mut reference = StereoResampler::new(rate, 2, 192_000);
            let mut expected = Vec::new();
            reference.process(&input, &mut expected);
            resampler.push_stereo(&input);
            for samples in expected.chunks(out.len()) {
                assert_eq!(
                    resampler.pull_stereo(&mut out[..samples.len()]),
                    samples.len()
                );
                assert_eq!(&out[..samples.len()], samples);
            }
            assert_eq!(resampler.pull_stereo(&mut out), 0);
            assert_eq!(
                (resampler.table.as_ptr(), resampler.history.as_ptr()),
                storage
            );
        }
    }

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
        for n in 32..(out_frames - 32) {
            let expected = ((TAU * freq * (n as f64)) / f64::from(dst_rate)).sin() as f32;
            let err_l = (collected[n * 2] - expected).abs();
            let err_r = (collected[n * 2 + 1] - expected * 0.5).abs();
            max_err_l = max_err_l.max(err_l);
            max_err_r = max_err_r.max(err_r);
        }

        assert!(
            max_err_l < 1e-4,
            "left channel windowed-sinc error too high: {max_err_l}"
        );
        assert!(
            max_err_r < 1e-4,
            "right channel windowed-sinc error too high: {max_err_r}"
        );
    }

    #[test]
    fn mono_to_stereo_duplication() {
        let mut passthrough = StereoResampler::new(48_000, 1, 48_000);
        let mono: Vec<f32> = (0..100).map(|i| (i as f32) * 0.01).collect();
        let mut out = Vec::new();
        passthrough.process(&mono, &mut out);
        assert_eq!(out.len(), mono.len() * 2);
        for (i, &m) in mono.iter().enumerate() {
            assert_eq!(out[i * 2], m);
            assert_eq!(out[i * 2 + 1], m);
        }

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

    #[test]
    fn windowed_sinc_preserves_dc_unity_15_to_18khz_passband_and_attenuates_stopband_over_50db() {
        // 1. DC unity gain across 44.1 -> 48 kHz and 48 -> 44.1 kHz
        for (src, dst) in [(44_100, 48_000), (48_000, 44_100)] {
            let mut r = StereoResampler::new(src, 2, dst);
            let dc = vec![0.75_f32; 4096 * 2];
            let mut out = Vec::new();
            r.process(&dc, &mut out);
            let frames = out.len() / 2;
            for i in 128..(frames - 64) {
                assert!((out[i * 2] - 0.75).abs() < 1e-6);
                assert!((out[i * 2 + 1] - 0.75).abs() < 1e-6);
            }
        }

        // 2. High-frequency passband flatness at 15 kHz & 18 kHz (44.1 -> 48 kHz):
        // Old 4-point Catmull-Rom drops > 3 dB at 18 kHz; Blackman sinc stays within < 0.2 dB.
        for freq in [15_000.0_f64, 18_000.0_f64] {
            let mut r = StereoResampler::new(44_100, 2, 48_000);
            let frames = 8_820usize;
            let mut input = Vec::with_capacity(frames * 2);
            for n in 0..frames {
                let s = ((TAU * freq * (n as f64)) / 44_100.0).sin() as f32;
                input.push(s);
                input.push(s);
            }
            let mut out = Vec::new();
            r.process(&input, &mut out);
            let steady = &out[512 * 2..out.len() - 256 * 2];
            let rms_in = 1.0_f64 / 2.0_f64.sqrt();
            let rms_out = (steady
                .as_chunks::<2>()
                .0
                .iter()
                .map(|f| f64::from(f[0]) * f64::from(f[0]))
                .sum::<f64>()
                / ((steady.len() / 2) as f64))
                .sqrt();
            let gain_db = 20.0 * (rms_out / rms_in).log10();
            assert!(
                gain_db.abs() < 0.25,
                "{freq} Hz passband gain drifted by {gain_db:.3} dB"
            );
        }

        // 3. Stopband attenuation > 50 dB when downsampling 96 -> 48 kHz with a 30 kHz alias tone.
        let mut down = StereoResampler::new(96_000, 2, 48_000);
        let frames = 9_600usize;
        let mut alias_in = Vec::with_capacity(frames * 2);
        for n in 0..frames {
            let s = ((TAU * 30_000.0 * (n as f64)) / 96_000.0).sin() as f32;
            alias_in.push(s);
            alias_in.push(s);
        }
        let mut alias_out = Vec::new();
        down.process(&alias_in, &mut alias_out);
        let steady = &alias_out[256 * 2..alias_out.len() - 128 * 2];
        let peak = steady
            .iter()
            .fold(0.0_f32, |m, &x| m.max(x.abs()));
        let atten_db = -20.0 * peak.max(1e-9).log10();
        assert!(
            atten_db > 50.0,
            "expected > 50 dB stopband attenuation at 30 kHz (96->48 kHz), got {atten_db:.1} dB"
        );
    }

    #[test]
    fn downmixes_5_1_via_itu_r_bs_775_omitting_lfe() {
        // 5.1 layout: [FL, FR, FC, LFE, BL, BR]
        let frame_51 = [0.2_f32, 0.1_f32, 0.4_f32, 0.99_f32, 0.3_f32, 0.5_f32];
        let mut r = StereoResampler::new(48_000, 6, 48_000);
        let mut out = Vec::new();
        r.process(&frame_51, &mut out);
        assert_eq!(out.len(), 2);
        let expected_l = 0.2 + INV_SQRT2 * 0.4 + INV_SQRT2 * 0.3;
        let expected_r = 0.1 + INV_SQRT2 * 0.4 + INV_SQRT2 * 0.5;
        assert!((out[0] - expected_l).abs() < 1e-6);
        assert!((out[1] - expected_r).abs() < 1e-6);
    }
}
