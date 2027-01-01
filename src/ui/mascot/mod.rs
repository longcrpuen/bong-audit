//! Living cloud mascot (`Bông Pet`) subsystem: embedded 128x128 RGBA sprite atlas,
//! 3-layer sprite renderer, 3-zone controlled melt, UV glitch/shatter & luminance matrix
//! code effects, 0% idle GPU context-aware perching, and bilingual settings panel.

pub mod effects;
pub mod forms;
pub mod motion;
pub mod renderer;
pub mod settings_panel;
pub mod sprites;
pub mod state;

pub use renderer::{MascotRenderTheme, render_mascot_overlay};
pub use settings_panel::{MascotPanelTheme, render_bong_pet_settings};
pub use state::{MascotAnchors, MascotEngine};

#[cfg(test)]
mod tests {
    use egui::{Pos2, Rect, pos2, vec2};

    use super::effects::{
        MELT_BOTTOM_DRIP_MAX_FRAC, MELT_COLS, MELT_ROWS, build_melt_mesh,
        compute_melt_vertex_offset, melt_eye_droop_px,
    };
    use super::motion::CELESTIAL_SHOULDER_X;
    use super::renderer::{MascotRenderTheme, render_mascot_overlay, resolve_anchor_pose};
    use super::sprites::{MascotSpriteId, decoded_sprite, luminance_grid};
    use super::state::{
        EyeExpression, MascotAnchorKind, MascotAnchors, MascotBaseForm, MascotEngine,
        MascotFormMode, MascotFrameContext, MascotLifecycle, MascotSlot, SwapInterval,
    };

    #[test]
    fn all_13_embedded_pngs_decode_to_128x128_rgba_with_valid_alpha_and_luminance_grids() {
        assert_eq!(MascotSpriteId::ALL.len(), 13);
        for id in MascotSpriteId::ALL {
            let sprite = decoded_sprite(id);
            assert_eq!(
                (sprite.width, sprite.height),
                (128, 128),
                "sprite {id:?} must be 128x128"
            );
            assert_eq!(
                sprite.rgba.len(),
                128 * 128 * 4,
                "sprite {id:?} must have 4 bytes per RGBA pixel"
            );
            assert!(
                sprite.has_visible_alpha(),
                "sprite {id:?} must contain non-empty alpha"
            );

            if id.is_cloud_body() {
                let g14 = luminance_grid(id, false);
                let g20 = luminance_grid(id, true);
                assert!(
                    !g14.is_empty() && g14.len() <= 14 * 10,
                    "14x10 luminance grid for {id:?} invalid len {}",
                    g14.len()
                );
                assert!(
                    !g20.is_empty() && g20.len() <= 20 * 15,
                    "20x15 luminance grid for {id:?} invalid len {}",
                    g20.len()
                );
                for cell in g14.iter().chain(g20.iter()) {
                    assert!((0.0..=1.0).contains(&cell.luma));
                    assert!((0.0..=1.0).contains(&cell.alpha));
                    assert!((0.0..=1.0).contains(&cell.uv.x));
                    assert!((0.0..=1.0).contains(&cell.uv.y));
                }
            }
        }
    }

    #[test]
    fn melt_3_zone_mesh_bounds_eye_droop_and_click_spring_recovery() {
        let w = 54.0_f32;
        let h = 54.0_f32;

        // Top Zone (v = 0.0): vertical slump within 12%..15% of cloud height.
        let top_off = compute_melt_vertex_offset(0.5, 0.0, 1.0, w, h);
        let top_sag_frac = top_off.y / h;
        assert!(
            (0.12..=0.15).contains(&top_sag_frac),
            "expected top sag in 12%..15%, got {:.4}",
            top_sag_frac
        );

        // Top Zone horizontal expansion stays volume-preserving (+8%..10% across full width).
        let left_top = compute_melt_vertex_offset(0.0, 0.0, 1.0, w, h);
        let right_top = compute_melt_vertex_offset(1.0, 0.0, 1.0, w, h);
        let width_expand_frac = (right_top.x - left_top.x) / w;
        assert!(
            (0.08..=0.105).contains(&width_expand_frac),
            "expected top horizontal expansion in 8%..10%, got {:.4}",
            width_expand_frac
        );

        // Bottom Zone (v in 0.70..=1.00): drips extend downward > 12% at drip peaks, strictly <= 20%.
        let mut max_drip_frac = 0.0_f32;
        for ix in 0..=MELT_COLS {
            let u = ix as f32 / MELT_COLS as f32;
            let off = compute_melt_vertex_offset(u, 1.0, 1.0, w, h);
            let frac = off.y / h;
            assert!(
                frac <= 0.20 + 1e-5,
                "bottom drip at u={u:.2} exceeded 20% cap: {frac:.4}"
            );
            assert!(
                frac <= MELT_BOTTOM_DRIP_MAX_FRAC + 1e-5,
                "bottom drip exceeded hard clamp: {frac:.4}"
            );
            max_drip_frac = max_drip_frac.max(frac);
        }
        assert!(
            max_drip_frac >= 0.15,
            "expected visible bottom drip peaks >= 15%, got {max_drip_frac:.4}"
        );

        // Build full 20x16 mesh and confirm exact topology.
        let rect = Rect::from_min_size(pos2(10.0, 10.0), vec2(w, h));
        let mesh = build_melt_mesh(egui::TextureId::default(), rect, 1.0, egui::Color32::WHITE);
        assert_eq!(mesh.vertices.len(), (MELT_COLS + 1) * (MELT_ROWS + 1));
        assert_eq!(mesh.indices.len(), MELT_COLS * MELT_ROWS * 6);

        // Eye droop tracks `melt_t` monotonically.
        assert_eq!(melt_eye_droop_px(0.0, h), 0.0);
        let d_half = melt_eye_droop_px(0.5, h);
        let d_full = melt_eye_droop_px(1.0, h);
        assert!(d_half > 0.0 && d_full > d_half);

        // Lifecycle: melt animates 0 -> 1 over ~0.8s, settles to 0 Hz idle at 1.0,
        // and clicking triggers snappy spring recovery back to 0.0 -> 0 Hz idle.
        let mut engine = MascotEngine::default();
        engine.set_melt_active(true);
        let mut settled_melted = false;
        for _ in 0..160 {
            if !engine.step(MascotFrameContext {
                is_playing: true,
                dt: 0.016,
                ..MascotFrameContext::default()
            }) {
                settled_melted = true;
                break;
            }
        }
        assert!(settled_melted, "melted pose must settle to 0 Hz idle");
        assert!((engine.melt_t - 1.0).abs() < 1e-4);
        assert!(!engine.needs_repaint());

        // Click snaps melt off with spring overshoot recovery.
        engine.on_clicked(10.0);
        assert!(!engine.settings.melt_active);
        assert!(engine.needs_repaint());
        let mut recovered = false;
        for _ in 0..180 {
            if !engine.step(MascotFrameContext {
                is_playing: true,
                dt: 0.016,
                ..MascotFrameContext::default()
            }) {
                recovered = true;
                break;
            }
        }
        assert!(recovered, "melt recovery must settle back to 0 Hz idle");
        assert_eq!(engine.melt_t, 0.0);
        assert!(!engine.needs_repaint());
    }

    #[test]
    fn celestial_orb_spring_flips_shoulders_with_facing_x_and_settles_to_zero_hz() {
        let mut engine = MascotEngine::default();
        engine.active_base_form = MascotBaseForm::BasicMorning;

        // Look right (`facing_x > 0`) -> celestial orb targets opposite upper-left shoulder (`-X`).
        engine.motion.set_facing_x(0.8);
        assert!(
            (engine.motion.celestial_x.target - (-CELESTIAL_SHOULDER_X)).abs() < 1e-5,
            "expected left shoulder target when facing right"
        );

        // Flip to look left (`facing_x < 0`) -> celestial orb smoothly glides to opposite upper-right (`+X`).
        engine.motion.set_facing_x(-0.8);
        assert!(
            (engine.motion.celestial_x.target - CELESTIAL_SHOULDER_X).abs() < 1e-5,
            "expected right shoulder target when facing left"
        );

        let mut settled = false;
        for _ in 0..240 {
            if !engine.step(MascotFrameContext {
                is_playing: false,
                dt: 0.016,
                ..MascotFrameContext::default()
            }) {
                settled = true;
                break;
            }
        }
        assert!(settled, "celestial orb spring must settle cleanly to 0 Hz idle");
        assert!((engine.motion.celestial_x.value - CELESTIAL_SHOULDER_X).abs() < 1e-3);
        assert!(!engine.needs_repaint());
    }

    #[test]
    fn anchor_selection_defaults_to_top_left_badge_on_vibe_and_avoids_playbar_when_queue_open() {
        let badge = Rect::from_min_size(pos2(120.0, 6.0), vec2(50.0, 44.0));
        let playbar = Rect::from_min_size(pos2(300.0, 640.0), vec2(480.0, 42.0));
        let queue_sheet = Rect::from_min_size(pos2(700.0, 56.0), vec2(380.0, 620.0));
        let vibe_card = Rect::from_min_size(pos2(80.0, 120.0), vec2(340.0, 220.0));

        // 1) Vibe tab Intro (`above_playbar == None`): defaults to `(B) Bông` badge.
        let vibe_anchors = MascotAnchors {
            top_left_badge: Some(badge),
            above_playbar: None,
            search_bar: None,
            vibe_player_card: Some(vibe_card),
            queue_sheet_exclusion: None,
            queue_open: false,
        };
        assert_eq!(
            vibe_anchors.select_anchor(MascotSlot::Auto, MascotAnchorKind::Playbar),
            MascotAnchorKind::TopLeftBadge
        );
        assert_eq!(
            vibe_anchors.select_anchor(MascotSlot::Playbar, MascotAnchorKind::Playbar),
            MascotAnchorKind::TopLeftBadge
        );

        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));
        let (pose_pos, pose_size) =
            resolve_anchor_pose(MascotAnchorKind::TopLeftBadge, &vibe_anchors, screen, 1.0);
        assert!((pose_pos.x - badge.center().x).abs() < 1.0);
        assert!((pose_size - 54.0).abs() < 1.0);

        // 2) Queue Sheet opens while perched on Playbar -> smoothly hops back to `(B) Bông` badge.
        let mut engine = MascotEngine::default();
        engine.settings.dock_slot = MascotSlot::Playbar;
        engine.active_anchor = MascotAnchorKind::Playbar;
        engine.last_perch_pos = Some(playbar.center());

        let queue_open_anchors = MascotAnchors {
            top_left_badge: Some(badge),
            above_playbar: Some(playbar),
            search_bar: None,
            vibe_player_card: None,
            queue_sheet_exclusion: Some(queue_sheet),
            queue_open: true,
        };
        assert!(!queue_open_anchors.playbar_available());
        engine.sync_anchors(&queue_open_anchors);
        assert!(matches!(
            engine.lifecycle,
            MascotLifecycle::AnchorHop {
                to_anchor: MascotAnchorKind::TopLeftBadge,
                ..
            }
        ));

        // 3) Playbar intersecting Queue Sheet rect is also excluded even if `queue_open == false` (closing anim).
        let intersecting_anchors = MascotAnchors {
            top_left_badge: Some(badge),
            above_playbar: Some(playbar),
            search_bar: None,
            vibe_player_card: None,
            queue_sheet_exclusion: Some(queue_sheet),
            queue_open: false,
        };
        assert!(intersecting_anchors.playbar_intersects_queue());
        assert!(!intersecting_anchors.playbar_available());
    }

    #[test]
    fn settled_perched_state_requests_zero_extra_repaints_playing_or_paused() {
        let mut engine = MascotEngine::default();
        assert_eq!(engine.lifecycle, MascotLifecycle::Perched);
        assert!(!engine.needs_repaint());

        // Even while playing music, once perched and settled, mascot requests 0 Hz extra repaint.
        let repaint = engine.step(MascotFrameContext {
            is_playing: true,
            dt: 0.016,
            ..MascotFrameContext::default()
        });
        assert!(!repaint, "settled perched mascot must request 0 Hz while playing");
        assert!(!engine.needs_repaint());

        // Intro hop runs actively, then settles back to 0 Hz idle.
        engine.trigger_intro();
        assert!(matches!(engine.lifecycle, MascotLifecycle::IntroHop { .. }));
        let mut settled = false;
        for _ in 0..220 {
            if !engine.step(MascotFrameContext {
                is_playing: true,
                dt: 0.016,
                ..MascotFrameContext::default()
            }) {
                settled = true;
                break;
            }
        }
        assert!(settled, "engine must settle to 0 Hz after IntroHop completes");
        assert_eq!(engine.lifecycle, MascotLifecycle::Perched);
        assert!(!engine.needs_repaint());

        // Rapid clicks -> Dizzy, then settles back to 0 Hz idle.
        engine.on_clicked(10.0);
        engine.on_clicked(10.2);
        engine.on_clicked(10.4);
        engine.on_clicked(10.6);
        assert!(matches!(engine.eye_expression, EyeExpression::Dizzy { .. }));
        let mut settled_after_dizzy = false;
        for _ in 0..260 {
            if !engine.step(MascotFrameContext {
                is_playing: false,
                dt: 0.016,
                ..MascotFrameContext::default()
            }) {
                settled_after_dizzy = true;
                break;
            }
        }
        assert!(settled_after_dizzy);
        assert!(!engine.needs_repaint());

        // Track-counter swap & like wink still work cleanly.
        engine.settings.form_mode = MascotFormMode::PoolRandom;
        engine.settings.swap_interval = SwapInterval::Every1Track;
        engine.on_track_changed();
        assert!(matches!(engine.lifecycle, MascotLifecycle::ShatterSwap { .. }));
        engine.on_track_liked();
        assert!(matches!(engine.eye_expression, EyeExpression::Wink { .. }));
    }

    #[test]
    fn overlay_registers_tight_mascot_hit_area_with_zero_idle_repaint() {
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));
        let mut engine = MascotEngine::default();
        let anchors = MascotAnchors {
            top_left_badge: Some(Rect::from_min_size(pos2(120.0, 6.0), vec2(50.0, 44.0))),
            above_playbar: None,
            search_bar: None,
            vibe_player_card: None,
            queue_sheet_exclusion: None,
            queue_open: false,
        };
        let theme = MascotRenderTheme {
            accent: egui::Color32::from_rgb(120, 160, 255),
            is_light: false,
        };

        let mut repaint = true;
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                repaint = render_mascot_overlay(ctx, &mut engine, anchors, theme, true, false);
            },
        );
        assert!(!repaint, "settled overlay must request 0 Hz repaint");

        let visible = ctx.memory(|m| m.areas().visible_layer_ids());
        let hit0 = egui::LayerId::new(
            egui::Order::Middle,
            crate::ui::m3e::layers::mascot_hit_id(0),
        );
        assert!(visible.contains(&hit0), "TopLeftBadge hitbox (tag 0) must be registered");
    }
}
