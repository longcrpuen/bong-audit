//! Damped harmonic motion & intro arc helpers for the living cloud mascot.
//!
//! Reuses M3E `Spring1D` and `eval_cubic_bezier` so resting state snaps cleanly
//! to rest and holds 0.0% idle CPU/GPU.

use std::f32::consts::{PI, TAU};

use crate::ui::m3e::motion::{FAST_SPATIAL, Spring1D, eval_cubic_bezier};

const MAX_DT_SECS: f32 = 0.05;
const INTRO_START_SIZE: f32 = 88.0;
const GAZE_SETTLE_EPS: f32 = 0.005;
const GAZE_SMOOTH_RATE: f32 = 10.0;
const BOB_OMEGA: f32 = 3.4;
const PATROL_OMEGA: f32 = 0.72;
const DIZZY_OMEGA: f32 = 9.5;

/// Spring-driven squash/stretch, hop, patrol, bob, gaze, and dizzy state.
#[derive(Debug, Clone)]
pub struct MascotMotion {
    pub bob_phase: f32,
    pub patrol_phase: f32,
    pub patrol_norm: f32,
    pub patrol_dir: f32,
    pub squash_x: Spring1D,
    pub squash_y: Spring1D,
    pub hop_y: Spring1D,
    pub gaze: egui::Vec2,
    pub dizzy_angle: f32,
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
            bob_phase: 0.0,
            patrol_phase: 0.0,
            patrol_norm: 0.0,
            patrol_dir: 1.0,
            squash_x: Spring1D::new(1.0, FAST_SPATIAL),
            squash_y: Spring1D::new(1.0, FAST_SPATIAL),
            hop_y: Spring1D::new(0.0, FAST_SPATIAL),
            gaze: egui::Vec2::ZERO,
            dizzy_angle: 0.0,
        }
    }

    /// Triggers a squash-and-stretch velocity impulse (wider X, shorter Y, rebounding).
    pub fn impulse_bounce(&mut self, strength: f32) {
        if !strength.is_finite() {
            return;
        }
        let s = strength.clamp(0.0, 3.0);
        self.squash_x.set_target(1.0);
        self.squash_y.set_target(1.0);
        self.squash_x.velocity += 2.6 * s;
        self.squash_y.velocity -= 2.6 * s;
    }

    /// Triggers an upward hop velocity impulse (negative Y in egui screen coords) with mild stretch.
    pub fn impulse_hop(&mut self, strength: f32) {
        if !strength.is_finite() {
            return;
        }
        let s = strength.clamp(0.0, 3.0);
        self.hop_y.set_target(0.0);
        self.squash_x.set_target(1.0);
        self.squash_y.set_target(1.0);
        self.hop_y.velocity -= 180.0 * s;
        self.squash_x.velocity -= 1.2 * s;
        self.squash_y.velocity += 1.4 * s;
    }

    /// Advances active playback bobbing, patrol, dizzy spin, springs, and gaze tracking.
    pub fn step_playing(&mut self, dt: f32, speed: f32, pointer_offset: Option<egui::Vec2>) {
        let dt = sanitize_dt(dt);
        let speed = if speed.is_finite() {
            speed.clamp(0.4, 2.0)
        } else {
            1.0
        };

        self.bob_phase = (self.bob_phase + dt * speed * BOB_OMEGA).rem_euclid(TAU);
        self.patrol_phase = (self.patrol_phase + dt * speed * PATROL_OMEGA).rem_euclid(TAU);
        self.patrol_norm = self.patrol_phase.sin();
        let patrol_cos = self.patrol_phase.cos();
        if patrol_cos.abs() > 0.001 {
            self.patrol_dir = patrol_cos.signum();
        }
        self.dizzy_angle = (self.dizzy_angle + dt * speed * DIZZY_OMEGA).rem_euclid(TAU);

        self.squash_x.set_target(1.0);
        self.squash_y.set_target(1.0);
        self.hop_y.set_target(0.0);
        let _ = self.squash_x.step(dt);
        let _ = self.squash_y.step(dt);
        let _ = self.hop_y.step(dt);

        let target_gaze = match pointer_offset {
            Some(off) if off.is_finite() => {
                egui::vec2(off.x.clamp(-1.0, 1.0), off.y.clamp(-1.0, 1.0))
            }
            _ => egui::vec2(self.patrol_dir * 0.25, self.bob_phase.sin() * 0.08),
        };
        if !self.gaze.is_finite() {
            self.gaze = egui::Vec2::ZERO;
        }
        let alpha = 1.0 - (-dt * GAZE_SMOOTH_RATE).exp();
        self.gaze += (target_gaze - self.gaze) * alpha;
    }

    /// Relaxes springs and gaze back to rest. Returns `true` while still settling, `false` at 0 Hz idle.
    pub fn step_resting(&mut self, dt: f32) -> bool {
        let dt = sanitize_dt(dt);
        self.squash_x.set_target(1.0);
        self.squash_y.set_target(1.0);
        self.hop_y.set_target(0.0);

        let sx = self.squash_x.step(dt);
        let sy = self.squash_y.step(dt);
        let hy = self.hop_y.step(dt);

        let gaze_active = if self.gaze.is_finite() && self.gaze.length() >= GAZE_SETTLE_EPS {
            if dt > 0.0 {
                let alpha = 1.0 - (-dt * GAZE_SMOOTH_RATE).exp();
                self.gaze *= 1.0 - alpha;
                if self.gaze.length() < GAZE_SETTLE_EPS {
                    self.gaze = egui::Vec2::ZERO;
                    false
                } else {
                    true
                }
            } else {
                true
            }
        } else {
            self.gaze = egui::Vec2::ZERO;
            false
        };

        sx || sy || hy || gaze_active
    }

    /// Evaluates the startup hop from an 88px center-screen spawn along an eased parabolic arc into the dock.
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
}

#[inline]
fn sanitize_dt(dt: f32) -> f32 {
    if dt.is_finite() {
        dt.clamp(0.0, MAX_DT_SECS)
    } else {
        0.0
    }
}
