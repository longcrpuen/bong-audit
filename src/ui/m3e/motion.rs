//! Material 3 Expressive (M3E) damped harmonic spring solver & motion tokens (Wave UI-1b).
//!
//! All springs obey the zero-idle settle contract: once position and velocity enter
//! their settle tolerances, the spring snaps exactly to its target and reports
//! `needs_repaint = false` so idle GPU stays at 0.0%.

use bong::config::M3eMotionPreset;

const MAX_DT_SECS: f32 = 0.05;
const MAX_SUBSTEP_SECS: f32 = 1.0 / 240.0;
const SETTLE_POS_EPS: f32 = 0.001;
const SETTLE_VEL_EPS: f32 = 0.005;

/// Damped harmonic spring parameters (`F = -k * (x - target) - c * v`, `c = 2 * zeta * sqrt(k)`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpringSpec {
    pub stiffness: f32,
    pub damping_ratio: f32,
}

impl SpringSpec {
    #[inline]
    pub const fn new(stiffness: f32, damping_ratio: f32) -> Self {
        Self {
            stiffness,
            damping_ratio,
        }
    }

    /// Maps a persisted `M3eMotionPreset` to its canonical M3E spatial spring tokens.
    #[inline]
    pub const fn from_preset(preset: M3eMotionPreset) -> Self {
        match preset {
            M3eMotionPreset::Expressive => Self::new(380.0, 0.80),
            M3eMotionPreset::Standard => Self::new(700.0, 0.90),
            M3eMotionPreset::Fluid => Self::new(200.0, 0.80),
        }
    }

    /// M3E Expressive slow spatial spring for sheet transitions.
    #[inline]
    pub const fn focus_sheet(_preset: M3eMotionPreset) -> Self {
        SHEET_SLIDE
    }
}

impl Default for SpringSpec {
    #[inline]
    fn default() -> Self {
        Self::from_preset(M3eMotionPreset::Expressive)
    }
}

/// Official M3E fast spatial micro-interaction spring (press feedback, handle width).
pub const FAST_SPATIAL: SpringSpec = SpringSpec::new(800.0, 0.60);
/// Official M3E fast effects spring (critically damped opacity/bubble transitions).
pub const FAST_EFFECTS: SpringSpec = SpringSpec::new(3800.0, 1.0);
/// Official M3E default effects spring (critically damped tonal color/alpha transitions).
pub const DEFAULT_EFFECTS: SpringSpec = SpringSpec::new(1600.0, 1.0);
/// Official M3E slow effects spring (critically damped opacity decay).
pub const SLOW_EFFECTS: SpringSpec = SpringSpec::new(800.0, 1.0);
/// Official M3E 7-shape loading indicator morph spring (subtle ~9.5% overshoot).
pub const LOADING_MORPH: SpringSpec = SpringSpec::new(200.0, 0.60);
/// Silky deceleration slide spring (~480–520 ms) for Action Island & Settings Accordion.
pub const PANEL_SLIDE: SpringSpec = SpringSpec::new(180.0, 0.92);
/// M3E Expressive slow spatial spring with ~3.2% overshoot for Focus Sheet & Queue Drawers.
pub const SHEET_SLIDE: SpringSpec = SpringSpec::new(115.0, 0.74);

/// Returns the per-frame animation `dt` on pass 0, or `0.0` on multi-pass `egui` reruns
/// (`num_completed_passes > 0`) so springs and disc rotation never double-step.
#[inline]
pub fn frame_animation_dt(ctx: &egui::Context) -> f32 {
    if ctx.output(|o| o.num_completed_passes > 0) {
        return 0.0;
    }
    ctx.input(|i| i.stable_dt).clamp(0.0, 1.0 / 30.0)
}

/// 1D damped harmonic spring with frame-rate-independent fixed sub-stepping and
/// deterministic zero-idle settling.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spring1D {
    pub value: f32,
    pub velocity: f32,
    pub target: f32,
    pub spec: SpringSpec,
}

impl Spring1D {
    /// Creates a settled spring at `initial`.
    #[inline]
    pub fn new(initial: f32, spec: SpringSpec) -> Self {
        let initial = if initial.is_finite() { initial } else { 0.0 };
        Self {
            value: initial,
            velocity: 0.0,
            target: initial,
            spec,
        }
    }

    #[inline]
    pub fn set_target(&mut self, target: f32) {
        if target.is_finite() {
            self.target = target;
        }
    }

    #[inline]
    pub fn set_spec(&mut self, spec: SpringSpec) {
        self.spec = spec;
    }

    /// Immediately jumps to `value` with zero velocity and settled state.
    #[inline]
    pub fn snap(&mut self, value: f32) {
        let value = if value.is_finite() { value } else { 0.0 };
        self.value = value;
        self.target = value;
        self.velocity = 0.0;
    }

    #[inline]
    pub fn is_settled(&self) -> bool {
        (self.value - self.target).abs() < SETTLE_POS_EPS && self.velocity.abs() < SETTLE_VEL_EPS
    }

    /// Advances the spring by `dt_secs` (clamped to `0.0..=0.05` and integrated with
    /// RK2 sub-steps `<= 1/240s`). Returns `true` if another frame repaint is needed,
    /// or `false` once settled at `value == target` and `velocity == 0.0`.
    pub fn step(&mut self, dt_secs: f32) -> bool {
        if !self.value.is_finite() || !self.velocity.is_finite() || !self.target.is_finite() {
            let clean = if self.target.is_finite() {
                self.target
            } else {
                0.0
            };
            self.snap(clean);
            return false;
        }

        if self.is_settled() {
            self.value = self.target;
            self.velocity = 0.0;
            return false;
        }

        if !dt_secs.is_finite() || dt_secs <= 0.0 {
            return true;
        }

        let dt = dt_secs.clamp(0.0, MAX_DT_SECS);
        let fallback = SpringSpec::default();
        let k = if self.spec.stiffness.is_finite() && self.spec.stiffness > 0.0 {
            self.spec.stiffness.clamp(1.0, 20_000.0)
        } else {
            fallback.stiffness
        };
        let zeta = if self.spec.damping_ratio.is_finite() && self.spec.damping_ratio > 0.0 {
            self.spec.damping_ratio.clamp(0.05, 4.0)
        } else {
            fallback.damping_ratio
        };
        let c = 2.0 * zeta * k.sqrt();
        // Keep RK2 inside its stability region even for stiff/overdamped custom specs.
        let max_h = MAX_SUBSTEP_SECS
            .min(0.5 / c.max(1.0))
            .min(0.5 / k.sqrt().max(1.0));
        let steps = (dt / max_h).ceil().clamp(1.0, 256.0) as u32;
        let h = dt / steps as f32;

        let target = self.target;
        let mut x = self.value;
        let mut v = self.velocity;

        for _ in 0..steps {
            let a1 = -k * (x - target) - c * v;
            let x_pred = x + v * h;
            let v_pred = v + a1 * h;
            let a2 = -k * (x_pred - target) - c * v_pred;
            x += 0.5 * (v + v_pred) * h;
            v += 0.5 * (a1 + a2) * h;
        }

        if !x.is_finite() || !v.is_finite() {
            self.snap(target);
            return false;
        }

        self.value = x;
        self.velocity = v;

        if self.is_settled() {
            self.value = target;
            self.velocity = 0.0;
            false
        } else {
            true
        }
    }

    /// Steps the spring while capping the first wake-from-idle frame from rest to `wake_dt`
    /// (`[0.001, 1/60]`). When `dt <= 0.0` (e.g. pass `>= 1` of a multi-pass frame), returns
    /// `!self.is_settled()` without advancing physics or clearing repaint need.
    pub fn step_waking(&mut self, dt: f32, wake_dt: f32) -> bool {
        if !dt.is_finite() || dt <= 0.0 {
            return !self.is_settled();
        }
        let effective_dt =
            if self.velocity == 0.0 && (self.value - self.target).abs() > SETTLE_POS_EPS {
                let wake_cap = if wake_dt.is_finite() {
                    wake_dt.clamp(0.001, 1.0 / 60.0)
                } else {
                    1.0 / 60.0
                };
                dt.min(wake_cap)
            } else {
                dt
            };
        self.step(effective_dt)
    }
}

/// Evaluates a monotonic CSS `cubic-bezier(x1, y1, x2, y2)` easing curve at `t in [0, 1]`.
pub fn eval_cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32, t: f32) -> f32 {
    if !t.is_finite() || t <= 0.0 {
        return 0.0;
    }
    if t >= 1.0 {
        return 1.0;
    }

    let x1 = if x1.is_finite() { x1.clamp(0.0, 1.0) } else { 0.0 };
    let x2 = if x2.is_finite() { x2.clamp(0.0, 1.0) } else { 1.0 };
    let y1 = if y1.is_finite() { y1 } else { 0.0 };
    let y2 = if y2.is_finite() { y2 } else { 1.0 };

    let cx = 3.0 * x1;
    let bx = 3.0 * (x2 - x1) - cx;
    let ax = 1.0 - cx - bx;

    let cy = 3.0 * y1;
    let by = 3.0 * (y2 - y1) - cy;
    let ay = 1.0 - cy - by;

    let sample_x = |u: f32| ((ax * u + bx) * u + cx) * u;
    let sample_dx = |u: f32| (3.0 * ax * u + 2.0 * bx) * u + cx;
    let sample_y = |u: f32| ((ay * u + by) * u + cy) * u;

    // Bracketed Newton-Raphson guarantees convergence even where X'(u) nears zero.
    let mut lo = 0.0_f32;
    let mut hi = 1.0_f32;
    let mut u = t;

    for _ in 0..12 {
        let err = sample_x(u) - t;
        if err.abs() < 1e-6 {
            break;
        }
        if err < 0.0 {
            lo = u;
        } else {
            hi = u;
        }
        let dx = sample_dx(u);
        let next = if dx.abs() > 1e-6 { u - err / dx } else { -1.0 };
        u = if next > lo && next < hi {
            next
        } else {
            0.5 * (lo + hi)
        };
    }

    sample_y(u)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_to_settle(spec: SpringSpec, dt: f32, max_steps: usize) -> (Spring1D, usize) {
        let mut spring = Spring1D::new(0.0, spec);
        spring.set_target(1.0);
        for step in 1..=max_steps {
            if !spring.step(dt) {
                return (spring, step);
            }
        }
        (spring, max_steps)
    }

    #[test]
    fn spring_converges_and_settles_across_all_presets_at_60hz_and_144hz() {
        let specs = [
            ("Expressive", SpringSpec::from_preset(M3eMotionPreset::Expressive)),
            ("Standard", SpringSpec::from_preset(M3eMotionPreset::Standard)),
            ("Fluid", SpringSpec::from_preset(M3eMotionPreset::Fluid)),
            ("FAST_SPATIAL", FAST_SPATIAL),
            ("FAST_EFFECTS", FAST_EFFECTS),
            ("DEFAULT_EFFECTS", DEFAULT_EFFECTS),
            ("LOADING_MORPH", LOADING_MORPH),
            ("PANEL_SLIDE", PANEL_SLIDE),
            ("SHEET_SLIDE", SHEET_SLIDE),
        ];

        for (name, spec) in specs {
            for (hz, dt) in [(60, 1.0 / 60.0), (144, 1.0 / 144.0)] {
                let max_steps = hz * 3;
                let (mut spring, steps) = run_to_settle(spec, dt, max_steps);
                assert!(
                    steps < max_steps,
                    "{name} at {hz}Hz failed to settle within 3s (value={}, vel={})",
                    spring.value,
                    spring.velocity
                );
                assert!(spring.is_settled());
                assert_eq!(spring.value, 1.0);
                assert_eq!(spring.velocity, 0.0);
                // Zero-idle guarantee: subsequent frames must stay settled with no repaint.
                assert!(!spring.step(dt));
                assert_eq!(spring.value, 1.0);
                assert_eq!(spring.velocity, 0.0);
            }
        }
    }

    #[test]
    fn spring_is_frame_rate_independent_between_60hz_and_144hz() {
        for preset in M3eMotionPreset::ALL {
            let spec = SpringSpec::from_preset(preset);
            let mut s60 = Spring1D::new(0.0, spec);
            let mut s144 = Spring1D::new(0.0, spec);
            s60.set_target(1.0);
            s144.set_target(1.0);

            // Simulate exact 0.25s elapsed time at 60 Hz (15 steps) vs 144 Hz (36 steps).
            for _ in 0..15 {
                s60.step(1.0 / 60.0);
            }
            for _ in 0..36 {
                s144.step(1.0 / 144.0);
            }
            assert!(
                (s60.value - s144.value).abs() < 0.005,
                "{preset:?} diverged across refresh rates: 60Hz={} vs 144Hz={}",
                s60.value,
                s144.value
            );
        }
    }

    #[test]
    fn spring_handles_large_dt_spikes_and_non_finite_inputs() {
        for preset in M3eMotionPreset::ALL {
            let mut spring = Spring1D::new(0.0, SpringSpec::from_preset(preset));
            spring.set_target(1.0);
            for _ in 0..60 {
                spring.step(0.5);
                assert!(spring.value.is_finite());
                assert!(spring.velocity.is_finite());
                assert!(
                    spring.value > -0.5 && spring.value < 1.5,
                    "{preset:?} diverged on 0.5s dt spike: {}",
                    spring.value
                );
            }
            assert!(spring.is_settled());
            assert_eq!(spring.value, 1.0);
            assert_eq!(spring.velocity, 0.0);
        }

        let mut bad = Spring1D::new(0.0, FAST_EFFECTS);
        bad.set_target(1.0);
        assert!(bad.step(f32::NAN));
        assert!(bad.step(-0.1));
        assert!(bad.value.is_finite());
        bad.snap(0.4);
        assert!(!bad.step(1.0 / 60.0));
        assert_eq!(bad.value, 0.4);

        let mut extreme = Spring1D::new(0.0, SpringSpec::new(20_000.0, 4.0));
        extreme.set_target(1.0);
        for _ in 0..120 {
            extreme.step(1.0 / 60.0);
            assert!(extreme.value.is_finite() && extreme.velocity.is_finite());
        }
        assert!(extreme.is_settled());
    }

    #[test]
    fn eval_cubic_bezier_is_monotonic_with_exact_endpoints() {
        assert_eq!(eval_cubic_bezier(0.24, 0.0, 0.68, 0.91, 0.0), 0.0);
        assert_eq!(eval_cubic_bezier(0.24, 0.0, 0.68, 0.91, 1.0), 1.0);
        assert_eq!(eval_cubic_bezier(0.24, 0.0, 0.68, 0.91, -0.5), 0.0);
        assert_eq!(eval_cubic_bezier(0.24, 0.0, 0.68, 0.91, 1.5), 1.0);
        assert_eq!(eval_cubic_bezier(0.24, 0.0, 0.68, 0.91, f32::NAN), 0.0);

        let mut prev = 0.0_f32;
        for i in 1..=100 {
            let t = i as f32 / 100.0;
            let y = eval_cubic_bezier(0.24, 0.0, 0.68, 0.91, t);
            assert!(y.is_finite());
            assert!(
                y >= prev - 1e-6,
                "cubic-bezier not monotonic at t={t}: {y} < {prev}"
            );
            prev = y;
        }
        assert!((prev - 1.0).abs() < 1e-6);
    }

    #[test]
    fn focus_sheet_spring_uses_sheet_slide_with_gentle_overshoot_and_zero_idle_settle() {
        for preset in M3eMotionPreset::ALL {
            let spec = SpringSpec::focus_sheet(preset);
            assert_eq!(spec, SHEET_SLIDE);
            assert_eq!(spec.stiffness, 115.0);
            assert_eq!(spec.damping_ratio, 0.74);

            let dt = 1.0 / 144.0;
            let mut open = Spring1D::new(0.0, spec);
            open.set_target(1.0);
            let mut max_open = 0.0_f32;
            for _ in 0..240 {
                let moving = open.step_waking(dt, dt);
                max_open = max_open.max(open.value);
                if !moving {
                    break;
                }
            }
            assert!(
                (1.025..=1.045).contains(&max_open),
                "{preset:?} SHEET_SLIDE open must overshoot by 2.5–4.5%, got peak {max_open}"
            );
            assert!(open.is_settled());
            assert_eq!(open.value, 1.0);
            assert_eq!(open.velocity, 0.0);
            assert!(!open.step_waking(dt, dt), "settled SHEET_SLIDE must not request repaint");

            open.set_target(0.0);
            let mut min_close = 1.0_f32;
            for _ in 0..240 {
                let moving = open.step_waking(dt, dt);
                min_close = min_close.min(open.value);
                if !moving {
                    break;
                }
            }
            assert!(
                (-0.045..=-0.025).contains(&min_close),
                "{preset:?} SHEET_SLIDE close undershot bounds: {min_close}"
            );
            assert!(open.is_settled());
            assert_eq!(open.value, 0.0);
            assert_eq!(open.velocity, 0.0);
            assert!(!open.step_waking(dt, dt), "settled SHEET_SLIDE close must not request repaint");
        }
    }

    #[test]
    fn panel_slide_and_focus_sheet_have_smooth_braking_tails() {
        let dt = 1.0 / 60.0;
        let mut panel = Spring1D::new(0.0, PANEL_SLIDE);
        panel.set_target(1.0);
        let mut steps_to_99 = 0usize;
        let mut total_steps = 0usize;
        for step in 1..=180 {
            let moving = panel.step(dt);
            if steps_to_99 == 0 && panel.value >= 0.99 {
                steps_to_99 = step;
            }
            if !moving {
                total_steps = step;
                break;
            }
        }
        let ms_to_99 = steps_to_99 as f32 * dt * 1000.0;
        assert!(
            ms_to_99 > 350.0 && ms_to_99 < 900.0,
            "PANEL_SLIDE 99% settle time {ms_to_99:.1}ms out of expected braking range"
        );
        assert!(total_steps > 0 && panel.is_settled());
        assert!(!panel.step(dt), "settled PANEL_SLIDE must not request repaint");

        for preset in M3eMotionPreset::ALL {
            let fs_spec = SpringSpec::focus_sheet(preset);
            assert_eq!(fs_spec, SHEET_SLIDE);
            let mut fs = Spring1D::new(0.0, fs_spec);
            fs.set_target(1.0);
            let mut fs_steps_99 = 0usize;
            let mut peak = 0.0_f32;
            for step in 1..=240 {
                let moving = fs.step(dt);
                peak = peak.max(fs.value);
                if fs_steps_99 == 0 && fs.value >= 0.99 {
                    fs_steps_99 = step;
                }
                if !moving {
                    break;
                }
            }
            let fs_ms_99 = fs_steps_99 as f32 * dt * 1000.0;
            assert!(
                (250.0..350.0).contains(&fs_ms_99),
                "focus_sheet 99% arrive time {fs_ms_99:.1}ms out of expected range"
            );
            assert!((1.025..=1.045).contains(&peak), "SHEET_SLIDE peak {peak} out of overshoot range");
            assert!(fs.is_settled());
            assert_eq!(fs.value, 1.0);
            assert!(!fs.step(dt), "settled focus_sheet must not request repaint");
        }
    }

    #[test]
    fn step_waking_caps_first_wake_frame_and_preserves_repaint_on_zero_dt() {
        let wake_dt = 1.0 / 144.0;
        let mut waking = Spring1D::new(0.0, SHEET_SLIDE);
        waking.set_target(1.0);
        let mut ref_spring = Spring1D::new(0.0, SHEET_SLIDE);
        ref_spring.set_target(1.0);

        // Frame 1 from rest with a large 50ms wake spike must cap to wake_dt.
        assert!(waking.step_waking(0.05, wake_dt));
        assert!(ref_spring.step(wake_dt));
        assert!((waking.value - ref_spring.value).abs() < 1e-6);
        assert!((waking.velocity - ref_spring.velocity).abs() < 1e-6);

        // Pass >= 1 (dt == 0.0) must not advance physics and must preserve repaint need.
        let val_before = waking.value;
        let vel_before = waking.velocity;
        assert!(waking.step_waking(0.0, wake_dt));
        assert_eq!(waking.value, val_before);
        assert_eq!(waking.velocity, vel_before);

        // Once settled, dt == 0.0 must report false (zero-idle).
        waking.snap(1.0);
        assert!(!waking.step_waking(0.0, wake_dt));
    }

    #[test]
    fn frame_animation_dt_returns_zero_on_multipass_reruns() {
        let ctx = egui::Context::default();
        let mut pass_dts = Vec::new();
        let _ = ctx.run(
            egui::RawInput {
                predicted_dt: 1.0 / 144.0,
                ..Default::default()
            },
            |ctx| {
                let dt = frame_animation_dt(ctx);
                pass_dts.push(dt);
                if pass_dts.len() == 1 {
                    ctx.request_discard("multi-pass test");
                }
            },
        );
        assert_eq!(pass_dts.len(), 2, "expected 2 passes in multi-pass test");
        assert!(
            pass_dts[0] > 0.0 && pass_dts[0] <= 1.0 / 30.0,
            "pass 0 dt should be positive and clamped: {}",
            pass_dts[0]
        );
        assert_eq!(pass_dts[1], 0.0, "pass 1 dt must be 0.0 to prevent double-stepping");
    }

    #[test]
    fn fluid_motion_preset_uses_exact_m3e_v4_damping_ratio() {
        let spec = SpringSpec::from_preset(M3eMotionPreset::Fluid);
        assert_eq!(spec, SpringSpec::new(200.0, 0.80));
        assert!((spec.damping_ratio - 0.80).abs() < 1e-6);
    }
}
