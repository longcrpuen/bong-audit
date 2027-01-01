//! Operate-mode `Bông Pet` Settings panel.
//!
//! Borderless tonal cards (Rule D), zero blur, zero drop shadows, zero emojis,
//! full Dark & Light Mode contrast (>= 4.5:1), bilingual VI/EN, and strict 0 Hz
//! idle behavior (never forces continuous repaints when paused and settled).

use egui::{Align, CornerRadius, Layout, RichText, Sense, Stroke, Ui, pos2, vec2};

use crate::ui::color::mix_rgb;
use crate::ui::fonts;
use crate::ui::i18n::{AppLanguage, tr};

use super::forms::{MascotPaintParams, paint_mascot_form, paint_shatter_swap};
use super::state::{
    MascotEngine, MascotForm, MascotFormMode, MascotLifecycle, MascotSlot, SwapInterval,
};

/// Theme palette passed into [`render_bong_pet_settings`].
#[derive(Debug, Clone, Copy)]
pub struct MascotPanelTheme {
    pub surface: egui::Color32,
    pub container_low: egui::Color32,
    pub container_high: egui::Color32,
    pub primary: egui::Color32,
    pub on_primary: egui::Color32,
    pub primary_container: egui::Color32,
    pub on_primary_container: egui::Color32,
    pub on_surface: egui::Color32,
    pub on_surface_variant: egui::Color32,
    pub is_light: bool,
    pub lang: AppLanguage,
}

impl MascotPanelTheme {
    pub fn from_m3e(
        palette: &crate::ui::m3e::color::M3ePalette,
        is_dark: bool,
        lang: AppLanguage,
    ) -> Self {
        Self {
            surface: palette.surface,
            container_low: palette.surface_container_low,
            container_high: palette.surface_container_high,
            primary: palette.primary,
            on_primary: palette.on_primary,
            primary_container: palette.primary_container,
            on_primary_container: palette.on_primary_container,
            on_surface: palette.on_surface,
            on_surface_variant: palette.on_surface_variant,
            is_light: !is_dark,
            lang,
        }
    }

    pub fn from_classic(theme: &crate::ui::classic::theme::BongTheme) -> Self {
        Self {
            surface: theme.surface,
            container_low: theme.surface_container_low,
            container_high: theme.surface_container_high,
            primary: theme.primary,
            on_primary: theme.on_primary,
            primary_container: theme.primary_container,
            on_primary_container: theme.on_primary_container,
            on_surface: theme.on_surface,
            on_surface_variant: theme.on_surface_variant,
            is_light: theme.is_light,
            lang: theme.lang,
        }
    }
}

/// Renders the `Bông Pet` configuration panel and returns whether an animation repaint is needed.
pub fn render_bong_pet_settings(
    ui: &mut Ui,
    mascot: &mut MascotEngine,
    theme: &MascotPanelTheme,
) -> bool {
    let lang = theme.lang;
    let mut needs_repaint = mascot.needs_repaint();

    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 12.0;

        // Header
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.label(
                RichText::new("Bông Pet")
                    .font(fonts::semibold(18.0))
                    .color(theme.on_surface),
            );
            ui.label(
                RichText::new(tr(
                    lang,
                    "Đám mây sống động phản hồi theo nhạc và thao tác của bạn.",
                    "Living cloud companion that reacts to playback and interaction.",
                ))
                .font(fonts::regular(12.5))
                .color(theme.on_surface_variant),
            );
        });

        // 1. Master Switches card
        tonal_card(ui, theme, |ui| {
            let mut enabled = mascot.settings.enabled;
            if switch_row(
                ui,
                theme,
                tr(lang, "Bật Bông Pet", "Enable Bông Pet"),
                tr(
                    lang,
                    "Hiển thị đám mây ở vị trí đã chọn trong ứng dụng.",
                    "Show the mascot in the selected dock slot.",
                ),
                &mut enabled,
            ) {
                mascot.set_enabled(enabled);
                needs_repaint = enabled;
            }

            ui.add_space(6.0);
            let mut intro_on = mascot.settings.intro_enabled;
            if switch_row(
                ui,
                theme,
                tr(lang, "Hiệu ứng Intro khi mở app", "Intro animation on startup"),
                tr(
                    lang,
                    "Đám mây xuất hiện giữa màn hình rồi nhảy vào vị trí.",
                    "Cloud hops from the center of the window into its dock slot.",
                ),
                &mut intro_on,
            ) {
                mascot.settings.intro_enabled = intro_on;
                mascot.settings_dirty = true;
            }
        });

        // 2. Interactive Live Preview card (160px well, ~136px cloud)
        tonal_card(ui, theme, |ui| {
            let width = ui.available_width().max(220.0);
            let (stage_rect, stage_resp) =
                ui.allocate_exact_size(vec2(width, 160.0), Sense::click());
            let painter = ui.painter_at(stage_rect);

            let stage_bg = if theme.is_light {
                mix_rgb(theme.surface, theme.container_high, 0.55)
            } else {
                mix_rgb(theme.surface, theme.container_low, 0.45)
            };
            painter.rect_filled(stage_rect, CornerRadius::same(14), stage_bg);

            // Top corner badges
            let form_label = mascot.active_form.label(lang);
            painter.text(
                pos2(stage_rect.left() + 14.0, stage_rect.top() + 14.0),
                egui::Align2::LEFT_TOP,
                form_label,
                fonts::semibold(12.0),
                theme.on_surface,
            );
            let state_label = match mascot.lifecycle {
                MascotLifecycle::IntroHop { .. } => tr(lang, "Intro", "Intro"),
                MascotLifecycle::PlayingBob => tr(lang, "Đang nhún", "Bobbing"),
                MascotLifecycle::IdleResting => tr(lang, "Đang nghỉ", "Idle"),
                MascotLifecycle::ProgressiveDecay => tr(lang, "Phân rã", "Decaying"),
                MascotLifecycle::ShatterSwap { .. } => tr(lang, "Chuyển dạng", "Swapping"),
            };
            painter.text(
                pos2(stage_rect.right() - 14.0, stage_rect.top() + 14.0),
                egui::Align2::RIGHT_TOP,
                state_label,
                fonts::medium(11.5),
                theme.on_surface_variant,
            );

            // Compute pointer gaze directly from hover position (0 Hz when mouse is still).
            let center = stage_rect.center() + vec2(0.0, 6.0);
            let preview_gaze = stage_resp
                .hover_pos()
                .map(|p| {
                    let d = p - center;
                    vec2((d.x / 110.0).clamp(-1.0, 1.0), (d.y / 80.0).clamp(-1.0, 1.0))
                })
                .unwrap_or(mascot.motion.gaze);

            let preview_params = MascotPaintParams {
                squash_x: mascot.motion.squash_x.value,
                squash_y: mascot.motion.squash_y.value,
                phase: mascot.motion.bob_phase,
                eye_expression: mascot.eye_expression,
                blink_openness: mascot.blink_openness(),
                gaze: preview_gaze,
                dizzy_angle: mascot.motion.dizzy_angle,
                decay_progress: mascot.decay_progress,
                hour: bong::db::local_now().hour,
                accent: theme.primary,
                is_light: theme.is_light,
                ppp: ui.ctx().pixels_per_point().max(1.0),
            };

            let preview_radius = 68.0; // ~136px cloud diameter
            match mascot.lifecycle {
                MascotLifecycle::ShatterSwap {
                    progress,
                    outgoing,
                    incoming,
                    dir,
                } => {
                    paint_shatter_swap(
                        &painter,
                        center,
                        preview_radius,
                        outgoing,
                        incoming,
                        progress,
                        dir,
                        &preview_params,
                    );
                }
                _ => {
                    paint_mascot_form(
                        &painter,
                        center,
                        preview_radius,
                        mascot.active_form,
                        &preview_params,
                    );
                }
            }

            if stage_resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if stage_resp.clicked() {
                let now = ui.ctx().input(|i| i.time);
                mascot.on_clicked(now);
                needs_repaint = true;
            }

            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if tonal_button(ui, theme, tr(lang, "Thử Intro", "Test Intro"), false) {
                    mascot.trigger_intro();
                    needs_repaint = mascot.settings.enabled;
                }
                if tonal_button(ui, theme, tr(lang, "Thử tan rã", "Test Decay Swap"), false) {
                    mascot.trigger_decay_swap();
                    needs_repaint = mascot.settings.enabled;
                }
                if tonal_button(ui, theme, tr(lang, "Đổi ngẫu nhiên", "Random Form"), false) {
                    mascot.trigger_random_form();
                    needs_repaint = mascot.settings.enabled;
                }
            });
        });

        // 3. Live Tuning Sliders card
        tonal_card(ui, theme, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            let mut decay = mascot.decay_progress;
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(tr(lang, "Độ tan rã Glitch", "Glitch decay"))
                        .font(fonts::medium(13.0))
                        .color(theme.on_surface),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{}%", (decay * 100.0).round() as i32))
                            .font(fonts::medium(12.0))
                            .color(theme.on_surface_variant),
                    );
                });
            });
            if ui
                .add(egui::Slider::new(&mut decay, 0.0..=1.0).show_value(false))
                .changed()
            {
                mascot.set_decay_override(decay);
                if mascot.active_form != MascotForm::PartialDecay {
                    mascot.active_form = MascotForm::PartialDecay;
                }
                if mascot.settings.form_mode == MascotFormMode::Fixed {
                    mascot.settings.fixed_form = MascotForm::PartialDecay;
                }
                needs_repaint = mascot.settings.enabled;
            }

            let mut scale = mascot.settings.dock_scale;
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(tr(lang, "Kích thước Dock", "Dock scale"))
                        .font(fonts::medium(13.0))
                        .color(theme.on_surface),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{scale:.2}x"))
                            .font(fonts::medium(12.0))
                            .color(theme.on_surface_variant),
                    );
                });
            });
            if ui
                .add(egui::Slider::new(&mut scale, 0.75..=1.35).show_value(false))
                .changed()
            {
                mascot.settings.dock_scale = scale;
                mascot.settings_dirty = true;
                needs_repaint = true;
            }

            let mut speed = mascot.settings.motion_speed;
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(tr(lang, "Tốc độ nhún/lướt", "Motion speed"))
                        .font(fonts::medium(13.0))
                        .color(theme.on_surface),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{speed:.2}x"))
                            .font(fonts::medium(12.0))
                            .color(theme.on_surface_variant),
                    );
                });
            });
            if ui
                .add(egui::Slider::new(&mut speed, 0.4..=2.0).show_value(false))
                .changed()
            {
                mascot.settings.motion_speed = speed;
                mascot.settings_dirty = true;
                needs_repaint = true;
            }
        });

        // 4. Dock Slot & Form Mode card
        tonal_card(ui, theme, |ui| {
            ui.spacing_mut().item_spacing.y = 10.0;

            ui.label(
                RichText::new(tr(lang, "Vị trí hiển thị", "Dock slot"))
                    .font(fonts::medium(13.0))
                    .color(theme.on_surface),
            );
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                for slot in MascotSlot::ALL {
                    let selected = mascot.settings.dock_slot == slot;
                    if tonal_button(ui, theme, slot.label(lang), selected) && !selected {
                        mascot.settings.dock_slot = slot;
                        mascot.settings_dirty = true;
                        needs_repaint = true;
                    }
                }
            });

            ui.label(
                RichText::new(tr(lang, "Chế độ hình dạng", "Form mode"))
                    .font(fonts::medium(13.0))
                    .color(theme.on_surface),
            );
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                for (mode, label) in [
                    (MascotFormMode::Fixed, tr(lang, "Cố định 1 con", "Fixed")),
                    (MascotFormMode::PoolRandom, tr(lang, "Xoay vòng ngẫu nhiên", "Pool Random")),
                ] {
                    let selected = mascot.settings.form_mode == mode;
                    if tonal_button(ui, theme, label, selected) && !selected {
                        mascot.settings.form_mode = mode;
                        if mode == MascotFormMode::Fixed {
                            mascot.settings.fixed_form = mascot.active_form;
                        }
                        mascot.settings_dirty = true;
                        needs_repaint = true;
                    }
                }
            });

            if mascot.settings.form_mode == MascotFormMode::Fixed {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                    for form in MascotForm::ALL {
                        let selected = mascot.settings.fixed_form == form;
                        if form_preview_chip(ui, theme, form, selected, lang) {
                            mascot.set_fixed_form(form);
                            mascot.motion.impulse_bounce(0.9);
                            needs_repaint = true;
                        }
                    }
                });
            } else {
                ui.label(
                    RichText::new(tr(
                        lang,
                        "Chọn các hình dạng được phép xuất hiện (ít nhất 1).",
                        "Select forms allowed in the random pool (at least 1).",
                    ))
                    .font(fonts::regular(12.0))
                    .color(theme.on_surface_variant),
                );
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                    for form in MascotForm::ALL {
                        let active = mascot.settings.pool_contains(form);
                        if form_preview_chip(ui, theme, form, active, lang)
                            && mascot.settings.toggle_pool_form(form)
                        {
                            mascot.settings_dirty = true;
                            needs_repaint = true;
                        }
                    }
                });

                ui.label(
                    RichText::new(tr(lang, "Chu kỳ đổi hình", "Swap interval"))
                        .font(fonts::medium(13.0))
                        .color(theme.on_surface),
                );
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    for interval in SwapInterval::ALL {
                        let selected = mascot.settings.swap_interval == interval;
                        if tonal_button(ui, theme, interval.label(lang), selected) && !selected {
                            mascot.settings.swap_interval = interval;
                            mascot.settings_dirty = true;
                        }
                    }
                });
            }
        });
    });

    if mascot.settings.enabled && needs_repaint {
        ui.ctx().request_repaint();
    }
    mascot.settings.enabled && needs_repaint
}

fn tonal_card(ui: &mut Ui, theme: &MascotPanelTheme, add_contents: impl FnOnce(&mut Ui)) {
    egui::Frame::NONE
        .fill(theme.container_low)
        .corner_radius(CornerRadius::same(16))
        .inner_margin(egui::Margin::same(14))
        .show(ui, add_contents);
}

fn switch_row(
    ui: &mut Ui,
    theme: &MascotPanelTheme,
    title: &str,
    desc: &str,
    value: &mut bool,
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.label(RichText::new(title).font(fonts::medium(13.5)).color(theme.on_surface));
            ui.label(
                RichText::new(desc)
                    .font(fonts::regular(11.5))
                    .color(theme.on_surface_variant),
            );
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let (rect, resp) = ui.allocate_exact_size(vec2(44.0, 24.0), Sense::click());
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if resp.clicked() {
                *value = !*value;
                changed = true;
            }
            let bg = if *value {
                if resp.hovered() {
                    mix_rgb(theme.primary, theme.on_primary, 0.08)
                } else {
                    theme.primary
                }
            } else if resp.hovered() {
                mix_rgb(theme.container_high, theme.on_surface, 0.08)
            } else {
                theme.container_high
            };
            let knob_x = if *value {
                rect.right() - 12.0
            } else {
                rect.left() + 12.0
            };
            let knob_col = if *value {
                theme.on_primary
            } else {
                theme.on_surface_variant
            };
            ui.painter().rect_filled(rect, CornerRadius::same(12), bg);
            ui.painter().circle_filled(pos2(knob_x, rect.center().y), 8.5, knob_col);
        });
    });
    changed
}

fn tonal_button(ui: &mut Ui, theme: &MascotPanelTheme, label: &str, selected: bool) -> bool {
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), fonts::medium(12.5), theme.on_surface);
    let size = vec2(galley.size().x + 24.0, 32.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let base_fill = if selected {
        theme.primary_container
    } else {
        theme.container_high
    };
    let fill = if resp.hovered() {
        mix_rgb(base_fill, theme.on_surface, 0.08)
    } else {
        base_fill
    };
    let fg = if selected {
        theme.on_primary_container
    } else {
        theme.on_surface
    };
    ui.painter().rect_filled(rect, CornerRadius::same(16), fill);
    let text_pos = pos2(
        rect.center().x - galley.size().x * 0.5,
        rect.center().y - galley.size().y * 0.5,
    );
    ui.painter().galley(text_pos, galley, fg);
    resp.clicked()
}

fn form_preview_chip(
    ui: &mut Ui,
    theme: &MascotPanelTheme,
    form: MascotForm,
    selected: bool,
    lang: AppLanguage,
) -> bool {
    let label = form.label(lang);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), fonts::medium(12.0), theme.on_surface);
    let size = vec2((galley.size().x + 22.0).max(86.0), 58.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let base_fill = if selected {
        theme.primary_container
    } else {
        theme.container_high
    };
    let fill = if resp.hovered() {
        mix_rgb(base_fill, theme.on_surface, 0.08)
    } else {
        base_fill
    };
    let fg = if selected {
        theme.on_primary_container
    } else {
        theme.on_surface
    };
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(14), fill);
    if selected {
        // Rule D reserves outline strokes for selected preset/swatch rings only.
        p.rect_stroke(
            rect,
            CornerRadius::same(14),
            Stroke::new(1.5_f32, theme.primary),
            egui::StrokeKind::Inside,
        );
    }

    let mini_params = MascotPaintParams {
        hour: bong::db::local_now().hour,
        accent: theme.primary,
        is_light: theme.is_light,
        ppp: ui.ctx().pixels_per_point().max(1.0),
        decay_progress: 0.42,
        ..MascotPaintParams::default()
    };
    let cloud_center = pos2(rect.center().x, rect.top() + 22.0);
    paint_mascot_form(p, cloud_center, 14.0, form, &mini_params);

    let text_pos = pos2(
        rect.center().x - galley.size().x * 0.5,
        rect.bottom() - 11.0 - galley.size().y * 0.5,
    );
    p.galley(text_pos, galley, fg);
    resp.clicked()
}
