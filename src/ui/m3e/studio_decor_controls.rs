//! Self-contained Studio controls for Wave UI-2c.3 (`Focus`/`Mini` 3-mode backgrounds,
//! Listening Stats decor, shared shape reroll, and `ClockFontPreference`).
//!
//! Designed for zero-conflict 1-line mounting inside `settings.rs` (`studio_panel.rs`) after merge,
//! and mounted live inside the Focus View background pill right-click popover.

use bong::config::{
    AppLanguage, BlockDecorMode, ClockFontPreference, M3eConfig, PlayerSurfaceBgMode,
};
use egui::{
    CornerRadius, CursorIcon, Frame, Margin, RichText, Sense, Stroke, Ui,
    vec2,
};

use crate::ui::color::mix_rgb;
use crate::ui::i18n::tr;
use crate::ui::m3e::color::M3ePalette;
use crate::ui::m3e::controls::{
    DynamicButtonGroupState, m3e_connected_button_group, m3e_state_layer_alpha,
};
use crate::ui::m3e::decor_system::{bg_mode_short_label, reroll_block_decor};
use crate::ui::m3e::shell::{font_medium, font_semibold};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WaveUi2c3ControlsOutput {
    pub config_changed: bool,
    pub needs_repaint: bool,
}

fn clock_font_label(lang: AppLanguage, pref: ClockFontPreference) -> &'static str {
    match pref {
        ClockFontPreference::Rounded => tr(lang, "Bo tròn", "Rounded"),
        ClockFontPreference::Condensed => tr(lang, "Thu gọn", "Condensed"),
        ClockFontPreference::Editorial => tr(lang, "Tạp chí", "Editorial"),
        ClockFontPreference::Geometric => tr(lang, "Hình học", "Geometric"),
    }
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
    out: &mut WaveUi2c3ControlsOutput,
) -> Option<T> {
    let id = ui.id().with(id_salt);
    let mut state = ui.data_mut(|data| data.remove_temp::<DynamicButtonGroupState>(id)).unwrap_or_default();
    let (picked, needs_repaint) =
        m3e_connected_button_group(ui, id_salt, options, current, 32.0, palette, motion, &mut state);
    ui.data_mut(|data| data.insert_temp(id, state));
    out.config_changed |= picked.is_some();
    out.needs_repaint |= needs_repaint || picked.is_some();
    picked
}

/// Renders the Wave UI-2c.3 controls group:
/// 1. Focus View Background (`Backdrop` / `Album Art` / `Theme`)
/// 2. Mini Player Background (`Backdrop` / `Album Art` / `Theme`)
/// 3. Listening Stats Decor (`Default` / `Random`) + **"Randomize Shapes & Positions"** button
/// 4. Clock Font Preference (`Rounded` / `Condensed` / `Editorial` / `Geometric`)
pub fn render_wave_ui2c3_controls(
    ui: &mut Ui,
    config: &mut M3eConfig,
    palette: &M3ePalette,
    lang: AppLanguage,
) -> WaveUi2c3ControlsOutput {
    let mut out = WaveUi2c3ControlsOutput::default();

    Frame::new()
        .fill(palette.surface_container)
        .corner_radius(CornerRadius::same(18))
        .stroke(Stroke::NONE)
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 8.0;

            ui.label(
                RichText::new(tr(
                    lang,
                    "Nền & Họa tiết khối",
                    "Surfaces & Block Decor",
                ))
                .font(font_semibold(ui.ctx(), 13.0))
                .color(palette.on_surface),
            );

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

            // 3) Listening Stats Decor + instant reroll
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

            let btn_w = ui.available_width();
            let (btn_rect, btn_resp) =
                ui.allocate_exact_size(vec2(btn_w, 34.0), Sense::click());
            let btn_resp = btn_resp.on_hover_cursor(CursorIcon::PointingHand);
            ui.painter().rect_filled(
                btn_rect,
                CornerRadius::same(17),
                mix_rgb(
                    palette.primary_container,
                    palette.on_primary_container,
                    m3e_state_layer_alpha(&btn_resp),
                ),
            );
            let btn_text = tr(
                lang,
                "Đổi hình & vị trí",
                "Randomize Shapes & Positions",
            );
            let galley = ui.painter().layout_no_wrap(
                btn_text.to_owned(),
                font_medium(ui.ctx(), 12.0),
                palette.on_primary_container,
            );
            ui.painter().galley(
                btn_rect.center() - galley.size() * 0.5,
                galley,
                palette.on_primary_container,
            );
            if btn_resp.clicked() {
                reroll_block_decor(config);
                out.config_changed = true;
                out.needs_repaint = true;
            }

            // 4) Clock Font Preference (2x2 pill grid matching Font Pairing)
            section_label(
                ui,
                palette,
                tr(lang, "Phông chữ đồng hồ", "Clock Font Preference"),
            );
            let gap = 6.0_f32;
            let chip_w = ((ui.available_width() - gap) * 0.5).max(0.0);
            let chip_h = 32.0_f32;
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.y = gap;
                for row in 0..2 {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        for col in 0..2 {
                            if let Some(&pref) = ClockFontPreference::ALL.get(row * 2 + col) {
                                let selected = config.clock_font_preference == pref;
                                let label = clock_font_label(lang, pref);
                                let (rect, resp) =
                                    ui.allocate_exact_size(vec2(chip_w, chip_h), Sense::click());
                                let resp = ui
                                    .interact(
                                        rect,
                                        ui.id().with(("wave_ui2c3_clock_font", row * 2 + col)),
                                        Sense::click(),
                                    )
                                    .union(resp)
                                    .on_hover_cursor(CursorIcon::PointingHand);
                                let (bg, fg) = if selected {
                                    (palette.primary, palette.on_primary)
                                } else {
                                    (
                                        palette.surface_container_high,
                                        if resp.hovered() {
                                            palette.on_surface
                                        } else {
                                            palette.on_surface_variant
                                        },
                                    )
                                };
                                let rounding = CornerRadius::same(16);
                                ui.painter().rect_filled(
                                    rect,
                                    rounding,
                                    mix_rgb(bg, fg, m3e_state_layer_alpha(&resp)),
                                );
                                let galley = ui.painter().layout_no_wrap(
                                    label.to_owned(),
                                    font_medium(ui.ctx(), 12.0),
                                    fg,
                                );
                                ui.painter().galley(
                                    rect.center() - galley.size() * 0.5,
                                    galley,
                                    fg,
                                );
                                if resp.clicked() && !selected {
                                    config.clock_font_preference = pref;
                                    out.config_changed = true;
                                    out.needs_repaint = true;
                                }
                            }
                        }
                    });
                }
            });
        });

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::fonts::configure_vietnamese_fonts;
    use crate::ui::m3e::color::generate_palette;
    use bong::config::{DEFAULT_M3E_SEED, M3eColorScheme, M3eContrast};
    use egui::{Event, PointerButton, Pos2, Rect, Shape};

    fn collect_texts(out: &egui::FullOutput) -> Vec<String> {
        fn walk(s: &Shape, acc: &mut Vec<String>) {
            match s {
                Shape::Text(t) => acc.push(t.galley.job.text.clone()),
                Shape::Vec(v) => v.iter().for_each(|x| walk(x, acc)),
                _ => {}
            }
        }
        let mut acc = Vec::new();
        for cs in &out.shapes {
            walk(&cs.shape, &mut acc);
        }
        acc
    }

    fn find_text_center(out: &egui::FullOutput, needle: &str) -> Option<Pos2> {
        fn walk(s: &Shape, needle: &str) -> Option<Pos2> {
            match s {
                Shape::Text(t) if t.galley.job.text == needle => {
                    Some(t.pos + t.galley.size() * 0.5)
                }
                Shape::Vec(v) => v.iter().find_map(|x| walk(x, needle)),
                _ => None,
            }
        }
        out.shapes.iter().find_map(|cs| walk(&cs.shape, needle))
    }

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
                        let out = render_wave_ui2c3_controls(ui, &mut config, &palette, lang);
                        assert!(!out.needs_repaint);
                    });
                },
            );
            let clock_label = tr(lang, "Phông chữ đồng hồ", "Clock Font Preference");
            let clock_top = frame.shapes.iter().find_map(|entry| match &entry.shape {
                Shape::Text(text) if text.galley.text() == clock_label => Some(text.pos.y),
                _ => None,
            }).expect("clock group label");
            let primary_pills = frame.shapes.iter().filter(|entry| matches!(&entry.shape,
                Shape::Rect(rect) if rect.fill == palette.primary && rect.rect.height() == 32.0
                    && rect.rect.bottom() < clock_top
            )).count();
            assert_eq!(primary_pills, 3);
            for label in [
                tr(lang, "Họa tiết", "Backdrop"),
                bg_mode_short_label(lang, PlayerSurfaceBgMode::AlbumArtTonal),
                bg_mode_short_label(lang, PlayerSurfaceBgMode::Theme),
                tr(lang, "Mặc định", "Default"),
                tr(lang, "Ngẫu nhiên", "Random"),
            ] {
                assert!(frame.shapes.iter().any(|entry| matches!(&entry.shape,
                    Shape::Text(text) if text.galley.text() == label && !text.galley.elided
                )), "{lang:?}: {label}");
            }
        }
    }
    #[test]
    fn studio_decor_controls_render_vi_en_and_randomize_mutates_config() {
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let pal = generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(420.0, 520.0));
        let mut cfg = M3eConfig::default();

        for lang in [AppLanguage::Vi, AppLanguage::En] {
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let _ = render_wave_ui2c3_controls(ui, &mut cfg, &pal, lang);
                    });
                },
            );
            let texts = collect_texts(&out);
            match lang {
                AppLanguage::En => {
                    assert!(texts.iter().any(|t| t == "Focus View Background"));
                    assert!(texts.iter().any(|t| t == "Mini Player Background"));
                    assert!(texts.iter().any(|t| t == "Listening Stats Decor"));
                    assert!(texts.iter().any(|t| t == "Randomize Shapes & Positions"));
                    assert!(texts.iter().any(|t| t == "Clock Font Preference"));
                }
                AppLanguage::Vi => {
                    assert!(texts.iter().any(|t| t == "Nền Focus View"));
                    assert!(texts.iter().any(|t| t == "Nền Mini Player"));
                    assert!(texts.iter().any(|t| t == "Họa tiết Thống kê"));
                    assert!(texts.iter().any(|t| t == "Đổi hình & vị trí"));
                    assert!(texts.iter().any(|t| t == "Phông chữ đồng hồ"));
                }
            }
        }

        // Click "Randomize Shapes & Positions" in EN.
        let frame1 = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = render_wave_ui2c3_controls(ui, &mut cfg, &pal, AppLanguage::En);
                });
            },
        );
        let btn_pos =
            find_text_center(&frame1, "Randomize Shapes & Positions").expect("randomize btn");
        let mut res = WaveUi2c3ControlsOutput::default();
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                events: vec![
                    Event::PointerMoved(btn_pos),
                    Event::PointerButton {
                        pos: btn_pos,
                        button: PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    res = render_wave_ui2c3_controls(ui, &mut cfg, &pal, AppLanguage::En);
                });
            },
        );
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                events: vec![Event::PointerButton {
                    pos: btn_pos,
                    button: PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    res = render_wave_ui2c3_controls(ui, &mut cfg, &pal, AppLanguage::En);
                });
            },
        );

        assert!(res.config_changed);
        assert_eq!(cfg.block_decor_mode, BlockDecorMode::Default);
        assert_eq!(cfg.block_decor_seed, 1);

        // Verify 2x2 Clock Font Preference grid layout in EN & VI (zero overlap/overflow).
        let narrow = Rect::from_min_size(Pos2::ZERO, vec2(290.0, 520.0));
        for lang in [AppLanguage::En, AppLanguage::Vi] {
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(narrow),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let _ = render_wave_ui2c3_controls(ui, &mut cfg, &pal, lang);
                    });
                },
            );
            let labels = ClockFontPreference::ALL.map(|p| clock_font_label(lang, p));
            let centers: Vec<Pos2> = labels
                .iter()
                .map(|lbl| find_text_center(&out, lbl).expect("clock font pill"))
                .collect();
            // 2 rows x 2 columns: row 0 aligned, row 1 aligned, row 1 strictly below row 0.
            assert!((centers[0].y - centers[1].y).abs() < 1.0);
            assert!((centers[2].y - centers[3].y).abs() < 1.0);
            assert!(centers[2].y > centers[0].y + 20.0);
            assert!(centers[0].x < centers[1].x);
            assert!(centers[2].x < centers[3].x);
            for &c in &centers {
                assert!(c.x > narrow.left() && c.x < narrow.right());
            }
        }
    }
}
