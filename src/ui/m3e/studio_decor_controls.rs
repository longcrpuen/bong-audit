//! Self-contained Studio controls for Wave UI-2c.3 (`Focus`/`Mini` 3-mode backgrounds,
//! app-wide `Default`/`Random` block decor + instant reroll, and `ClockFontPreference`).
//!
//! Designed for zero-conflict 1-line mounting inside `settings.rs` (`studio_panel.rs`) after merge,
//! and mounted live inside the Focus View background pill right-click popover.

use bong::config::{
    AppLanguage, BlockDecorMode, ClockFontPreference, M3eConfig, PlayerSurfaceBgMode,
};
use egui::{
    Align, Color32, CornerRadius, CursorIcon, Frame, Layout, Margin, RichText, Sense, Stroke, Ui,
    vec2,
};

use crate::ui::color::unorm_tint;
use crate::ui::i18n::tr;
use crate::ui::m3e::color::M3ePalette;
use crate::ui::m3e::controls::m3e_state_layer_alpha;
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

fn segmented_selector<T: Copy + PartialEq>(
    ui: &mut Ui,
    id_salt: &str,
    options: &[(T, &str)],
    current: T,
    palette: &M3ePalette,
) -> Option<T> {
    let mut picked = None;
    let total_w = ui.available_width().max(180.0);
    let track_h = 32.0_f32;
    let gap = 3.0_f32;
    let pad = 3.0_f32;
    let n = options.len().max(1) as f32;
    let chip_w = ((total_w - pad * 2.0 - gap * (n - 1.0)) / n).max(36.0);
    let chip_h = track_h - pad * 2.0;

    Frame::new()
        .fill(palette.surface_container_high)
        .corner_radius(CornerRadius::same(16))
        .stroke(Stroke::NONE)
        .inner_margin(Margin::same(pad as i8))
        .show(ui, |ui| {
            ui.allocate_ui_with_layout(
                vec2((total_w - pad * 2.0).max(40.0), chip_h),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for (idx, &(value, label)) in options.iter().enumerate() {
                        let selected = value == current;
                        let (rect, resp) = ui.allocate_exact_size(
                            vec2(chip_w, chip_h),
                            Sense::click(),
                        );
                        let resp = ui
                            .interact(
                                rect,
                                ui.id().with((id_salt, idx)),
                                Sense::click(),
                            )
                            .union(resp)
                            .on_hover_cursor(CursorIcon::PointingHand);
                        let bg = if selected {
                            palette.primary_container
                        } else {
                            Color32::TRANSPARENT
                        };
                        if bg != Color32::TRANSPARENT {
                            ui.painter().rect_filled(rect, CornerRadius::same(13), bg);
                        }
                        let state_a = m3e_state_layer_alpha(&resp);
                        if state_a > 0.0 {
                            let ink = if selected {
                                palette.on_primary_container
                            } else {
                                palette.on_surface
                            };
                            ui.painter().rect_filled(
                                rect,
                                CornerRadius::same(13),
                                unorm_tint(ink, state_a),
                            );
                        }
                        let fg = if selected {
                            palette.on_primary_container
                        } else if resp.hovered() {
                            palette.on_surface
                        } else {
                            palette.on_surface_variant
                        };
                        let galley = ui.painter().layout_no_wrap(
                            label.to_owned(),
                            font_medium(ui.ctx(), 11.5),
                            fg,
                        );
                        ui.painter().galley(
                            rect.center() - galley.size() * 0.5,
                            galley,
                            fg,
                        );
                        if resp.clicked() && !selected {
                            picked = Some(value);
                        }
                    }
                },
            );
        });

    picked
}

/// Renders the Wave UI-2c.3 controls group:
/// 1. Focus View Background (`App Backdrop` / `Album Art` / `Theme`)
/// 2. Mini Player Background (`App Backdrop` / `Album Art` / `Theme`)
/// 3. Block Decor Mode (`Default` / `Random`) + **"Randomize Shapes & Positions"** button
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
            ui.set_width(ui.available_width().max(220.0));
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
                    bg_mode_short_label(lang, PlayerSurfaceBgMode::AppBackdrop),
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
            if let Some(chosen) = segmented_selector(
                ui,
                "wave_ui2c3_focus_bg",
                &bg_opts,
                config.focus_bg_mode,
                palette,
            ) {
                config.focus_bg_mode = chosen;
                out.config_changed = true;
                out.needs_repaint = true;
            }

            // 2) Mini Player Background
            section_label(
                ui,
                palette,
                tr(lang, "Nền Mini Player", "Mini Player Background"),
            );
            if let Some(chosen) = segmented_selector(
                ui,
                "wave_ui2c3_mini_bg",
                &bg_opts,
                config.mini_player_bg_mode,
                palette,
            ) {
                config.mini_player_bg_mode = chosen;
                out.config_changed = true;
                out.needs_repaint = true;
            }

            // 3) Block Decor Mode + instant reroll
            section_label(
                ui,
                palette,
                tr(lang, "Chế độ họa tiết khối", "Block Decor Mode"),
            );
            let decor_opts = [
                (BlockDecorMode::Default, tr(lang, "Mặc định", "Default")),
                (BlockDecorMode::Random, tr(lang, "Ngẫu nhiên", "Random")),
            ];
            if let Some(chosen) = segmented_selector(
                ui,
                "wave_ui2c3_decor_mode",
                &decor_opts,
                config.block_decor_mode,
                palette,
            ) {
                config.block_decor_mode = chosen;
                out.config_changed = true;
                out.needs_repaint = true;
            }

            let btn_w = ui.available_width().max(160.0);
            let (btn_rect, btn_resp) =
                ui.allocate_exact_size(vec2(btn_w, 34.0), Sense::click());
            let btn_resp = btn_resp.on_hover_cursor(CursorIcon::PointingHand);
            ui.painter().rect_filled(
                btn_rect,
                CornerRadius::same(17),
                palette.primary_container,
            );
            let state_a = m3e_state_layer_alpha(&btn_resp);
            if state_a > 0.0 {
                ui.painter().rect_filled(
                    btn_rect,
                    CornerRadius::same(17),
                    unorm_tint(palette.on_primary_container, state_a),
                );
            }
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
            let chip_w = ((ui.available_width() - gap) * 0.5).max(80.0);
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
                                ui.painter().rect_filled(rect, rounding, bg);
                                let state_a = m3e_state_layer_alpha(&resp);
                                if state_a > 0.0 {
                                    ui.painter().rect_filled(
                                        rect,
                                        rounding,
                                        unorm_tint(fg, state_a),
                                    );
                                }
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
                    assert!(texts.iter().any(|t| t == "Block Decor Mode"));
                    assert!(texts.iter().any(|t| t == "Randomize Shapes & Positions"));
                    assert!(texts.iter().any(|t| t == "Clock Font Preference"));
                }
                AppLanguage::Vi => {
                    assert!(texts.iter().any(|t| t == "Nền Focus View"));
                    assert!(texts.iter().any(|t| t == "Nền Mini Player"));
                    assert!(texts.iter().any(|t| t == "Chế độ họa tiết khối"));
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
        assert_eq!(cfg.block_decor_mode, BlockDecorMode::Random);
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
