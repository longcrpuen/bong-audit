//! Living cloud mascot (`Bông Pet`) subsystem: SDF geometry, damped motion,
//! state machine, pure `egui::Painter` form renderers, overlay, and settings panel.

pub mod forms;
pub mod motion;
pub mod renderer;
pub mod sdf;
pub mod settings_panel;
pub mod state;

pub use renderer::{MascotRenderTheme, render_mascot_overlay};
pub use settings_panel::{MascotPanelTheme, render_bong_pet_settings};
pub use state::MascotEngine;

#[cfg(test)]
mod tests {
    use egui::vec2;

    use super::renderer::{MascotRenderTheme, render_mascot_overlay};
    use super::sdf::{cloud_bounds_normalized, cloud_sdf, sample_matrix_grid};
    use super::state::{
        EyeExpression, MascotEngine, MascotForm, MascotFormMode, MascotFrameContext,
        MascotLifecycle, SwapInterval,
    };

    #[test]
    fn cloud_sdf_has_puffy_cloud_proportions_flatter_bottom_and_distinct_lobes() {
        let (min, max) = cloud_bounds_normalized();
        let w = max.x - min.x;
        let h = max.y - min.y;
        let ratio = w / h;
        assert!(
            (1.30..=1.48).contains(&ratio),
            "expected cloud width/height ratio in 1.30..=1.48, got {ratio:.4}"
        );

        // Bottom edge stays wide and flat near `max.y`, unlike a circle or diamond.
        let near_bottom_y = max.y - 0.04;
        assert!(cloud_sdf(vec2(-0.80, near_bottom_y)) <= 0.0);
        assert!(cloud_sdf(vec2(0.0, near_bottom_y)) <= 0.0);
        assert!(cloud_sdf(vec2(0.80, near_bottom_y)) <= 0.0);

        // Top corners are carved out so the crown forms distinct rounded lobes.
        let near_top_y = min.y + 0.08;
        assert!(cloud_sdf(vec2(-0.80, near_top_y)) > 0.0);
        assert!(cloud_sdf(vec2(0.80, near_top_y)) > 0.0);
        assert!(cloud_sdf(vec2(0.0, near_top_y)) <= 0.0);

        // Top has measurable lobe dips (distinct from a flat-top capsule or single ellipse).
        let mid_shoulder = cloud_sdf(vec2(0.32, min.y + 0.10));
        let crown_center = cloud_sdf(vec2(0.0, min.y + 0.10));
        assert!(
            mid_shoulder > crown_center,
            "expected crown to rise above shoulder valley ({mid_shoulder:.4} vs {crown_center:.4})"
        );
    }

    #[test]
    fn full_matrix_cells_strictly_satisfy_cloud_sdf_at_14x10_and_20x15() {
        for (cols, rows) in [(14usize, 10usize), (20usize, 15usize)] {
            let cells = sample_matrix_grid(cols, rows);
            assert!(!cells.is_empty(), "grid {cols}x{rows} must not be empty");
            let mut min_x = f32::INFINITY;
            let mut max_x = f32::NEG_INFINITY;
            let mut min_y = f32::INFINITY;
            let mut max_y = f32::NEG_INFINITY;
            for c in &cells {
                assert!(
                    cloud_sdf(c.norm_pos) <= 0.0,
                    "cell {c:?} in {cols}x{rows} lies outside cloud SDF"
                );
                min_x = min_x.min(c.norm_pos.x);
                max_x = max_x.max(c.norm_pos.x);
                min_y = min_y.min(c.norm_pos.y);
                max_y = max_y.max(c.norm_pos.y);
            }
            let span_x = max_x - min_x;
            let span_y = max_y - min_y;
            assert!(
                span_x > span_y,
                "grid {cols}x{rows} must be wider than tall ({span_x:.3} vs {span_y:.3})"
            );
            // Wide bottom corners must be filled (rules out diamond artifact).
            let max_row = cells.iter().map(|c| c.row).max().unwrap_or(0);
            let bottom_cols = cells.iter().filter(|c| c.row == max_row).count();
            assert!(
                bottom_cols >= cols / 2,
                "bottom row of {cols}x{rows} should be wide, got {bottom_cols} cells"
            );
        }
    }

    #[test]
    fn mascot_state_machine_transitions_and_zero_idle_settle() {
        // Default starts settled at 0 Hz idle.
        let mut engine = MascotEngine::default();
        assert_eq!(engine.lifecycle, MascotLifecycle::IdleResting);
        assert!(!engine.needs_repaint());

        // IntroHop -> PlayingBob when playing.
        engine.trigger_intro();
        assert!(matches!(engine.lifecycle, MascotLifecycle::IntroHop { .. }));
        for _ in 0..80 {
            engine.step(MascotFrameContext {
                is_playing: true,
                dt: 0.025,
                ..MascotFrameContext::default()
            });
        }
        assert_eq!(engine.lifecycle, MascotLifecycle::PlayingBob);

        // IntroHop -> IdleResting when paused.
        engine.trigger_intro();
        for _ in 0..80 {
            engine.step(MascotFrameContext {
                is_playing: false,
                dt: 0.025,
                ..MascotFrameContext::default()
            });
        }
        assert_eq!(engine.lifecycle, MascotLifecycle::IdleResting);

        // PlayingBob -> IdleResting settles cleanly to needs_repaint() == false.
        engine.step(MascotFrameContext {
            is_playing: true,
            dt: 0.016,
            ..MascotFrameContext::default()
        });
        assert_eq!(engine.lifecycle, MascotLifecycle::PlayingBob);
        assert!(engine.needs_repaint());

        let mut settled = false;
        for _ in 0..240 {
            if !engine.step(MascotFrameContext {
                is_playing: false,
                dt: 0.025,
                ..MascotFrameContext::default()
            }) {
                settled = true;
                break;
            }
        }
        assert!(settled, "engine must settle to 0 Hz idle when paused");
        assert!(!engine.needs_repaint());

        // PartialDecay -> ShatterSwap -> FullMatrix when decay_progress reaches 1.0.
        engine.active_form = MascotForm::PartialDecay;
        engine.lifecycle = MascotLifecycle::ProgressiveDecay;
        engine.decay_progress = 0.99;
        engine.decay_manual_override = false;
        engine.step(MascotFrameContext {
            is_playing: true,
            track_progress: 1.0,
            dt: 0.05,
            ..MascotFrameContext::default()
        });
        assert!(matches!(
            engine.lifecycle,
            MascotLifecycle::ShatterSwap {
                incoming: MascotForm::FullMatrix,
                ..
            }
        ));
        for _ in 0..40 {
            engine.step(MascotFrameContext {
                is_playing: true,
                dt: 0.025,
                ..MascotFrameContext::default()
            });
        }
        assert_eq!(engine.active_form, MascotForm::FullMatrix);

        // PartialDecay -> ShatterSwap -> FullMatrix when directly clicked.
        engine.active_form = MascotForm::PartialDecay;
        engine.lifecycle = MascotLifecycle::ProgressiveDecay;
        engine.on_clicked(20.0);
        assert!(matches!(
            engine.lifecycle,
            MascotLifecycle::ShatterSwap {
                incoming: MascotForm::FullMatrix,
                ..
            }
        ));

        // Rapid-click (>= 4 clicks within 1.5s) triggers EyeExpression::Dizzy.
        engine.on_clicked(30.0);
        engine.on_clicked(30.2);
        engine.on_clicked(30.4);
        engine.on_clicked(30.6);
        assert!(matches!(
            engine.eye_expression,
            EyeExpression::Dizzy { .. }
        ));

        // Track-counter swap for Every1Track and Every2Tracks.
        engine.settings.form_mode = MascotFormMode::PoolRandom;
        engine.settings.swap_interval = SwapInterval::Every1Track;
        engine.active_form = MascotForm::Basic;
        engine.lifecycle = MascotLifecycle::PlayingBob;
        engine.on_track_changed();
        assert!(matches!(
            engine.lifecycle,
            MascotLifecycle::ShatterSwap { .. }
        ));

        engine.active_form = MascotForm::Basic;
        engine.lifecycle = MascotLifecycle::PlayingBob;
        engine.settings.swap_interval = SwapInterval::Every2Tracks;
        engine.on_track_changed();
        assert_eq!(engine.lifecycle, MascotLifecycle::PlayingBob);
        engine.on_track_changed();
        assert!(matches!(
            engine.lifecycle,
            MascotLifecycle::ShatterSwap { .. }
        ));

        // on_track_liked triggers Wink expression (| <) and requests repaint.
        engine.eye_expression = EyeExpression::Normal;
        engine.on_track_liked();
        assert!(
            matches!(engine.eye_expression, EyeExpression::Wink { .. }),
            "expected Wink eye expression on like, got {:?}",
            engine.eye_expression
        );
        assert!(engine.needs_repaint());
    }

    #[test]
    fn disabled_mascot_stays_idle_and_honors_review_invariants() {
        let mut engine = MascotEngine::default();
        engine.set_enabled(false);
        assert!(!engine.needs_repaint());
        engine.trigger_intro();
        engine.trigger_decay_swap();
        engine.trigger_random_form();
        engine.set_decay_override(0.77);
        assert!(!engine.needs_repaint());
        assert_eq!(engine.lifecycle, MascotLifecycle::IdleResting);
        assert!((engine.settings.decay_override - 0.77).abs() < 1e-5);

        // Re-enable and verify ShatterSwap into PartialDecay honors saved decay_override.
        engine.set_enabled(true);
        engine.active_form = MascotForm::Basic;
        engine.trigger_decay_swap();
        for _ in 0..40 {
            engine.step(MascotFrameContext {
                is_playing: true,
                dt: 0.025,
                ..MascotFrameContext::default()
            });
            if engine.active_form == MascotForm::PartialDecay {
                break;
            }
        }
        assert_eq!(engine.active_form, MascotForm::PartialDecay);
        assert!((engine.decay_progress - 0.77).abs() < 1e-4);

        // Clicking mid-ShatterSwap (progress >= 0.34) commits incoming PartialDecay -> FullMatrix.
        engine.lifecycle = MascotLifecycle::ShatterSwap {
            progress: 0.55,
            outgoing: MascotForm::Basic,
            incoming: MascotForm::PartialDecay,
            dir: 1.0,
        };
        engine.on_clicked(50.0);
        assert!(matches!(
            engine.lifecycle,
            MascotLifecycle::ShatterSwap {
                outgoing: MascotForm::PartialDecay,
                incoming: MascotForm::FullMatrix,
                ..
            }
        ));
    }

    #[test]
    fn dual_slot_overlay_registers_both_mascot_hit_areas() {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024.0, 720.0));
        let mut engine = MascotEngine::default();
        engine.settings.dock_slot = super::state::MascotSlot::Both;
        let slots = crate::ui::state::MascotSlots {
            top_left_rect: Some(egui::Rect::from_min_size(
                egui::pos2(60.0, 12.0),
                egui::vec2(36.0, 36.0),
            )),
            above_player_rect: Some(egui::Rect::from_min_size(
                egui::pos2(200.0, 580.0),
                egui::vec2(400.0, 42.0),
            )),
        };
        let theme = MascotRenderTheme {
            accent: egui::Color32::from_rgb(120, 160, 255),
            is_light: false,
        };
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                let _ = render_mascot_overlay(ctx, &mut engine, slots, theme, false, false, 0.0);
            },
        );
        let visible = ctx.memory(|m| m.areas().visible_layer_ids());
        let hit0 = egui::LayerId::new(
            egui::Order::Middle,
            crate::ui::m3e::layers::mascot_hit_id(0),
        );
        let hit1 = egui::LayerId::new(
            egui::Order::Middle,
            crate::ui::m3e::layers::mascot_hit_id(1),
        );
        assert!(visible.contains(&hit0), "TopLeft hitbox must be registered");
        assert!(visible.contains(&hit1), "AbovePlaybar hitbox must be registered");
    }
}
