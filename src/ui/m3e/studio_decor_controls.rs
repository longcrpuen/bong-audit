//! Studio surface and decor settings shared by full Settings and Quick Studio.

use bong::config::{AppLanguage, BlockDecorMode, M3eConfig, PlayerSurfaceBgMode};
use egui::{
    CornerRadius, CursorIcon, Frame, Margin, Painter, Rect, Response, RichText, Sense, Shape,
    Stroke, Ui, WidgetInfo, WidgetType, pos2, vec2,
};

use crate::ui::color::{mix_rgb, unorm_tint};
use crate::ui::i18n::tr;
use crate::ui::m3e::art_geometry::rounded_rect;
use crate::ui::m3e::color::M3ePalette;
use crate::ui::m3e::controls::{
    DynamicButtonGroupState, ExpressiveSwitchState, m3e_connected_button_group,
    m3e_expressive_switch, m3e_state_layer_alpha,
};
use crate::ui::m3e::decor_system::{bg_mode_short_label, reroll_block_decor};
use crate::ui::m3e::motion::{FAST_SPATIAL, Spring1D};
use crate::ui::m3e::shell::{font_medium, font_semibold};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StudioDecorOutput {
    pub config_changed: bool,
    pub needs_repaint: bool,
}

pub fn trigger_m3e_randomize(cfg: &mut M3eConfig) {
    cfg.backdrop_seed = cfg.backdrop_seed.wrapping_add(1);
    if cfg.sync_decor_random {
        trigger_block_decor_randomize(cfg);
    }
}

pub fn trigger_block_decor_randomize(cfg: &mut M3eConfig) {
    // The older reroll skips zero on overflow. Studio uses wrapping seed semantics.
    if cfg.block_decor_seed == u64::MAX {
        cfg.block_decor_seed = 0;
    } else {
        reroll_block_decor(cfg);
    }
}

pub fn reset_m3e_random_seeds(cfg: &mut M3eConfig) {
    cfg.backdrop_seed = 0;
    cfg.block_decor_seed = 0;
}

fn section_label(ui: &mut Ui, palette: &M3ePalette, text: &str) {
    ui.label(
        RichText::new(text)
            .font(font_medium(ui.ctx(), 11.5))
            .color(palette.on_surface_variant),
    );
}

fn studio_connected_group<T: Copy + PartialEq>(
    ui: &mut Ui,
    id_salt: &str,
    options: &[(T, &str)],
    current: T,
    palette: &M3ePalette,
    motion: bong::config::M3eMotionPreset,
    out: &mut StudioDecorOutput,
) -> Option<T> {
    let id = ui.id().with(id_salt);
    let mut state = ui
        .data_mut(|data| data.remove_temp::<DynamicButtonGroupState>(id))
        .unwrap_or_default();
    let (picked, needs_repaint) = m3e_connected_button_group(
        ui, id_salt, options, current, 32.0, palette, motion, &mut state,
    );
    ui.data_mut(|data| data.insert_temp(id, state));
    out.config_changed |= picked.is_some();
    out.needs_repaint |= needs_repaint || picked.is_some();
    picked
}

pub(super) fn studio_decor_title(lang: AppLanguage) -> &'static str {
    tr(lang, "Nền & Họa tiết khối", "Surfaces & Block Decor")
}

pub fn render_studio_decor_controls(
    ui: &mut Ui,
    config: &mut M3eConfig,
    palette: &M3ePalette,
    lang: AppLanguage,
    framed: bool,
) -> StudioDecorOutput {
    let mut out = StudioDecorOutput::default();

    let frame = if framed {
        Frame::new()
            .fill(palette.surface_container)
            .corner_radius(CornerRadius::same(18))
            .stroke(Stroke::NONE)
            .inner_margin(Margin::same(12))
    } else {
        Frame::NONE
    };
    frame
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if framed {
                ui.spacing_mut().item_spacing.y = 8.0;
                ui.label(
                    RichText::new(studio_decor_title(lang))
                        .font(font_semibold(ui.ctx(), 13.0))
                        .color(palette.on_surface),
                );
            }

            // 1) Focus View Background
            section_label(
                ui,
                palette,
                tr(lang, "Nền Focus View", "Focus View Background"),
            );
            let bg_opts = [
                (
                    PlayerSurfaceBgMode::AppBackdrop,
                    tr(lang, "Họa tiết", "Backdrop"),
                ),
                (
                    PlayerSurfaceBgMode::AlbumArtTonal,
                    bg_mode_short_label(lang, PlayerSurfaceBgMode::AlbumArtTonal),
                ),
                (
                    PlayerSurfaceBgMode::Theme,
                    bg_mode_short_label(lang, PlayerSurfaceBgMode::Theme),
                ),
            ];
            if let Some(chosen) = studio_connected_group(
                ui,
                "wave_ui2c3_focus_bg",
                &bg_opts,
                config.focus_bg_mode,
                palette,
                config.motion_preset,
                &mut out,
            ) {
                config.focus_bg_mode = chosen;
            }

            // 2) Mini Player Background
            section_label(
                ui,
                palette,
                tr(lang, "Nền Mini Player", "Mini Player Background"),
            );
            if let Some(chosen) = studio_connected_group(
                ui,
                "wave_ui2c3_mini_bg",
                &bg_opts,
                config.mini_player_bg_mode,
                palette,
                config.motion_preset,
                &mut out,
            ) {
                config.mini_player_bg_mode = chosen;
            }

            // Listening Stats Decor
            section_label(
                ui,
                palette,
                tr(lang, "Họa tiết Thống kê", "Listening Stats Decor"),
            );
            let decor_opts = [
                (BlockDecorMode::Default, tr(lang, "Mặc định", "Default")),
                (BlockDecorMode::Random, tr(lang, "Ngẫu nhiên", "Random")),
            ];
            if let Some(chosen) = studio_connected_group(
                ui,
                "wave_ui2c3_decor_mode",
                &decor_opts,
                config.block_decor_mode,
                palette,
                config.motion_preset,
                &mut out,
            ) {
                config.block_decor_mode = chosen;
            }

            let randomizer = render_morphing_randomizer_control(ui, config, palette, lang);
            out.config_changed |= randomizer.config_changed;
            out.needs_repaint |= randomizer.needs_repaint;
        });

    out
}

const RANDOMIZER_HEIGHT: f32 = 40.0;

pub fn render_morphing_randomizer_control(
    ui: &mut Ui,
    cfg: &mut M3eConfig,
    palette: &M3ePalette,
    lang: AppLanguage,
) -> StudioDecorOutput {
    let mut out = StudioDecorOutput::default();
    let id = ui.id().with("studio_randomizer");
    let (mut sync_morph, mut toggle) = ui
        .data(|data| data.get_temp::<(Spring1D, ExpressiveSwitchState)>(id))
        .unwrap_or_else(|| {
            (
                Spring1D::new(f32::from(cfg.sync_decor_random), FAST_SPATIAL),
                ExpressiveSwitchState::default(),
            )
        });

    ui.horizontal(|ui| {
        let label = tr(lang, "Đồng bộ ngẫu nhiên", "Sync Random");
        let (response, repaint) = m3e_expressive_switch(
            ui,
            cfg.sync_decor_random,
            palette,
            cfg.motion_preset,
            &mut toggle,
        );
        response.widget_info(|| {
            WidgetInfo::selected(WidgetType::Checkbox, true, cfg.sync_decor_random, label)
        });
        if response.clicked() {
            cfg.sync_decor_random = !cfg.sync_decor_random;
            out.config_changed = true;
        }
        out.needs_repaint |= repaint;
        section_label(ui, palette, label);

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let enabled = cfg.backdrop_seed != 0 || cfg.block_decor_seed != 0;
            let label = tr(lang, "Đặt lại", "Reset");
            let text = ui.painter().layout_no_wrap(
                label.to_owned(),
                font_medium(ui.ctx(), 11.5),
                palette.on_surface_variant,
            );
            let (rect, mut response) = ui.allocate_exact_size(
                vec2(text.size().x + 16.0, 28.0),
                if enabled {
                    Sense::click()
                } else {
                    Sense::empty()
                },
            );
            if enabled {
                response = response.on_hover_cursor(CursorIcon::PointingHand);
            }
            response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, label));
            let opacity = if enabled { 1.0 } else { 0.5 };
            ui.painter().rect_filled(
                rect,
                14.0,
                unorm_tint(
                    mix_rgb(
                        palette.surface_container_high,
                        palette.on_surface,
                        m3e_state_layer_alpha(&response),
                    ),
                    opacity,
                ),
            );
            ui.painter().galley_with_override_text_color(
                rect.center() - text.size() * 0.5,
                text,
                unorm_tint(palette.on_surface_variant, opacity),
            );
            if enabled && response.clicked() {
                reset_m3e_random_seeds(cfg);
                out.config_changed = true;
            }
        });
    });

    sync_morph.set_target(f32::from(cfg.sync_decor_random));
    out.needs_repaint |= sync_morph.step(super::motion::frame_animation_dt(ui.ctx()));
    ui.data_mut(|data| data.insert_temp(id, (sync_morph, toggle)));
    let t = sync_morph.value.clamp(0.0, 1.0);
    let (bar, _) = ui.allocate_exact_size(
        vec2(ui.available_width(), RANDOMIZER_HEIGHT),
        Sense::empty(),
    );
    let half_gap = 1.0 - t;
    let split = [
        Rect::from_min_max(bar.min, pos2(bar.center().x - half_gap, bar.bottom())),
        Rect::from_min_max(pos2(bar.center().x + half_gap, bar.top()), bar.max),
    ];
    let labels = [
        tr(lang, "Random Nền", "Randomize Backdrop"),
        tr(lang, "Random Decor", "Randomize Decor"),
    ];
    let all_label = tr(
        lang,
        "Random Tất Cả (Nền + Decor)",
        "Randomize All (Backdrop + Decor)",
    );

    let mut hover = [0.0; 2];
    if cfg.sync_decor_random {
        let response = randomizer_button(ui, bar, id.with("all"), all_label);
        hover.fill(m3e_state_layer_alpha(&response));
        if response.clicked() {
            trigger_m3e_randomize(cfg);
            out.config_changed = true;
        }
    } else {
        for (index, (rect, label)) in split.into_iter().zip(labels).enumerate() {
            let response = randomizer_button(ui, rect, id.with(index), label);
            hover[index] = m3e_state_layer_alpha(&response);
            if response.clicked() {
                if index == 0 {
                    trigger_m3e_randomize(cfg);
                } else {
                    trigger_block_decor_randomize(cfg);
                }
                out.config_changed = true;
            }
        }
    }

    if ui.is_rect_visible(bar) {
        let fill = mix_rgb(palette.secondary_container, palette.primary_container, t);
        let ink = mix_rgb(
            palette.on_secondary_container,
            palette.on_primary_container,
            t,
        );
        let pill = bar.height() * 0.5;
        let painter = ui.painter();
        if t >= 1.0 {
            painter.rect_filled(bar, pill, mix_rgb(fill, ink, hover[0].max(hover[1])));
        } else {
            let inner = 4.0 * (1.0 - t);
            for (rect, radii, alpha) in [
                (split[0], [pill, inner, inner, pill], hover[0]),
                (split[1], [inner, pill, pill, inner], hover[1]),
            ] {
                painter.add(Shape::convex_polygon(
                    rounded_rect(rect, radii),
                    mix_rgb(fill, ink, alpha),
                    Stroke::NONE,
                ));
            }
        }

        // Fade out the split labels before fading in the centered label to avoid overlap.
        if t < 0.5 {
            for (rect, label) in split.into_iter().zip(labels) {
                paint_randomizer_label(ui, painter, rect, label, unorm_tint(ink, 1.0 - 2.0 * t));
            }
        } else if t > 0.5 {
            paint_randomizer_label(ui, painter, bar, all_label, unorm_tint(ink, 2.0 * t - 1.0));
        }
    }
    out.needs_repaint |= out.config_changed;
    out
}

fn randomizer_button(ui: &Ui, rect: Rect, id: egui::Id, label: &str) -> Response {
    let response = ui
        .interact(rect, id, Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
    response
}

fn paint_randomizer_label(ui: &Ui, painter: &Painter, rect: Rect, label: &str, ink: egui::Color32) {
    let text = painter.layout(
        label.to_owned(),
        font_medium(ui.ctx(), 12.0),
        ink,
        (rect.width() - 12.0).max(1.0),
    );
    painter.galley(rect.center() - text.size() * 0.5, text, ink);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::fonts::configure_vietnamese_fonts;
    use crate::ui::m3e::color::generate_palette;
    use bong::config::{DEFAULT_M3E_SEED, M3eColorScheme, M3eContrast};
    use egui::{Event, PointerButton, Pos2};

    #[test]
    fn studio_selectors_fit_single_line_labels_and_use_primary_pills() {
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let palette = generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let mut config = M3eConfig::default();
        for lang in [AppLanguage::En, AppLanguage::Vi] {
            let frame = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(296.0, 520.0))),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let out = render_studio_decor_controls(ui, &mut config, &palette, lang, true);
                        assert!(!out.needs_repaint);
                    });
                },
            );
            let primary_pills = frame.shapes.iter().filter(|entry| matches!(&entry.shape,
                Shape::Rect(rect) if rect.fill == palette.primary && rect.rect.height() == 32.0
            )).count();
            assert_eq!(primary_pills, 3);
            for label in [
                tr(lang, "Họa tiết", "Backdrop"),
                bg_mode_short_label(lang, PlayerSurfaceBgMode::AlbumArtTonal),
                bg_mode_short_label(lang, PlayerSurfaceBgMode::Theme),
                tr(lang, "Mặc định", "Default"),
                tr(lang, "Ngẫu nhiên", "Random"),
            ] {
                assert!(
                    frame.shapes.iter().any(|entry| matches!(&entry.shape,
                        Shape::Text(text) if text.galley.text() == label && !text.galley.elided
                    )),
                    "{lang:?}: {label}"
                );
            }
        }
    }
    #[test]
    fn shared_randomize_respects_sync_and_wraps_seeds() {
        let mut cfg = M3eConfig {
            backdrop_seed: u64::MAX,
            block_decor_seed: u64::MAX,
            ..M3eConfig::default()
        };
        trigger_m3e_randomize(&mut cfg);
        assert_eq!(cfg.backdrop_seed, 0);
        assert_eq!(cfg.block_decor_seed, u64::MAX);
        assert_eq!(cfg.block_decor_mode, BlockDecorMode::Default);

        cfg.sync_decor_random = true;
        trigger_m3e_randomize(&mut cfg);
        assert_eq!(cfg.backdrop_seed, 1);
        assert_eq!(cfg.block_decor_seed, 0);
        assert_eq!(cfg.block_decor_mode, BlockDecorMode::Default);

        trigger_block_decor_randomize(&mut cfg);
        assert_eq!((cfg.backdrop_seed, cfg.block_decor_seed), (1, 1));
        assert_eq!(cfg.block_decor_mode, BlockDecorMode::Default);

        cfg.block_decor_mode = BlockDecorMode::Random;
        trigger_block_decor_randomize(&mut cfg);
        assert_eq!(cfg.block_decor_mode, BlockDecorMode::Random);
        for synced in [false, true] {
            cfg.sync_decor_random = synced;
            trigger_m3e_randomize(&mut cfg);
            assert_eq!(cfg.block_decor_mode, BlockDecorMode::Random);
        }
        reset_m3e_random_seeds(&mut cfg);
        assert_eq!((cfg.backdrop_seed, cfg.block_decor_seed), (0, 0));
    }

    #[test]
    fn connected_randomizer_fuses_and_splits_with_functional_actions_and_idle_settle() {
        fn center(shapes: &[egui::epaint::ClippedShape], label: &str) -> Option<Pos2> {
            shapes.iter().find_map(|entry| match &entry.shape {
                Shape::Text(text) if text.galley.text() == label => {
                    Some(text.pos + text.galley.size() * 0.5)
                }
                _ => None,
            })
        }

        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let palette = generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let mut cfg = M3eConfig::default();
        let mut time = 0.0;
        let mut render = |cfg: &mut M3eConfig, events| {
            time += 0.016;
            let mut result = StudioDecorOutput::default();
            let frame = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(264.0, 180.0))),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        result =
                            render_morphing_randomizer_control(ui, cfg, &palette, AppLanguage::En);
                    });
                },
            );
            (frame.shapes, result)
        };
        let click_events = |pos, pressed| {
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]
        };
        let (split, idle) = render(&mut cfg, Vec::new());
        assert!(!idle.needs_repaint);
        let backdrop = center(&split, "Randomize Backdrop").expect("backdrop button");
        let decor = center(&split, "Randomize Decor").expect("decor button");
        assert!(backdrop.x < decor.x);
        assert!(center(&split, "Randomize All (Backdrop + Decor)").is_none());

        for (button, expected) in [(backdrop, (1, 0)), (decor, (1, 1))] {
            render(&mut cfg, click_events(button, true));
            let (_, out) = render(&mut cfg, click_events(button, false));
            assert!(out.config_changed);
            assert_eq!((cfg.backdrop_seed, cfg.block_decor_seed), expected);
        }

        let sync = split
            .iter()
            .find_map(|entry| match &entry.shape {
                Shape::Rect(shape) if shape.rect.size() == vec2(52.0, 32.0) => {
                    Some(shape.rect.center())
                }
                _ => None,
            })
            .expect("Sync Random switch");
        render(&mut cfg, click_events(sync, true));
        let (_, changed) = render(&mut cfg, click_events(sync, false));
        assert!(cfg.sync_decor_random && changed.needs_repaint);
        let (transition, changing) = render(&mut cfg, Vec::new());
        assert!(changing.needs_repaint);
        let gap = |shapes: &[egui::epaint::ClippedShape]| {
            let bounds: Vec<_> = shapes
                .iter()
                .filter_map(|entry| match &entry.shape {
                    Shape::Path(path)
                        if (path.visual_bounding_rect().height() - RANDOMIZER_HEIGHT).abs()
                            < 0.1 =>
                    {
                        Some(path.visual_bounding_rect())
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(bounds.len(), 2);
            bounds[1].left() - bounds[0].right()
        };
        assert!((gap(&split) - 2.0).abs() < 0.05);
        assert!((0.0..2.0).contains(&gap(&transition)));

        for _ in 0..60 {
            render(&mut cfg, Vec::new());
        }
        let (merged, idle) = render(&mut cfg, Vec::new());
        assert!(!idle.needs_repaint);
        assert!(center(&merged, "Randomize Backdrop").is_none());
        assert!(center(&merged, "Randomize Decor").is_none());
        assert_eq!(merged.iter().filter(|entry| matches!(&entry.shape,
            Shape::Rect(shape) if shape.rect.height() == RANDOMIZER_HEIGHT && shape.corner_radius.nw == 20
        )).count(), 1);
        let all = center(&merged, "Randomize All (Backdrop + Decor)").expect("merged button");
        render(&mut cfg, click_events(all, true));
        assert!(render(&mut cfg, click_events(all, false)).1.config_changed);
        assert_eq!((cfg.backdrop_seed, cfg.block_decor_seed), (2, 2));

        let reset = center(&merged, "Reset").expect("reset button");
        render(&mut cfg, click_events(reset, true));
        assert!(
            render(&mut cfg, click_events(reset, false))
                .1
                .config_changed
        );
        assert_eq!((cfg.backdrop_seed, cfg.block_decor_seed), (0, 0));

        render(&mut cfg, click_events(sync, true));
        assert!(render(&mut cfg, click_events(sync, false)).1.needs_repaint);
        for _ in 0..60 {
            render(&mut cfg, Vec::new());
        }
        let (split_again, idle) = render(&mut cfg, Vec::new());
        assert!(!cfg.sync_decor_random && !idle.needs_repaint);
        assert!(center(&split_again, "Randomize Backdrop").is_some());
        assert!(center(&split_again, "Randomize Decor").is_some());
    }
}
