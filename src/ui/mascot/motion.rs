//! Damped harmonic motion, celestial-orb spring lag, and hop arc helpers
//! for the living cloud mascot.
//!
//! Strictly obeys the 0 Hz idle invariant: no continuous patrol or background
//! bobbing loop. All springs advance via `Spring1D::step_waking` and snap to
//! rest within epsilon so settled perched states request zero repaints.

use std::f32::consts::{PI, TAU};

use crate::ui::m3e::motion::{FAST_SPATIAL, Spring1D, SpringSpec, eval_cubic_bezier};

const MAX_DT_SECS: f32 = 0.05;
const WAKE_DT_CAP_SECS: f32 = 1.0 / 60.0;
const INTRO_START_SIZE: f32 = 88.0;
const GAZE_SETTLE_EPS: f32 = 0.005;
const GAZE_SMOOTH_RATE: f32 = 12.0;
const DIZZY_OMEGA: f32 = 9.5;
const FACING_SIGN_DEADZONE: f32 = 0.04;

/// Normalized shoulder offset (`+-x * sprite_size`) behind the cloud body for Layer 0 celestial orbs.
pub const CELESTIAL_SHOULDER_X: f32 = 0.27;
/// Normalized vertical shoulder offset (`y * sprite_size`) behind the upper cloud crown.
pub const CELESTIAL_SHOULDER_Y: f32 = -0.20;

/// Floaty, lightly underdamped spring for the separated Layer 0 celestial orb.
const CELESTIAL_SPRING: SpringSpec = SpringSpec::new(125.0, 0.72);
/// Snappy rebound spring for melt recovery on click (`1.0 -> 0.0` with slight overshoot).
const MELT_RECOVERY_SPRING: SpringSpec = SpringSpec::new(420.0, 0.58);

/// Spring-driven squash/stretch, hop, celestial orb inertia, melt recovery, gaze, and dizzy state.
#[derive(Debug, Clone)]
pub struct MascotMotion {
    pub squash_x: Spring1D,
    pub squash_y: Spring1D,
    pub hop_y: Spring1D,
    /// Independent damped spring X offset (normalized to sprite size) for Layer 0 celestial orb.
    pub celestial_x: Spring1D,
    /// Independent damped spring Y offset (normalized to sprite size) for Layer 0 celestial orb.
    pub celestial_y: Spring1D,
    /// Spring used for snappy click-triggered melt recovery (`1.0 -> 0.0`).
    pub melt_spring: Spring1D,
    /// Smoothed horizontal look direction in `[-1.0, 1.0]` driving gaze parallax & shoulder flip.
    pub facing_x: f32,
    facing_sign: f32,
    pub gaze: egui::Vec2,
    pub dizzy_angle: f32,
    pub glitch_phase: f32,
}

impl Default for MascotMotion {
    fn default() -> Self {
        Self::new_settled()
    }
}

impl MascotMotion {
    /// Creates a fully settled motion state with zero velocity and neutral gaze.
    pub fn new_settled() -> Self {
        Self {
            squash_x: Spring1D::new(1.0, FAST_SPATIAL),
            squash_y: Spring1D::new(1.0, FAST_SPATIAL),
            hop_y: Spring1D::new(0.0, FAST_SPATIAL),
            celestial_x: Spring1D::new(-CELESTIAL_SHOULDER_X, CELESTIAL_SPRING),
            celestial_y: Spring1D::new(CELESTIAL_SHOULDER_Y, CELESTIAL_SPRING),
            melt_spring: Spring1D::new(0.0, MELT_RECOVERY_SPRING),
            facing_x: 1.0,
            facing_sign: 1.0,
            gaze: egui::Vec2::ZERO,
            dizzy_angle: 0.0,
            glitch_phase: 0.0,
        }
    }

    /// Triggers a squash-and-stretch velocity impulse (wider X, shorter Y, rebounding)
    /// plus soft inertial vertical lag on the floating celestial orb.
    pub fn impulse_bounce(&mut self, strength: f32) {
        if !strength.is_finite() {
            return;
        }
        let s = strength.clamp(0.0, 3.0);
        self.squash_x.set_target(1.0);
        self.squash_y.set_target(1.0);
        self.squash_x.velocity += 2.6 * s;
        self.squash_y.velocity -= 2.6 * s;
        self.celestial_y.velocity += 0.95 * s;
    }

    /// Triggers an upward hop velocity impulse (negative Y in egui screen coords)
    /// with opposite inertial lag on the Layer 0 celestial orb.
    pub fn impulse_hop(&mut self, strength: f32) {
        if !strength.is_finite() {
            return;
        }
        let s = strength.clamp(0.0, 3.0);
        self.hop_y.set_target(0.0);
        self.squash_x.set_target(1.0);
        self.squash_y.set_target(1.0);
        self.hop_y.velocity -= 170.0 * s;
        self.squash_x.velocity -= 1.15 * s;
        self.squash_y.velocity += 1.35 * s;
        // Orb trails downward briefly as cloud launches upward, then springs back.
        self.celestial_y.velocity += 1.35 * s;
    }

    /// Imparts lateral inertial lag on the celestial orb when the cloud hops horizontally.
    pub fn impulse_lateral_lag(&mut self, delta_x_sign: f32) {
        if !delta_x_sign.is_finite() {
            return;
        }
        let s = delta_x_sign.clamp(-1.0, 1.0);
        self.celestial_x.velocity -= s * 1.4;
        self.celestial_y.velocity += 0.8;
    }

    /// Updates horizontal gaze direction (`facing_x`) and flips the Layer 0 celestial orb
    /// target smoothly to the opposite upper shoulder when `facing_x` changes sign.
    pub fn set_facing_x(&mut self, x: f32) {
        if !x.is_finite() {
            return;
        }
        self.facing_x = x.clamp(-1.0, 1.0);
        if self.facing_x > FACING_SIGN_DEADZONE {
            self.facing_sign = 1.0;
        } else if self.facing_x < -FACING_SIGN_DEADZONE {
            self.facing_sign = -1.0;
        }
        // Orb glides to the opposite shoulder relative to gaze direction.
        self.celestial_x
            .set_target(-self.facing_sign * CELESTIAL_SHOULDER_X);
        self.celestial_y.set_target(CELESTIAL_SHOULDER_Y);
    }

    /// Starts a snappy spring recovery of `melt_spring` from `current_melt` back to `0.0`.
    pub fn start_melt_recovery(&mut self, current_melt: f32) {
        let start = if current_melt.is_finite() {
            current_melt.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.melt_spring.value = start;
        self.melt_spring.target = 0.0;
        self.melt_spring.velocity = -3.4 * start.max(0.25);
        self.impulse_bounce(1.25);
        self.impulse_hop(0.70);
    }

    /// Advances all damped springs and gaze tracking using `Spring1D::step_waking`.
    ///
    /// Returns `true` ONLY while at least one spring, gaze, or dizzy spin is actively moving;
    /// returns `false` once settled so perched idle GPU stays at 0%.
    pub fn step_springs(
        &mut self,
        dt: f32,
        speed: f32,
        pointer_offset: Option<egui::Vec2>,
        dizzy_active: bool,
    ) -> bool {
        let dt = sanitize_dt(dt);
        let speed = if speed.is_finite() {
            speed.clamp(0.4, 2.0)
        } else {
            1.0
        };
        let eff_dt = dt * speed;

        self.squash_x.set_target(1.0);
        self.squash_y.set_target(1.0);
        self.hop_y.set_target(0.0);
        self.celestial_y.set_target(CELESTIAL_SHOULDER_Y);

        let target_gaze = match pointer_offset {
            Some(off) if off.is_finite() => {
                let g = egui::vec2(off.x.clamp(-1.0, 1.0), off.y.clamp(-1.0, 1.0));
                if g.x.abs() > FACING_SIGN_DEADZONE {
                    self.set_facing_x(g.x);
                }
                g
            }
            _ => egui::Vec2::ZERO,
        };

        let sx = self.squash_x.step_waking(eff_dt, WAKE_DT_CAP_SECS);
        let sy = self.squash_y.step_waking(eff_dt, WAKE_DT_CAP_SECS);
        let hy = self.hop_y.step_waking(eff_dt, WAKE_DT_CAP_SECS);
        let cx = self.celestial_x.step_waking(eff_dt, WAKE_DT_CAP_SECS);
        let cy = self.celestial_y.step_waking(eff_dt, WAKE_DT_CAP_SECS);

        if !self.gaze.is_finite() {
            self.gaze = egui::Vec2::ZERO;
        }
        let gaze_delta = target_gaze - self.gaze;
        let gaze_active = if gaze_delta.length() >= GAZE_SETTLE_EPS {
            if eff_dt > 0.0 {
                let alpha = 1.0 - (-eff_dt * GAZE_SMOOTH_RATE).exp();
                self.gaze += gaze_delta * alpha;
                if (target_gaze - self.gaze).length() < GAZE_SETTLE_EPS {
                    self.gaze = target_gaze;
                    false
                } else {
                    true
                }
            } else {
                true
            }
        } else {
            self.gaze = target_gaze;
            false
        };

        if dizzy_active {
            self.dizzy_angle = (self.dizzy_angle + eff_dt * DIZZY_OMEGA).rem_euclid(TAU);
        }

        sx || sy || hy || cx || cy || gaze_active || dizzy_active
    }

    /// Evaluates the startup hop from an 88px center-screen spawn along an eased parabolic arc into the perch.
    pub fn eval_intro_pose(
        progress: f32,
        screen_center: egui::Pos2,
        dock_center: egui::Pos2,
        dock_size: f32,
    ) -> (egui::Pos2, f32) {
        let t = if progress.is_finite() {
            progress.clamp(0.0, 1.0)
        } else {
            1.0
        };
        let eased = eval_cubic_bezier(0.22, 1.0, 0.36, 1.0, t);
        let arc_lift = if t <= 0.0 || t >= 1.0 {
            0.0
        } else {
            (PI * t).sin() * (screen_center.distance(dock_center) * 0.22).clamp(24.0, 110.0)
        };
        let pos = egui::pos2(
            screen_center.x + (dock_center.x - screen_center.x) * eased,
            screen_center.y + (dock_center.y - screen_center.y) * eased - arc_lift,
        );
        let target_size = if dock_size.is_finite() {
            dock_size.max(0.0)
        } else {
            INTRO_START_SIZE
        };
        let size = INTRO_START_SIZE + (target_size - INTRO_START_SIZE) * eased;
        (pos, size)
    }

    /// Evaluates a smooth parabolic hop arc between two screen anchors.
    pub fn eval_hop_arc(progress: f32, from: egui::Pos2, to: egui::Pos2) -> egui::Pos2 {
        let t = if progress.is_finite() {
            progress.clamp(0.0, 1.0)
        } else {
            1.0
        };
        let eased = eval_cubic_bezier(0.22, 1.0, 0.36, 1.0, t);
        let dist = from.distance(to);
        let arc_lift = if t <= 0.0 || t >= 1.0 {
            0.0
        } else {
            (PI * t).sin() * (dist * 0.24).clamp(18.0, 96.0)
        };
        egui::pos2(
            from.x + (to.x - from.x) * eased,
            from.y + (to.y - from.y) * eased - arc_lift,
        )
    }
}

#[inline]
fn sanitize_dt(dt: f32) -> f32 {
    if dt.is_finite() {
        dt.clamp(0.0, MAX_DT_SECS)
    } else {
        0.0
    }
}
