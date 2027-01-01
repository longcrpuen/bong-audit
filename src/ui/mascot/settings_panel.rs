//! Operate-mode `Bông Pet` Settings panel (shared by M3E `M3eSettingsTab::BongPet` & Classic Settings).
//!
//! Borderless tonal cards (Rule D), zero blur, zero drop shadows, zero emojis,
//! full Dark & Light Mode contrast (>= 4.5:1), bilingual VI/EN, and strict 0 Hz
//! idle behavior (never forces continuous repaints when perched and settled).

use egui::{Align, CornerRadius, Layout, RichText, Sense, Stroke, Ui, pos2, vec2};

use crate::ui::color::mix_rgb;
use crate::ui::fonts;
use crate::ui::i18n::{AppLanguage, tr};

use super::forms::{MascotPaintParams, paint_mascot_3layer, paint_shatter_swap_3layer};
use super::state::{
    MascotAnchorKind, MascotBaseForm, MascotEngine, MascotForm, MascotFormMode, MascotLifecycle,
    MascotSlot, SwapInterval,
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
    let hour = bong::db::local_now().hour;
    let mut needs_repaint = mascot.needs_repaint();

    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 14.0;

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
                    "Đám mây 3 lớp đậu êm 0% GPU và phản hồi theo thao tác của bạn.",
                    "3-layer living cloud companion with 0% idle GPU perching and live effects.",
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
                    "Hiển thị đám mây trên thanh trên cùng hoặc các neo phù hợp.",
                    "Show the living cloud perched on the top badge or contextual anchors.",
                ),
                &mut enabled,
            ) {
                mascot.set_enabled(enabled);
                needs_repaint = enabled;
            }

            ui.add_space(8.0);
            let mut intro_on = mascot.settings.intro_enabled;
            if switch_row(
                ui,
                theme,
                tr(lang, "Hiệu ứng Intro khi mở app", "Intro hop on startup"),
                tr(
                    lang,
                    "Đám mây nhảy từ giữa màn hình lên góc logo (B) Bông.",
                    "Cloud hops from window center up to the (B) Bông badge on launch.",
                ),
                &mut intro_on,
            ) {
                mascot.settings.intro_enabled = intro_on;
                mascot.settings_dirty = true;
            }
        });

        // 2. Interactive Live Preview card (168px well, ~122px 3-layer sprite)
        tonal_card(ui, theme, |ui| {
            let width = ui.available_width().max(220.0);
            let (stage_rect, stage_resp) =
                ui.allocate_exact_size(vec2(width, 168.0), Sense::click());
            let painter = ui.painter_at(stage_rect);

            let stage_bg = if theme.is_light {
                mix_rgb(theme.surface, theme.container_high, 0.52)
            } else {
                mix_rgb(theme.surface, theme.container_low, 0.48)
            };
            painter.rect_filled(stage_rect, CornerRadius::same(14), stage_bg);

            // Top-left active form badge & top-right anchor + state status
            let form_label = mascot.active_base_form.label(lang);
            painter.text(
                pos2(stage_rect.left() + 14.0, stage_rect.top() + 12.0),
                egui::Align2::LEFT_TOP,
                form_label,
                fonts::semibold(12.5),
                theme.on_surface,
            );

            let anchor_tag = match mascot.active_anchor {
                MascotAnchorKind::TopLeftBadge => "(B) Bông",
                MascotAnchorKind::Playbar => "Playbar",
                MascotAnchorKind::SearchBar => tr(lang, "Tìm kiếm", "Search"),
                MascotAnchorKind::VibePlayerCard => "Vibe",
            };
            let state_label = match mascot.lifecycle {
                MascotLifecycle::IntroHop { .. } => tr(lang, "Intro", "Intro"),
                MascotLifecycle::AnchorHop { .. } => tr(lang, "Đang nhảy", "Hopping"),
                MascotLifecycle::ShatterSwap { .. } => tr(lang, "Chuyển dạng", "Swapping"),
                MascotLifecycle::Perched => {
                    if mascot.melt_t >= 0.99 {
                        tr(lang, "Tan chảy · 0 Hz", "Melted · 0 Hz")
                    } else if mascot.needs_repaint() {
                        tr(lang, "Đang nhún", "Active")
                    } else {
                        tr(lang, "Đậu tĩnh · 0 Hz", "Perched · 0 Hz")
                    }
                }
            };
            painter.text(
                pos2(stage_rect.right() - 14.0, stage_rect.top() + 12.0),
                egui::Align2::RIGHT_TOP,
                format!("{anchor_tag} · {state_label}"),
                fonts::medium(11.5),
                theme.on_surface_variant,
            );

            let center = stage_rect.center() + vec2(0.0, 4.0);
            let preview_gaze = stage_resp
                .hover_pos()
                .map(|p| {
                    let d = p - center;
                    let g = vec2((d.x / 110.0).clamp(-1.0, 1.0), (d.y / 80.0).clamp(-1.0, 1.0));
                    mascot.motion.set_facing_x(g.x);
                    if !mascot.motion.celestial_x.is_settled() {
                        needs_repaint = true;
                    }
                    g
                })
                .unwrap_or(mascot.motion.gaze);

            let preview_params = MascotPaintParams {
                squash_x: mascot.motion.squash_x.value,
                squash_y: mascot.motion.squash_y.value,
                celestial_offset: vec2(
                    mascot.motion.celestial_x.value,
                    mascot.motion.celestial_y.value,
                ),
                eye_expression: mascot.eye_expression,
                gaze: preview_gaze,
                dizzy_angle: mascot.motion.dizzy_angle,
                partial_decay_active: mascot.settings.partial_decay_active,
                decay_progress: mascot.decay_progress,
                full_matrix_active: mascot.settings.full_matrix_active,
                melt_t: mascot.melt_t,
                glitch_phase: mascot.motion.glitch_phase,
                accent: theme.primary,
                is_light: theme.is_light,
                ppp: ui.ctx().pixels_per_point().max(1.0),
            };

            let preview_size = 122.0;
            match mascot.lifecycle {
                MascotLifecycle::ShatterSwap {
                    progress,
                    outgoing,
                    incoming,
                    dir,
                } => {
                    paint_shatter_swap_3layer(
                        ui.ctx(),
                        &painter,
                        center,
                        preview_size,
                        outgoing,
                        incoming,
                        progress,
                        dir,
                        &preview_params,
                    );
                }
                _ => {
                    paint_mascot_3layer(
                        ui.ctx(),
                        &painter,
                        center,
                        preview_size,
                        mascot.active_base_form,
                        &preview_params,
                        1.0,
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
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                if tonal_button(ui, theme, tr(lang, "Thử Intro", "Test Intro"), false) {
                    mascot.trigger_intro();
                    needs_repaint = mascot.settings.enabled;
                }
                if tonal_button(
                    ui,
                    theme,
                    tr(lang, "Thử ShatterSwap", "Shatter Preview"),
                    false,
                ) {
                    mascot.trigger_decay_swap();
                    needs_repaint = mascot.settings.enabled;
                }
                if tonal_button(ui, theme, tr(lang, "Nhảy sang neo khác", "Hop Anchor"), false) {
                    let anchors = mascot.last_anchors;
                    mascot.trigger_hop_next_anchor(&anchors, true);
                    needs_repaint = mascot.settings.enabled;
                }
                if tonal_button(ui, theme, tr(lang, "Đổi ngẫu nhiên", "Random Form"), false) {
                    mascot.trigger_random_form();
                    needs_repaint = mascot.settings.enabled;
                }
            });
        });

        // 3. Cloud Forms (2 Groups: Basic + Material)
        tonal_card(ui, theme, |ui| {
            ui.spacing_mut().item_spacing.y = 10.0;

            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(tr(lang, "Hình dạng đám mây", "Cloud forms"))
                        .font(fonts::semibold(14.0))
                        .color(theme.on_surface),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for (mode, label) in [
                        (MascotFormMode::PoolRandom, tr(lang, "Xoay vòng", "Pool Random")),
                        (MascotFormMode::Fixed, tr(lang, "Cố định", "Fixed")),
                    ] {
                        let selected = mascot.settings.form_mode == mode;
                        if tonal_button(ui, theme, label, selected) && !selected {
                            mascot.settings.form_mode = mode;
                            if mode == MascotFormMode::Fixed {
                                mascot.settings.fixed_form =
                                    mascot.active_base_form.to_form_choice();
                            }
                            mascot.settings_dirty = true;
                            needs_repaint = true;
                        }
                    }
                });
            });

            if mascot.settings.form_mode == MascotFormMode::Fixed {
                ui.label(
                    RichText::new(tr(
                        lang,
                        "Nhóm 1 · Cơ bản (Bầu trời & Mặt trời / Mặt trăng)",
                        "Basic (Auto time-of-day or manual sky)",
                    ))
                    .font(fonts::medium(12.5))
                    .color(theme.on_surface_variant),
                );
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                    for choice in MascotForm::BASIC_CHOICES {
                        let selected = mascot.settings.fixed_form == choice;
                        let preview_form = choice.resolve(hour);
                        if form_sprite_chip(
                            ui,
                            theme,
                            preview_form,
                            choice.label(lang),
                            selected,
                        ) {
                            mascot.set_fixed_form(choice, hour);
                            needs_repaint = true;
                        }
                    }
                });

                ui.add_space(4.0);
                ui.label(
                    RichText::new(tr(lang, "Nhóm 2 · Chất liệu (5 mẫu)", "Material (5 forms)"))
                        .font(fonts::medium(12.5))
                        .color(theme.on_surface_variant),
                );
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                    for choice in MascotForm::MATERIAL_CHOICES {
                        let selected = mascot.settings.fixed_form == choice;
                        let preview_form = choice.resolve(hour);
                        if form_sprite_chip(
                            ui,
                            theme,
                            preview_form,
                            choice.label(lang),
                            selected,
                        ) {
                            mascot.set_fixed_form(choice, hour);
                            needs_repaint = true;
                        }
                    }
                });
            } else {
                ui.label(
                    RichText::new(tr(
                        lang,
                        "Chọn các mẫu cho phép xuất hiện trong nhóm xoay vòng (ít nhất 1).",
                        "Select base forms included in the random pool (at least 1).",
                    ))
                    .font(fonts::regular(12.0))
                    .color(theme.on_surface_variant),
                );

                ui.label(
                    RichText::new(tr(lang, "Nhóm 1 · Cơ bản", "Basic"))
                        .font(fonts::medium(12.0))
                        .color(theme.on_surface_variant),
                );
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                    for form in MascotBaseForm::BASIC_ALL {
                        let active = mascot.settings.pool_contains(form);
                        if form_sprite_chip(ui, theme, form, form.label(lang), active)
                            && mascot.settings.toggle_pool_form(form)
                        {
                            if !mascot.settings.pool_contains(mascot.active_base_form) {
                                mascot.trigger_random_form();
                            }
                            mascot.settings_dirty = true;
                            needs_repaint = true;
                        }
                    }
                });

                ui.label(
                    RichText::new(tr(lang, "Nhóm 2 · Chất liệu", "Material"))
                        .font(fonts::medium(12.0))
                        .color(theme.on_surface_variant),
                );
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                    for form in MascotBaseForm::MATERIAL_ALL {
                        let active = mascot.settings.pool_contains(form);
                        if form_sprite_chip(ui, theme, form, form.label(lang), active)
                            && mascot.settings.toggle_pool_form(form)
                        {
                            if !mascot.settings.pool_contains(mascot.active_base_form) {
                                mascot.trigger_random_form();
                            }
                            mascot.settings_dirty = true;
                            needs_repaint = true;
                        }
                    }
                });

                ui.add_space(2.0);
                ui.label(
                    RichText::new(tr(lang, "Chu kỳ đổi hình", "Swap interval"))
                        .font(fonts::medium(12.5))
                        .color(theme.on_surface),
                );
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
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

        // 4. Real Code Effects card (applicable to ALL 9 base forms)
        tonal_card(ui, theme, |ui| {
            ui.spacing_mut().item_spacing.y = 10.0;
            ui.label(
                RichText::new(tr(
                    lang,
                    "Hiệu ứng thời gian thực (Áp dụng cho cả 9 mẫu)",
                    "Code effects (Applies to all 9 forms)",
                ))
                .font(fonts::semibold(14.0))
                .color(theme.on_surface),
            );

            let mut melt_on = mascot.settings.melt_active;
            if switch_row(
                ui,
                theme,
                tr(lang, "Tan chảy 3 vùng (Melt)", "3-Zone Melt"),
                tr(
                    lang,
                    "Chảy mềm trong 0.8s rồi đứng yên 0% GPU. Bấm vào mây để nảy lại.",
                    "Melts smoothly over 0.8s then rests at 0 Hz. Click the cloud to bounce back.",
                ),
                &mut melt_on,
            ) {
                mascot.set_melt_active(melt_on);
                needs_repaint = mascot.settings.enabled;
            }

            let mut matrix_on = mascot.settings.full_matrix_active;
            if switch_row(
                ui,
                theme,
                tr(lang, "Ma trận độ sáng (Full Matrix)", "Full Matrix"),
                tr(
                    lang,
                    "Lưới độ sáng 14x10 khi đậu và 20x15 khi phóng to, không cấp phát mỗi khung.",
                    "Luminance-sampled 14x10 perched / 20x15 hero grid from cached sprite data.",
                ),
                &mut matrix_on,
            ) {
                mascot.set_full_matrix_active(matrix_on);
                needs_repaint = mascot.settings.enabled;
            }

            let mut decay_on = mascot.settings.partial_decay_active;
            if switch_row(
                ui,
                theme,
                tr(lang, "Phân rã mảnh UV (Partial Decay)", "Partial Decay"),
                tr(
                    lang,
                    "Cắt lát glitch ngang kèm mảnh vỡ UV tách khỏi thân mây.",
                    "Horizontal UV glitch slices with detached textured shard fragments.",
                ),
                &mut decay_on,
            ) {
                mascot.set_partial_decay_active(decay_on);
                needs_repaint = mascot.settings.enabled;
            }

            let mut decay = mascot.decay_progress;
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(tr(lang, "Cường độ phân rã", "Decay intensity"))
                        .font(fonts::medium(12.5))
                        .color(theme.on_surface_variant),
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
                if !mascot.settings.partial_decay_active {
                    mascot.set_partial_decay_active(true);
                }
                needs_repaint = mascot.settings.enabled;
            }
        });

        // 5. Perch & Motion card
        tonal_card(ui, theme, |ui| {
            ui.spacing_mut().item_spacing.y = 10.0;

            ui.label(
                RichText::new(tr(lang, "Neo đậu & chuyển động", "Perch anchor & motion"))
                    .font(fonts::semibold(14.0))
                    .color(theme.on_surface),
            );
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                for slot in MascotSlot::ALL {
                    let selected = mascot.settings.dock_slot == slot;
                    if tonal_button(ui, theme, slot.label(lang), selected) && !selected {
                        mascot.settings.dock_slot = slot;
                        mascot.settings_dirty = true;
                        needs_repaint = true;
                    }
                }
            });

            let mut scale = mascot.settings.dock_scale;
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(tr(lang, "Kích thước mây", "Perch scale"))
                        .font(fonts::medium(12.5))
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
                    RichText::new(tr(lang, "Tốc độ chuyển động", "Motion speed"))
                        .font(fonts::medium(12.5))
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
            ui.label(
                RichText::new(title)
                    .font(fonts::medium(13.5))
                    .color(theme.on_surface),
            );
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
            ui.painter()
                .circle_filled(pos2(knob_x, rect.center().y), 8.5, knob_col);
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

fn form_sprite_chip(
    ui: &mut Ui,
    theme: &MascotPanelTheme,
    form: MascotBaseForm,
    label: &str,
    selected: bool,
) -> bool {
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), fonts::medium(11.5), theme.on_surface);
    let size = vec2((galley.size().x + 22.0).max(88.0), 64.0);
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
        accent: theme.primary,
        is_light: theme.is_light,
        ppp: ui.ctx().pixels_per_point().max(1.0),
        ..MascotPaintParams::default()
    };
    let cloud_center = pos2(rect.center().x, rect.top() + 24.0);
    paint_mascot_3layer(ui.ctx(), p, cloud_center, 36.0, form, &mini_params, 1.0);

    let text_pos = pos2(
        rect.center().x - galley.size().x * 0.5,
        rect.bottom() - 11.0 - galley.size().y * 0.5,
    );
    p.galley(text_pos, galley, fg);
    resp.clicked()
}
