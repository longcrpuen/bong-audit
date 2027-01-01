use std::path::Path;

use bong::audio::{AudioState, ProcessMemoryMb, eq};
use bong::config::{AppLanguage, AudioDspConfig, CloseAction, UiFamily};
use bong::models::{CrossfadeStyle, MAX_CROSSFADE_MS, format_bytes_human};
use egui::{
    Align, Color32, CornerRadius, CursorIcon, Frame, Id, Layout, Margin, Pos2, Rect, RichText,
    Sense, Shape, Stroke, StrokeKind, pos2, vec2,
};

use crate::cache;
use crate::ui::ThemeFamily;
use crate::ui::classic::arrive;
use crate::ui::classic::icons;
use crate::ui::classic::player_bar::paint_slim_slider;
use crate::ui::classic::preset::{
    AccentMode, AccentSource, AppearanceConfig, BarLayout, FLUENT_FALLBACK_ACCENT, NavStyle,
    PlayButtonStyle, PresetId, ProgressPlacement, SidebarStyle, ThemeMode,
};
use crate::ui::classic::theme::{BongTheme, TEXT_LIGHT};
use crate::ui::classic::widgets::{render_auto_vibe_row, show_vertical_scroll};
use crate::ui::color::{anim_bool_timed, unorm_black, unorm_ink, unorm_white};
use crate::ui::fonts::FontChoice;
use crate::ui::i18n;
use crate::ui::state::{DownloadsUiState, NavDestination, SettingsTab, ViewsActions};
use crate::ui::volume_wheel;

const COLUMN_GAP_X: f32 = 16.0;
const SECTION_GAP_Y: f32 = 16.0;
const PRESET_CARD_H: f32 = 168.0;

const ACCENT_SWATCHES: [[u8; 3]; 8] = [
    [0xFF, 0x30, 0x48],
    [0xFA, 0x58, 0x6A],
    [0x4C, 0xC2, 0xFF],
    [0x1D, 0xB9, 0x54],
    [0xA7, 0x8B, 0xFA],
    [0xF5, 0x9E, 0x0B],
    [0xEC, 0x48, 0x99],
    [0xFF, 0xFF, 0xFF],
];

const FLAT_SWATCHES: [[u8; 3]; 6] = [
    [0x0C, 0x0A, 0x0E],
    [0x00, 0x00, 0x00],
    [0x18, 0x18, 0x1B],
    [0x1E, 0x20, 0x28],
    [0xF3, 0xF3, 0xF3],
    [0xFA, 0xF8, 0xF5],
];

pub fn preset_grid_layout(avail: f32) -> (usize, f32, f32) {
    let gap = 16.0_f32;
    let cols = ((avail + gap) / (210.0 + gap)).floor().max(1.0) as usize;
    let card_w = ((avail - gap * (cols - 1) as f32) / cols as f32)
        .floor()
        .max(180.0);
    (cols, card_w, gap)
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub fn render_settings_view(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    state: &AudioState,
    appearance: &mut AppearanceConfig,
    active_tab: &mut SettingsTab,
    ram: ProcessMemoryMb,
    gpu_adapter_name: &str,
    reset_scroll: bool,
) -> (ViewsActions, f32, Id, bool) {
    render_settings_view_with_storage(
        ui,
        theme,
        state,
        appearance,
        active_tab,
        ram,
        gpu_adapter_name,
        reset_scroll,
        None,
    )
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub fn render_settings_view_with_storage(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    state: &AudioState,
    appearance: &mut AppearanceConfig,
    active_tab: &mut SettingsTab,
    ram: ProcessMemoryMb,
    gpu_adapter_name: &str,
    reset_scroll: bool,
    storage: Option<(&mut cache::Storage, &Path, &mut Option<String>)>,
) -> (ViewsActions, f32, Id, bool) {
    render_settings_view_with_downloads(
        ui,
        theme,
        state,
        appearance,
        active_tab,
        ram,
        gpu_adapter_name,
        reset_scroll,
        storage,
        None,
    )
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub fn render_settings_view_with_downloads(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    state: &AudioState,
    appearance: &mut AppearanceConfig,
    active_tab: &mut SettingsTab,
    ram: ProcessMemoryMb,
    gpu_adapter_name: &str,
    reset_scroll: bool,
    storage: Option<(&mut cache::Storage, &Path, &mut Option<String>)>,
    downloads: Option<&mut DownloadsUiState>,
) -> (ViewsActions, f32, Id, bool) {
    render_settings_view_with_mascot(
        ui,
        theme,
        state,
        appearance,
        active_tab,
        ram,
        gpu_adapter_name,
        reset_scroll,
        storage,
        downloads,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn render_settings_view_with_mascot(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    state: &AudioState,
    appearance: &mut AppearanceConfig,
    active_tab: &mut SettingsTab,
    ram: ProcessMemoryMb,
    gpu_adapter_name: &str,
    reset_scroll: bool,
    storage: Option<(&mut cache::Storage, &Path, &mut Option<String>)>,
    downloads: Option<&mut DownloadsUiState>,
    mascot: Option<&mut crate::ui::mascot::MascotEngine>,
) -> (ViewsActions, f32, Id, bool) {
    let mut actions = ViewsActions::default();
    let mut appearance_changed = false;
    let mascot_available = mascot.is_some();

    let salt = NavDestination::Settings.scroll_id_salt();
    let scroll_out = show_vertical_scroll(ui, salt, reset_scroll, |ui| {
        Frame::NONE
            .inner_margin(theme.content_margin())
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new(theme.tr("Cài đặt", "Settings"))
                        .font(theme.display(24.0))
                        .color(theme.on_surface),
                );
                ui.add_space(10.0);

                let pet_tab_active =
                    render_settings_tab_bar(ui, theme, active_tab, mascot_available);
                ui.add_space(16.0);

                let settings_since = arrive::group(ui, "settings_cards");

                if pet_tab_active {
                    if let Some(mascot) = mascot {
                        let panel_theme =
                            crate::ui::mascot::MascotPanelTheme::from_classic(theme);
                        arrive::item(ui, settings_since, 0, arrive::RISE, |ui| {
                            let _ = crate::ui::mascot::render_bong_pet_settings(
                                ui,
                                mascot,
                                &panel_theme,
                            );
                        });
                    }
                } else {
                    match *active_tab {
                        SettingsTab::Appearance => render_appearance_section(
                            ui,
                            theme,
                            appearance,
                            settings_since,
                            &mut appearance_changed,
                            &mut actions,
                        ),
                        SettingsTab::Audio => render_audio_tab(
                            ui,
                            theme,
                            state,
                            appearance,
                            settings_since,
                            &mut appearance_changed,
                            &mut actions,
                        ),
                        SettingsTab::Equalizer => render_equalizer_tab(
                            ui,
                            theme,
                            &mut appearance.audio_dsp,
                            settings_since,
                            &mut actions,
                        ),
                        SettingsTab::System => render_system_tab(
                            ui,
                            theme,
                            state,
                            appearance,
                            ram,
                            gpu_adapter_name,
                            settings_since,
                            storage,
                            downloads,
                            &mut appearance_changed,
                            &mut actions,
                        ),
                    }
                }

                let bottom_sp = theme.page_bottom_spacer();
                if bottom_sp > 0.0 {
                    ui.add_space(bottom_sp);
                }
            });
    });

    (
        actions,
        scroll_out.state.offset.y,
        scroll_out.id,
        appearance_changed,
    )
}

fn render_settings_tab_bar(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    active_tab: &mut SettingsTab,
    mascot_available: bool,
) -> bool {
    let pet_tab_id = Id::new("classic_settings_bong_pet_tab");
    let mut pet_tab_active = mascot_available
        && ui
            .ctx()
            .data_mut(|d| d.get_persisted::<bool>(pet_tab_id))
            .unwrap_or(false);
    let outer_radius = CornerRadius::same(theme.classic.chip_radius.saturating_add(4));
    let pill_radius = CornerRadius::same(theme.classic.chip_radius);
    let (active_fill, _, active_fg) = theme.chip(true);

    let paint_pill = |ui: &mut egui::Ui, label: &str, selected: bool| -> egui::Response {
        let font = if selected {
            theme.medium(13.0)
        } else {
            theme.ui_font(13.0)
        };
        let galley = ui
            .painter()
            .layout_no_wrap(label.to_owned(), font, Color32::PLACEHOLDER);
        let text_size = galley.size();
        let size = vec2(text_size.x + 28.0, theme.classic.chip_height);
        let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
        let hovered = resp.hovered();
        if hovered {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }

        let fill = if selected {
            active_fill
        } else if hovered {
            unorm_ink(theme.is_light, 0.09)
        } else {
            Color32::TRANSPARENT
        };
        let fg = if selected {
            active_fg
        } else if hovered {
            theme.on_surface
        } else {
            theme.on_surface_variant
        };

        if fill != Color32::TRANSPARENT {
            ui.painter().rect_filled(rect, pill_radius, fill);
        }
        let text_pos = pos2(
            rect.center().x - text_size.x * 0.5,
            rect.center().y - text_size.y * 0.5,
        );
        ui.painter().galley(text_pos, galley, fg);
        resp
    };

    Frame::new()
        .fill(unorm_ink(theme.is_light, 0.05))
        .stroke(Stroke::new(1.0_f32, unorm_ink(theme.is_light, 0.08)))
        .corner_radius(outer_radius)
        .inner_margin(Margin::same(4))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                for tab in SettingsTab::ALL {
                    let selected = !pet_tab_active && *active_tab == tab;
                    let resp = paint_pill(ui, i18n::settings_tab_label(theme.lang, tab), selected);
                    if resp.clicked() && !selected {
                        *active_tab = tab;
                        if pet_tab_active {
                            arrive::reset_group(ui.ctx(), "settings_cards");
                        }
                        pet_tab_active = false;
                        ui.ctx()
                            .data_mut(|d| d.insert_persisted(pet_tab_id, false));
                    }
                    if mascot_available && tab == SettingsTab::Appearance {
                        let pet_resp = paint_pill(ui, "Bông Pet", pet_tab_active);
                        if pet_resp.clicked() && !pet_tab_active {
                            pet_tab_active = true;
                            arrive::reset_group(ui.ctx(), "settings_cards");
                            ui.ctx()
                                .data_mut(|d| d.insert_persisted(pet_tab_id, true));
                        }
                    }
                }
            });
        });

    pet_tab_active
}

fn render_theme_family_header(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    cfg: &mut AppearanceConfig,
    changed: &mut bool,
) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
        ui.label(
            RichText::new(theme.tr("Hệ giao diện:", "UI Shell:"))
                .font(theme.medium(13.5))
                .color(theme.on_surface),
        );
        for fam in ThemeFamily::ALL {
            let target_ui = match fam {
                ThemeFamily::Classic => Some(UiFamily::Classic),
                ThemeFamily::M3e => Some(UiFamily::M3eExpressive),
                ThemeFamily::Rice => None,
            };
            let available = target_ui.is_some();
            let active = target_ui == Some(cfg.ui_family);
            let (fill, _, chip_fg) = theme.chip(active);
            let fg = if available { chip_fg } else { theme.text_faint };
            let label = match fam {
                ThemeFamily::Classic => fam.display_name().to_string(),
                ThemeFamily::M3e => UiFamily::M3eExpressive.display_name().to_string(),
                ThemeFamily::Rice => format!(
                    "{} • {}",
                    fam.display_name(),
                    theme.tr("Sắp ra mắt", "Coming soon")
                ),
            };
            let btn = egui::Button::new(RichText::new(label).font(theme.medium(12.0)).color(fg))
                .fill(fill)
                .stroke(Stroke::NONE)
                .min_size(vec2(0.0, 28.0))
                .corner_radius(CornerRadius::same(12));
            let resp = ui.add_enabled(available, btn);
            if available && resp.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            if let Some(next_ui) = target_ui {
                if resp.clicked() && !active {
                    cfg.ui_family = next_ui;
                    *changed = true;
                }
            }
        }
    });
}

fn render_appearance_section(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    cfg: &mut AppearanceConfig,
    settings_since: Option<f64>,
    changed: &mut bool,
    actions: &mut ViewsActions,
) {
    ui.label(
        RichText::new(theme.tr("Giao diện & Chủ đề", "Appearance & Theme"))
            .font(theme.semibold(17.0))
            .color(theme.on_surface),
    );
    ui.add_space(8.0);

    arrive::item(ui, settings_since, 0, arrive::RISE, |ui| {
        classic_section_card(ui, theme, |ui| {
            render_theme_family_header(ui, theme, cfg, changed);
            ui.add_space(12.0);

            let avail_w = ui.available_width();
            let split_hdr = avail_w >= 680.0;
            if split_hdr {
                let half = ((avail_w - 16.0) * 0.5).max(220.0);
                ui.horizontal_top(|ui| {
                    ui.allocate_ui_with_layout(
                        vec2(half, 0.0),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_width(half);
                            render_theme_mode_selector(ui, theme, cfg, changed);
                        },
                    );
                    ui.add_space(16.0);
                    ui.allocate_ui_with_layout(
                        vec2(half, 0.0),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_width(half);
                            render_accent_source_selector(ui, theme, cfg, changed);
                        },
                    );
                });
            } else {
                render_theme_mode_selector(ui, theme, cfg, changed);
                ui.add_space(10.0);
                render_accent_source_selector(ui, theme, cfg, changed);
            }

            if cfg.accent_source == AccentSource::Custom {
                ui.add_space(10.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                    ui.label(
                        RichText::new(theme.tr("Màu tùy chỉnh:", "Custom color:"))
                            .font(theme.regular(12.5))
                            .color(theme.on_surface_variant),
                    );
                    for swatch in ACCENT_SWATCHES {
                        let col = Color32::from_rgb(swatch[0], swatch[1], swatch[2]);
                        let active = cfg.custom_accent == swatch;
                        let (r, resp) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::click());
                        if resp.hovered() {
                            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                        }
                        ui.painter().circle_filled(r.center(), 9.0, col);
                        if active {
                            ui.painter().circle_stroke(
                                r.center(),
                                10.5,
                                Stroke::new(2.0_f32, theme.on_surface),
                            );
                        }
                        if resp.clicked() {
                            cfg.custom_accent = swatch;
                            *changed = true;
                        }
                    }
                    if ui.color_edit_button_srgb(&mut cfg.custom_accent).changed() {
                        *changed = true;
                    }
                });
            }

            ui.add_space(10.0);
            if toggle_row(
                ui,
                theme,
                "accent_controls_toggle",
                theme.tr("Nút điều khiển theo màu nhấn", "Accent-tinted playback controls"),
                theme.tr(
                    "Tô màu nhấn cho nút Phát/Tạm dừng và các nút kích hoạt.",
                    "Tint Play/Pause and active transport buttons with the accent color.",
                ),
                cfg.accent_controls,
            ) {
                cfg.accent_controls = !cfg.accent_controls;
                *changed = true;
            }

            ui.add_space(14.0);
            ui.label(
                RichText::new(theme.tr("Classic Presets (5 mẫu)", "Classic Presets (5 styles)"))
                    .font(theme.semibold(14.0))
                    .color(theme.on_surface),
            );
            ui.add_space(8.0);

            render_preset_grid(ui, theme, cfg, changed);
        });
    });
    ui.add_space(SECTION_GAP_Y);

    arrive::item(ui, settings_since, 1, arrive::RISE, |ui| {
        classic_section_card(ui, theme, |ui| {
            ui.label(
                RichText::new(theme.tr("Giao diện & Hiển thị", "Interface & Display"))
                    .font(theme.semibold(15.0))
                    .color(theme.on_surface),
            );
            ui.add_space(10.0);

            let avail_w = ui.available_width();
            let two_cols = avail_w >= 680.0;
            if two_cols {
                let col_w = ((avail_w - COLUMN_GAP_X) * 0.5).max(240.0);
                ui.horizontal_top(|ui| {
                    ui.allocate_ui_with_layout(
                        vec2(col_w, 0.0),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_width(col_w);
                            render_display_toggles_col(ui, theme, cfg, changed, actions);
                        },
                    );
                    ui.add_space(COLUMN_GAP_X);
                    ui.allocate_ui_with_layout(
                        vec2(col_w, 0.0),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_width(col_w);
                            render_display_sliders_col(ui, theme, cfg, changed);
                        },
                    );
                });
            } else {
                render_display_toggles_col(ui, theme, cfg, changed, actions);
                ui.add_space(12.0);
                render_display_sliders_col(ui, theme, cfg, changed);
            }
        });
    });
}

fn render_theme_mode_selector(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    cfg: &mut AppearanceConfig,
    changed: &mut bool,
) {
    ui.label(
        RichText::new(theme.tr("Chế độ màu", "Color mode"))
            .font(theme.medium(13.5))
            .color(theme.on_surface),
    );
    ui.add_space(6.0);
    let modes = [
        (ThemeMode::System, theme.tr("Theo hệ thống", "System")),
        (ThemeMode::Light, theme.tr("Sáng", "Light")),
        (ThemeMode::Dark, theme.tr("Tối", "Dark")),
    ];
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
        for (mode, label) in modes {
            if chip_option(ui, theme, label, cfg.theme_mode == mode) {
                cfg.theme_mode = mode;
                *changed = true;
            }
        }
    });
}

fn render_accent_source_selector(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    cfg: &mut AppearanceConfig,
    changed: &mut bool,
) {
    ui.label(
        RichText::new(theme.tr("Màu nhấn", "Accent color"))
            .font(theme.medium(13.5))
            .color(theme.on_surface),
    );
    ui.add_space(6.0);
    let sources = [
        (AccentSource::Cover, theme.tr("Theo ảnh bìa", "From cover")),
        (AccentSource::Preset, theme.tr("Mặc định theme", "Preset default")),
        (AccentSource::Custom, theme.tr("Tùy chỉnh", "Custom")),
    ];
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
        for (src, label) in sources {
            if chip_option(ui, theme, label, cfg.accent_source == src) {
                cfg.accent_source = src;
                *changed = true;
            }
        }
    });
}

pub(crate) fn render_preset_grid(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    cfg: &mut AppearanceConfig,
    changed: &mut bool,
) {
    let (cols, card_w, gap) = preset_grid_layout(ui.available_width());
    for row_presets in PresetId::ALL.chunks(cols) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = vec2(gap, gap);
            for &preset_id in row_presets {
                render_preset_card(ui, theme, cfg, preset_id, card_w, changed);
            }
        });
        ui.add_space(gap);
    }
}

fn render_preset_card(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    cfg: &mut AppearanceConfig,
    preset_id: PresetId,
    card_w: f32,
    changed: &mut bool,
) {
    let spec = preset_id.spec();
    let selected = cfg.preset == preset_id;
    let preview_h = 84.0_f32;
    let card_h = PRESET_CARD_H;

    let (card_rect, resp) = ui.allocate_exact_size(vec2(card_w, card_h), Sense::click());
    let hovered = resp.hovered();
    if hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let bg = if selected {
        theme.surface_container_highest
    } else if hovered {
        theme.surface_container_high
    } else {
        theme.surface_container_low
    };
    let border = if selected {
        Stroke::new(2.0_f32, theme.primary)
    } else if hovered {
        Stroke::new(1.0_f32, unorm_ink(theme.is_light, 0.18))
    } else {
        Stroke::new(1.0_f32, unorm_ink(theme.is_light, 0.08))
    };

    let p = ui.painter().with_clip_rect(card_rect);
    p.rect(
        card_rect,
        CornerRadius::same(14),
        bg,
        border,
        StrokeKind::Inside,
    );

    let preview_rect = Rect::from_min_size(
        card_rect.min + vec2(8.0, 8.0),
        vec2((card_w - 16.0).max(60.0), preview_h),
    );
    let preview_bg = if theme.is_light {
        spec.resolved_solid_light()
    } else {
        spec.solid_dark
    };
    let raw_preview_accent = match spec.accent {
        AccentMode::Cover | AccentMode::System => spec.preset_idle_accent(FLUENT_FALLBACK_ACCENT),
        AccentMode::Fixed(c) => {
            if theme.is_light && c == Color32::WHITE {
                Color32::from_rgb(36, 36, 42)
            } else {
                c
            }
        }
    };
    let p_r = CornerRadius::same(spec.card_radius.min(12));
    p.rect_filled(preview_rect, p_r, preview_bg);

    if spec.cover_on_pages(false) {
        p.circle_filled(
            pos2(preview_rect.left() + 26.0, preview_rect.top() + 22.0),
            24.0,
            raw_preview_accent.gamma_multiply(0.14),
        );
    }

    let sb_w = 24.0_f32;
    let sb_h = if spec.player_bar_floating {
        preview_h
    } else {
        preview_h - 18.0
    };
    let sb_rect = Rect::from_min_size(preview_rect.min, vec2(sb_w, sb_h));
    let sb_fill = match spec.sidebar {
        SidebarStyle::Transparent => Color32::TRANSPARENT,
        SidebarStyle::Solid => {
            if theme.is_light {
                unorm_black(0.08)
            } else {
                Color32::from_rgb(5, 5, 5)
            }
        }
        SidebarStyle::Glass => {
            if theme.is_light {
                unorm_black(0.05)
            } else {
                unorm_white(0.06)
            }
        }
    };
    p.rect_filled(
        sb_rect,
        CornerRadius {
            nw: p_r.nw,
            ..Default::default()
        },
        sb_fill,
    );
    if spec.sidebar == SidebarStyle::Transparent {
        p.line_segment(
            [sb_rect.right_top(), sb_rect.right_bottom()],
            Stroke::new(1.0_f32, unorm_ink(theme.is_light, 0.08)),
        );
    }
    let nav_pill = Rect::from_min_size(sb_rect.min + vec2(4.0, 12.0), vec2(sb_w - 8.0, 7.0));
    match spec.nav_style {
        NavStyle::Pill => {
            p.rect_filled(nav_pill, CornerRadius::same(3), unorm_ink(theme.is_light, 0.16));
        }
        NavStyle::Inverse => {
            p.rect_filled(nav_pill, CornerRadius::same(2), unorm_ink(theme.is_light, 0.85));
        }
        NavStyle::LeftBar => {
            p.rect_filled(nav_pill, CornerRadius::same(2), unorm_ink(theme.is_light, 0.14));
            p.rect_filled(
                Rect::from_min_size(nav_pill.min + vec2(-1.0, 1.0), vec2(2.0, 5.0)),
                CornerRadius::same(1),
                raw_preview_accent,
            );
        }
    }

    let body_left = sb_rect.right() + 8.0;
    p.rect_filled(
        Rect::from_min_size(pos2(body_left, preview_rect.top() + 6.0), vec2(46.0, 8.0)),
        CornerRadius::same((spec.search_radius / 5).max(2)),
        unorm_ink(theme.is_light, 0.12),
    );
    let art_center = pos2(body_left + 16.0, preview_rect.top() + 34.0);
    let cr = (spec.cover_radius / 3).clamp(2, 8);
    p.rect_filled(
        Rect::from_center_size(art_center, vec2(22.0, 22.0)),
        CornerRadius::same(cr),
        raw_preview_accent.gamma_multiply(0.80),
    );
    p.rect_filled(
        Rect::from_min_size(pos2(body_left + 32.0, preview_rect.top() + 23.0), vec2(22.0, 22.0)),
        CornerRadius::same(cr),
        unorm_ink(theme.is_light, 0.14),
    );

    let bar_h = if spec.bar_height <= 64.0 {
        15.0
    } else if spec.bar_height >= 88.0 {
        22.0
    } else {
        18.0
    };
    let bar_rect = if spec.player_bar_floating {
        let inset_x = if spec.bar_max_px.is_some() { 10.0 } else { 6.0 };
        Rect::from_min_max(
            pos2(preview_rect.left() + inset_x, preview_rect.bottom() - bar_h - 3.0),
            pos2(preview_rect.right() - inset_x, preview_rect.bottom() - 3.0),
        )
    } else {
        Rect::from_min_max(
            pos2(preview_rect.left(), preview_rect.bottom() - bar_h),
            preview_rect.max,
        )
    };
    let bar_col = if spec.bar_alpha <= 0.01 {
        Color32::TRANSPARENT
    } else {
        spec.bar_color
            .filter(|_| !theme.is_light)
            .unwrap_or(if theme.is_light {
                Color32::WHITE
            } else {
                unorm_black(0.60)
            })
    };
    let bar_r = if spec.player_bar_floating {
        if spec.bar_radius >= 30 {
            CornerRadius::same(8)
        } else {
            CornerRadius::same((spec.bar_radius / 3).clamp(2, 6))
        }
    } else {
        CornerRadius {
            sw: p_r.sw,
            se: p_r.se,
            ..Default::default()
        }
    };
    p.rect_filled(bar_rect, bar_r, bar_col);
    if spec.bar_border && spec.player_bar_floating {
        p.rect_stroke(
            bar_rect,
            bar_r,
            Stroke::new(0.8_f32, unorm_ink(theme.is_light, 0.16)),
            StrokeKind::Inside,
        );
    } else if spec.bar_border {
        p.line_segment(
            [bar_rect.left_top(), bar_rect.right_top()],
            Stroke::new(1.0_f32, unorm_ink(theme.is_light, 0.20)),
        );
    }

    let prog_h = if spec.progress_px >= 6.0 { 3.0 } else { 1.8 };
    let prog_col = match spec.progress_color {
        Some(c) if theme.is_light && crate::ui::color::relative_luminance(c) > 0.72 => TEXT_LIGHT,
        Some(c) => c,
        None => raw_preview_accent,
    };
    let prog_inset = if spec.progress_inset > 1.0 {
        10.0
    } else if spec.player_bar_floating {
        4.0
    } else {
        2.0
    };
    match spec.progress_placement {
        ProgressPlacement::TopEdge => {
            p.rect_filled(
                Rect::from_min_size(
                    pos2(bar_rect.left() + prog_inset, bar_rect.top()),
                    vec2((bar_rect.width() - prog_inset * 2.0) * 0.62, prog_h),
                ),
                CornerRadius::same(1),
                prog_col,
            );
        }
        ProgressPlacement::BottomEdge => {
            p.rect_filled(
                Rect::from_min_size(
                    pos2(bar_rect.left() + prog_inset, bar_rect.bottom() - prog_h),
                    vec2((bar_rect.width() - prog_inset * 2.0) * 0.62, prog_h),
                ),
                CornerRadius::same(1),
                prog_col,
            );
        }
        ProgressPlacement::AboveTransport => {
            p.rect_filled(
                Rect::from_center_size(
                    pos2(bar_rect.center().x, bar_rect.top() + 5.0),
                    vec2(bar_rect.width() * 0.44, 2.2),
                ),
                CornerRadius::same(1),
                prog_col,
            );
        }
    }

    let play_pos = match spec.bar_layout {
        BarLayout::Standard => pos2(bar_rect.center().x, bar_rect.center().y + 1.0),
        BarLayout::SongMiddle => pos2(bar_rect.left() + 18.0, bar_rect.center().y),
        BarLayout::SongLeft => pos2(bar_rect.center().x, bar_rect.bottom() - 6.0),
    };
    match spec.play_button {
        PlayButtonStyle::Filled => {
            p.circle_filled(play_pos, 3.8, raw_preview_accent);
        }
        PlayButtonStyle::Bare => {
            p.circle_filled(play_pos, 2.4, raw_preview_accent);
        }
    }
    match spec.bar_layout {
        BarLayout::SongMiddle => {
            p.rect_filled(
                Rect::from_center_size(bar_rect.center(), vec2(34.0, 5.0)),
                CornerRadius::same(2),
                unorm_ink(theme.is_light, 0.30),
            );
        }
        BarLayout::SongLeft => {
            p.rect_filled(
                Rect::from_min_size(bar_rect.min + vec2(4.0, 4.0), vec2(12.0, bar_rect.height() - 8.0)),
                CornerRadius::same(2),
                raw_preview_accent.gamma_multiply(0.75),
            );
        }
        BarLayout::Standard => {}
    }

    let text_w = card_w - 20.0;
    let title_col = if selected { theme.primary } else { theme.on_surface };
    let title = p.layout(
        preset_id.display_name().to_owned(),
        theme.semibold(13.0),
        title_col,
        text_w,
    );
    let title_pos = pos2(card_rect.left() + 10.0, preview_rect.bottom() + 8.0);
    let title_h = title.size().y;
    p.galley(title_pos, title, title_col);
    let mut blurb = egui::text::LayoutJob::simple(
        i18n::preset_blurb(theme.lang, preset_id).to_owned(),
        theme.regular(11.0),
        theme.on_surface_variant,
        text_w,
    );
    blurb.wrap.max_rows = 3;
    let blurb = p.layout_job(blurb);
    p.galley(
        pos2(title_pos.x, title_pos.y + title_h + 3.0),
        blurb,
        theme.on_surface_variant,
    );

    if resp.clicked() && !selected {
        cfg.preset = preset_id;
        cfg.accent_controls = spec.accent_controls_default;
        *changed = true;
    }
}

fn render_display_toggles_col(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    cfg: &mut AppearanceConfig,
    changed: &mut bool,
    actions: &mut ViewsActions,
) {
    if toggle_row(
        ui,
        theme,
        "classic_titlebar_toggle",
        theme.tr("Thanh tiêu đề cổ điển", "Classic titlebar"),
        theme.tr(
            "Dùng 3 nút cửa sổ phẳng 46px góc phải và nút thu gọn tròn.",
            "Use 46px flat window controls in the top-right corner.",
        ),
        cfg.classic_titlebar,
    ) {
        cfg.classic_titlebar = !cfg.classic_titlebar;
        *changed = true;
    }
    ui.add_space(10.0);

    if toggle_row(
        ui,
        theme,
        "centered_search_toggle",
        theme.tr("Căn giữa thanh tìm kiếm", "Center search bar"),
        theme.tr(
            "Đặt thanh tìm kiếm ở chính giữa thanh tiêu đề trên cùng.",
            "Place the search bar centered in the top header bar.",
        ),
        cfg.centered_search_bar,
    ) {
        cfg.centered_search_bar = !cfg.centered_search_bar;
        *changed = true;
    }
    ui.add_space(10.0);

    if toggle_row(
        ui,
        theme,
        "smooth_scroll_toggle",
        theme.tr("Cuộn mượt", "Smooth scrolling"),
        theme.tr(
            "Nội suy mượt cho con lăn chuột và đà trượt touchpad.",
            "Smooth interpolation for mouse wheel and touchpad momentum.",
        ),
        cfg.smooth_scroll,
    ) {
        cfg.smooth_scroll = !cfg.smooth_scroll;
        *changed = true;
    }
    ui.add_space(10.0);

    if toggle_row(
        ui,
        theme,
        "seek_knob_toggle",
        theme.tr("Luôn hiện núm thanh tiến trình", "Always show seek knob"),
        theme.tr(
            "Giữ chấm tròn tua nhạc luôn hiển thị kể cả khi không di chuột.",
            "Keep the seek handle visible even when not hovering.",
        ),
        cfg.seek_knob_always,
    ) {
        cfg.seek_knob_always = !cfg.seek_knob_always;
        *changed = true;
    }
    ui.add_space(10.0);

    if toggle_row(
        ui,
        theme,
        "glass_on_toggle",
        theme.tr("Hiệu ứng kính mờ", "Frosted glass"),
        theme.tr(
            "Làm mờ trong suốt thanh bên và thanh điều khiển phát nhạc.",
            "Apply translucent glass blur to sidebar and player bar.",
        ),
        cfg.glass_on,
    ) {
        cfg.glass_on = !cfg.glass_on;
        *changed = true;
    }
    ui.add_space(10.0);

    if toggle_row(
        ui,
        theme,
        "dim_bright_toggle",
        theme.tr("Làm tối ảnh bìa quá sáng", "Dim bright cover art"),
        theme.tr(
            "Tự động giảm chói màu nền từ ảnh bìa để giữ chữ luôn rõ nét.",
            "Automatically soften bright cover backdrops to keep text legible.",
        ),
        cfg.dim_bright,
    ) {
        cfg.dim_bright = !cfg.dim_bright;
        *changed = true;
    }
    ui.add_space(10.0);

    if toggle_row(
        ui,
        theme,
        "sync_page_bg_toggle",
        theme.tr("Đồng bộ màu nền ở trang chính", "Sync backdrop on main pages"),
        theme.tr(
            "Phủ nhẹ màu sắc từ ảnh bìa lên các trang chính (mặc định chỉ áp dụng ở Đang phát).",
            "Tint main pages with cover art colors (default: Now Playing only).",
        ),
        cfg.sync_page_bg,
    ) {
        cfg.sync_page_bg = !cfg.sync_page_bg;
        *changed = true;
    }
    ui.add_space(10.0);

    if toggle_row(
        ui,
        theme,
        "flat_bg_toggle",
        theme.tr("Nền phẳng 1 màu", "Flat solid background"),
        theme.tr(
            "Tắt dải màu từ ảnh bìa và dùng một màu nền đồng nhất.",
            "Disable cover gradients and use a single flat background color.",
        ),
        cfg.flat_bg,
    ) {
        cfg.flat_bg = !cfg.flat_bg;
        *changed = true;
    }

    if cfg.flat_bg {
        ui.add_space(8.0);
        let mut flat_rgb = cfg.flat_color.unwrap_or([
            theme.surface.r(),
            theme.surface.g(),
            theme.surface.b(),
        ]);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
            ui.label(
                RichText::new(theme.tr("Màu nền phẳng:", "Flat color:"))
                    .font(theme.regular(12.0))
                    .color(theme.on_surface_variant),
            );
            for sw in FLAT_SWATCHES {
                let col = Color32::from_rgb(sw[0], sw[1], sw[2]);
                let active = cfg.flat_color == Some(sw);
                let (r, resp) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::click());
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }
                ui.painter().circle_filled(r.center(), 8.0, col);
                ui.painter().circle_stroke(
                    r.center(),
                    8.5,
                    Stroke::new(
                        if active { 2.0_f32 } else { 1.0_f32 },
                        if active {
                            theme.primary
                        } else {
                            unorm_ink(theme.is_light, 0.24)
                        },
                    ),
                );
                if resp.clicked() {
                    cfg.flat_color = Some(sw);
                    *changed = true;
                }
            }
            if ui.color_edit_button_srgb(&mut flat_rgb).changed() {
                cfg.flat_color = Some(flat_rgb);
                *changed = true;
            }
        });
    }

    ui.add_space(10.0);

    if toggle_row(
        ui,
        theme,
        "bong_settings_taskbar_thumbbar",
        theme.tr("Nút điều khiển trên Taskbar", "Taskbar playback buttons"),
        theme.tr(
            "Hiện nút Trước / Phát-Dừng / Tiếp trên thanh tác vụ Windows.",
            "Show Prev / Play-Pause / Next buttons in Windows Taskbar preview.",
        ),
        cfg.audio_dsp.taskbar_thumbbar,
    ) {
        cfg.audio_dsp.taskbar_thumbbar = !cfg.audio_dsp.taskbar_thumbbar;
        actions.save_dsp_config = true;
    }
}

fn render_display_sliders_col(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    cfg: &mut AppearanceConfig,
    changed: &mut bool,
) {
    if toggle_row(
        ui,
        theme,
        "anim_bg_toggle",
        theme.tr("Nền chuyển động nhẹ", "Animated backdrop"),
        theme.tr(
            "Các vùng màu dịu nhẹ trôi chậm khi đang phát (0% CPU khi tạm dừng).",
            "Subtle drifting color clouds while playing (0% CPU when paused).",
        ),
        cfg.anim_bg,
    ) {
        cfg.anim_bg = !cfg.anim_bg;
        *changed = true;
    }
    ui.add_space(10.0);

    let mut bg_speed_pct = (cfg.bg_speed * 100.0).round();
    if stepped_percent_slider(
        ui,
        theme,
        "bong_settings_bg_speed",
        theme.tr("Tốc độ nền", "Backdrop speed"),
        &mut bg_speed_pct,
        0.0..=200.0,
        10.0,
    ) {
        cfg.bg_speed = (bg_speed_pct / 100.0).clamp(0.0, 2.0);
        *changed = true;
    }
    ui.add_space(10.0);

    let mut bg_bright_pct = (cfg.bg_brightness * 100.0).round();
    if stepped_percent_slider(
        ui,
        theme,
        "bong_settings_bg_brightness",
        theme.tr("Độ sáng nền", "Backdrop brightness"),
        &mut bg_bright_pct,
        20.0..=150.0,
        10.0,
    ) {
        cfg.bg_brightness = (bg_bright_pct / 100.0).clamp(0.2, 1.5);
        *changed = true;
    }
    ui.add_space(12.0);

    ui.label(
        RichText::new(theme.tr("Font chữ", "Font family"))
            .font(theme.medium(13.5))
            .color(theme.on_surface),
    );
    ui.add_space(6.0);
    let font_opts = [
        (FontChoice::Preset, theme.tr("Theo preset", "Preset default")),
        (FontChoice::Inter, "Inter"),
        (FontChoice::SegoeUi, "Segoe UI"),
    ];
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
        for (choice, label) in font_opts {
            if chip_option(ui, theme, label, cfg.font_choice == choice) {
                cfg.font_choice = choice;
                *changed = true;
            }
        }
    });
    ui.add_space(12.0);

    ui.label(
        RichText::new(theme.tr("Ngôn ngữ", "Language"))
            .font(theme.medium(13.5))
            .color(theme.on_surface),
    );
    ui.add_space(6.0);
    let lang_opts = [
        (AppLanguage::Vi, "Tiếng Việt"),
        (AppLanguage::En, "English"),
    ];
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
        for (lang, label) in lang_opts {
            if chip_option(ui, theme, label, cfg.language == lang) {
                cfg.language = lang;
                *changed = true;
            }
        }
    });
    ui.add_space(12.0);

    let mut zoom_pct = (cfg.ui_zoom * 100.0).round();
    if stepped_percent_slider(
        ui,
        theme,
        "bong_settings_ui_zoom",
        theme.tr("Tỷ lệ giao diện (Ctrl + / - / 0)", "UI Scale (Ctrl + / - / 0)"),
        &mut zoom_pct,
        80.0..=150.0,
        5.0,
    ) {
        cfg.ui_zoom = (zoom_pct / 100.0).clamp(0.8, 1.5);
        *changed = true;
    }
    ui.add_space(10.0);

    let mut anim_pct = (cfg.anim_speed * 100.0).round();
    if stepped_percent_slider(
        ui,
        theme,
        "bong_settings_anim_speed",
        theme.tr("Tốc độ hiệu ứng", "Animation speed"),
        &mut anim_pct,
        0.0..=200.0,
        25.0,
    ) {
        cfg.anim_speed = (anim_pct / 100.0).clamp(0.0, 2.0);
        *changed = true;
    }
}

fn stepped_percent_slider(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    id_salt: &str,
    label: &str,
    pct_val: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    step: f32,
) -> bool {
    ui.label(
        RichText::new(label)
            .font(theme.medium(13.0))
            .color(theme.on_surface),
    );
    ui.add_space(2.0);
    let mut changed = false;
    ui.horizontal(|ui| {
        let slider_w = (ui.available_width() - 62.0).clamp(110.0, 280.0);
        if paint_slim_slider(
            ui,
            Id::new(id_salt),
            pct_val,
            range.clone(),
            slider_w,
            theme,
        )
        .changed()
        {
            *pct_val = ((*pct_val / step).round() * step).clamp(*range.start(), *range.end());
            changed = true;
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(
                RichText::new(format!("{:.0}%", *pct_val))
                    .font(theme.mono(12.5))
                    .color(theme.primary),
            );
        });
    });
    changed
}

fn chip_option(ui: &mut egui::Ui, theme: &BongTheme, label: &str, selected: bool) -> bool {
    let (fill, _, fg) = theme.chip(selected);
    let btn = egui::Button::new(RichText::new(label).font(theme.medium(12.5)).color(fg))
        .fill(fill)
        .stroke(Stroke::NONE)
        .min_size(vec2(0.0, 30.0))
        .corner_radius(CornerRadius::same(12));
    let resp = ui.add(btn);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    resp.clicked() && !selected
}

fn toggle_row(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    id_salt: &str,
    title: &str,
    subtitle: &str,
    value: bool,
) -> bool {
    let mut toggled = false;
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.set_max_width((ui.available_width() - 56.0).max(120.0));
            ui.label(
                RichText::new(title)
                    .font(theme.medium(13.5))
                    .color(theme.on_surface),
            );
            ui.label(
                RichText::new(subtitle)
                    .font(theme.regular(11.5))
                    .color(theme.on_surface_variant),
            );
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let (rect, resp) = ui.allocate_exact_size(vec2(42.0, 24.0), Sense::click());
            if resp.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            let anim_t = anim_bool_timed(
                ui.ctx(),
                Id::new(id_salt),
                value,
                theme.scaled_anim_secs(0.14),
            );
            let track_fill = if value {
                theme.primary
            } else if resp.hovered() {
                unorm_ink(theme.is_light, 0.18)
            } else {
                unorm_ink(theme.is_light, 0.12)
            };
            ui.painter()
                .rect_filled(rect, CornerRadius::same(12), track_fill);
            let knob_x = rect.left() + 12.0 + anim_t * 18.0;
            let knob_col = if value {
                theme.on_primary
            } else {
                unorm_ink(theme.is_light, 0.72)
            };
            ui.painter()
                .circle_filled(pos2(knob_x, rect.center().y), 8.5, knob_col);
            if resp.clicked() {
                toggled = true;
            }
        });
    });
    toggled
}

fn render_audio_tab(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    state: &AudioState,
    cfg: &mut AppearanceConfig,
    settings_since: Option<f64>,
    appearance_changed: &mut bool,
    actions: &mut ViewsActions,
) {
    let avail_w = ui.available_width();
    if avail_w >= 720.0 {
        let col_w = ((avail_w - COLUMN_GAP_X) * 0.5).max(260.0);
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(vec2(col_w, 0.0), Layout::top_down(Align::Min), |ui| {
                ui.set_width(col_w);
                render_audio_playback_card(
                    ui,
                    theme,
                    state,
                    cfg,
                    settings_since,
                    appearance_changed,
                    actions,
                );
            });
            ui.add_space(COLUMN_GAP_X);
            ui.allocate_ui_with_layout(vec2(col_w, 0.0), Layout::top_down(Align::Min), |ui| {
                ui.set_width(col_w);
                render_audio_dsp_card(ui, theme, &mut cfg.audio_dsp, settings_since, actions);
            });
        });
    } else {
        render_audio_playback_card(
            ui,
            theme,
            state,
            cfg,
            settings_since,
            appearance_changed,
            actions,
        );
        ui.add_space(SECTION_GAP_Y);
        render_audio_dsp_card(ui, theme, &mut cfg.audio_dsp, settings_since, actions);
    }
}

fn render_audio_playback_card(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    state: &AudioState,
    cfg: &mut AppearanceConfig,
    settings_since: Option<f64>,
    appearance_changed: &mut bool,
    actions: &mut ViewsActions,
) {
    ui.label(
        RichText::new(theme.tr("Phát lại & Chuyển bài", "Playback & Crossfade"))
            .font(theme.semibold(16.0))
            .color(theme.on_surface),
    );
    ui.add_space(8.0);

    arrive::item(ui, settings_since, 0, arrive::RISE, |ui| {
        classic_section_card(ui, theme, |ui| {
            ui.label(
                RichText::new(theme.tr("Auto-Mix mặc định", "Default Auto-Mix"))
                    .font(theme.medium(14.0))
                    .color(theme.on_surface),
            );
            ui.label(
                RichText::new(theme.tr(
                    "Thời lượng chồng âm giữa hai bài hát (0 - 20s).",
                    "Crossfade overlap duration between tracks (0 - 20s).",
                ))
                .font(theme.regular(12.0))
                .color(theme.on_surface_variant),
            );
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let mut display_ms = state.crossfade_ms.min(MAX_CROSSFADE_MS);
                let mut xfade_f = display_ms as f32;
                let slider_w = (ui.available_width() - 78.0).clamp(110.0, 260.0);
                if paint_slim_slider(
                    ui,
                    Id::new("bong_settings_xfade_slider"),
                    &mut xfade_f,
                    0.0..=(MAX_CROSSFADE_MS as f32),
                    slider_w,
                    theme,
                )
                .changed()
                {
                    let snapped = ((xfade_f / 100.0).round() as u32)
                        .saturating_mul(100)
                        .min(MAX_CROSSFADE_MS);
                    display_ms = snapped;
                    actions.set_crossfade_ms = Some(snapped);
                }
                let display_text = format_crossfade_ms(display_ms);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(display_text)
                            .font(theme.mono(12.5))
                            .color(theme.primary),
                    );
                });
            });

            hairline_divider(ui, theme);

            ui.label(
                RichText::new(theme.tr("Kiểu chuyển tiếp", "Crossfade curve"))
                    .font(theme.medium(14.0))
                    .color(theme.on_surface),
            );
            ui.label(
                RichText::new(theme.tr(
                    "Chọn đường cong gain & bộ lọc tần số khi chuyển bài tự động.",
                    "Choose the gain curve & frequency filter for automatic transitions.",
                ))
                .font(theme.regular(12.0))
                .color(theme.on_surface_variant),
            );
            ui.add_space(6.0);

            let styles = [
                (CrossfadeStyle::AutoDj, "Auto DJ", "LR4 230 Hz"),
                (
                    CrossfadeStyle::Smooth,
                    "Smooth",
                    theme.tr("S-Curve êm", "Soft S-Curve"),
                ),
                (
                    CrossfadeStyle::Linear,
                    "Linear",
                    theme.tr("Tuyến tính", "Linear fade"),
                ),
            ];
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                for (style, title, hint) in styles {
                    let selected = state.crossfade_style == style;
                    let fill = if selected {
                        theme.primary_container
                    } else {
                        unorm_ink(theme.is_light, 0.06)
                    };
                    let fg = if selected {
                        theme.on_primary_container
                    } else {
                        theme.on_surface
                    };
                    let sub_fg = if selected {
                        theme.on_primary_container.gamma_multiply(0.85)
                    } else {
                        theme.on_surface_variant
                    };

                    let desired = vec2(112.0, 44.0);
                    let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());
                    let hovered = resp.hovered();
                    if hovered {
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                    }
                    let bg = if selected {
                        if hovered {
                            fill.linear_multiply(1.08)
                        } else {
                            fill
                        }
                    } else if hovered {
                        unorm_ink(theme.is_light, 0.11)
                    } else {
                        fill
                    };
                    ui.painter().rect_filled(rect, CornerRadius::same(12), bg);
                    ui.painter().text(
                        rect.center() + vec2(0.0, -7.0),
                        egui::Align2::CENTER_CENTER,
                        title,
                        theme.medium(13.0),
                        fg,
                    );
                    ui.painter().text(
                        rect.center() + vec2(0.0, 9.0),
                        egui::Align2::CENTER_CENTER,
                        hint,
                        theme.regular(10.5),
                        sub_fg,
                    );
                    if resp.clicked() && !selected {
                        actions.set_crossfade_style = Some(style);
                    }
                }
            });

            hairline_divider(ui, theme);

            ui.label(
                RichText::new(theme.tr("Âm lượng tổng", "Master volume"))
                    .font(theme.medium(14.0))
                    .color(theme.on_surface),
            );
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                let mut vol = (state.volume * 100.0).round();
                let slider_w = (ui.available_width() - 62.0).clamp(110.0, 260.0);
                if paint_slim_slider(
                    ui,
                    Id::new("bong_settings_vol_slider"),
                    &mut vol,
                    0.0..=100.0,
                    slider_w,
                    theme,
                )
                .changed()
                {
                    actions.set_volume = Some((vol / 100.0).clamp(0.0, 1.0));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{vol:.0}%"))
                            .font(theme.mono(12.5))
                            .color(theme.on_surface),
                    );
                });
            });

            ui.add_space(10.0);

            if render_auto_vibe_row(
                ui,
                "bong_settings_auto_vibe",
                None,
                state.auto_radio_enabled,
                Some(theme.tr(
                    "Tự động nối bài liên quan khi sắp hết hàng đợi.",
                    "Automatically append related tracks near the end of the queue.",
                )),
                theme,
            ) {
                actions.set_auto_radio_enabled = Some(!state.auto_radio_enabled);
            }

            ui.add_space(10.0);

            if toggle_row(
                ui,
                theme,
                "bong_settings_instant_pause",
                theme.tr("Tạm dừng tức thì", "Instant pause"),
                theme.tr(
                    "Tắt hiệu ứng nhỏ dần 200 ms khi tạm dừng và phát tiếp.",
                    "Disable the 200 ms fade ramp when pausing and resuming.",
                ),
                state.instant_pause,
            ) {
                actions.set_instant_pause = Some(!state.instant_pause);
            }

            hairline_divider(ui, theme);

            ui.label(
                RichText::new(theme.tr("Bước âm lượng", "Volume step"))
                    .font(theme.medium(14.0))
                    .color(theme.on_surface),
            );
            ui.label(
                RichText::new(theme.tr(
                    "Mức thay đổi khi cuộn chuột trên âm lượng hoặc ảnh bìa.",
                    "Step size when scrolling the mouse wheel over volume or artwork.",
                ))
                .font(theme.regular(12.0))
                .color(theme.on_surface_variant),
            );
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                for step in volume_wheel::STEPS {
                    let label = format!("{step}%");
                    if chip_option(ui, theme, &label, cfg.volume_step == step) {
                        cfg.volume_step = step;
                        *appearance_changed = true;
                    }
                }
            });
        });
    });
}

fn render_audio_dsp_card(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    dsp: &mut AudioDspConfig,
    settings_since: Option<f64>,
    actions: &mut ViewsActions,
) {
    ui.label(
        RichText::new(theme.tr("Xử lý âm thanh (DSP)", "Audio Processing (DSP)"))
            .font(theme.semibold(16.0))
            .color(theme.on_surface),
    );
    ui.add_space(8.0);

    arrive::item(ui, settings_since, 1, arrive::RISE, |ui| {
        classic_section_card(ui, theme, |ui| {
            if toggle_row(
                ui,
                theme,
                "bong_settings_dynamic_loudness",
                "Dynamic Loudness (ISO 226)",
                theme.tr(
                    "Tự động bù âm trầm và âm cao theo chuẩn ISO 226 ở âm lượng nhỏ.",
                    "Automatically compensate bass and treble per ISO 226 at low volume.",
                ),
                dsp.dynamic_loudness,
            ) {
                dsp.dynamic_loudness = !dsp.dynamic_loudness;
                actions.save_dsp_config = true;
            }

            ui.add_space(10.0);

            if toggle_row(
                ui,
                theme,
                "bong_settings_late_night",
                theme.tr("Chế độ ban đêm (Late Night)", "Late Night Mode"),
                theme.tr(
                    "Nén dải động nhẹ, làm dịu đỉnh lớn để nghe thoải mái về đêm.",
                    "Gentle dynamic compression to tame loud peaks for late-night listening.",
                ),
                dsp.late_night,
            ) {
                dsp.late_night = !dsp.late_night;
                actions.save_dsp_config = true;
            }

            ui.add_space(10.0);

            if toggle_row(
                ui,
                theme,
                "bong_settings_peak_limiter",
                theme.tr("Giới hạn đỉnh (Peak Limiter)", "Peak Limiter"),
                theme.tr(
                    "Giới hạn đỉnh -1 dBFS nhìn trước 2 ms chống méo tiếng.",
                    "2 ms lookahead -1 dBFS peak limiter to prevent clipping.",
                ),
                dsp.peak_limiter,
            ) {
                dsp.peak_limiter = !dsp.peak_limiter;
                actions.save_dsp_config = true;
            }
        });
    });
}

fn render_equalizer_tab(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    dsp: &mut AudioDspConfig,
    settings_since: Option<f64>,
    actions: &mut ViewsActions,
) {
    ui.label(
        RichText::new(theme.tr("Equalizer 10 băng tần", "10-Band Equalizer"))
            .font(theme.semibold(17.0))
            .color(theme.on_surface),
    );
    ui.add_space(8.0);

    arrive::item(ui, settings_since, 0, arrive::RISE, |ui| {
        classic_section_card(ui, theme, |ui| {
            render_equalizer_section(ui, theme, dsp, actions);
        });
    });
}

const EQ_BAND_LABELS: [&str; 10] = [
    "31", "62", "125", "250", "500", "1k", "2k", "4k", "8k", "16k",
];

fn render_equalizer_section(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    dsp: &mut AudioDspConfig,
    actions: &mut ViewsActions,
) {
    if toggle_row(
        ui,
        theme,
        "bong_settings_eq_enabled",
        theme.tr("Equalizer 10 băng tần", "10-Band Equalizer"),
        theme.tr(
            "Cân chỉnh 10 dải tần 31 Hz – 16 kHz chuyển mượt không lách tách.",
            "Smooth click-free 10-band EQ across 31 Hz – 16 kHz.",
        ),
        dsp.eq_enabled,
    ) {
        dsp.eq_enabled = !dsp.eq_enabled;
        actions.save_dsp_config = true;
    }

    ui.add_space(8.0);

    if toggle_row(
        ui,
        theme,
        "bong_settings_eq_no_clip",
        theme.tr("Chống rè (Headroom)", "Anti-Clip Headroom"),
        theme.tr(
            "Tự động giảm tiền khuếch đại theo đỉnh tăng để tránh rè tiếng.",
            "Automatically reduce preamp gain by peak boost to prevent distortion.",
        ),
        dsp.eq_no_clip,
    ) {
        dsp.eq_no_clip = !dsp.eq_no_clip;
        actions.save_dsp_config = true;
    }

    hairline_divider(ui, theme);

    let active_preset = eq::preset_name(&dsp.eq_gains);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        for &(name, preset_gains) in &eq::PRESETS {
            let selected = active_preset == Some(name);
            if chip_option(ui, theme, name, selected) {
                dsp.eq_gains = preset_gains;
                if preset_gains.iter().any(|&g| g != 0.0) {
                    dsp.eq_enabled = true;
                }
                actions.save_dsp_config = true;
            }
        }
        let is_flat = dsp.eq_gains == [0.0; 10];
        let (sec_fill, _, sec_fg) = theme.secondary_button();
        let reset_btn = egui::Button::new(
            RichText::new("Reset")
                .font(theme.medium(12.0))
                .color(if is_flat {
                    theme.on_surface_variant
                } else {
                    sec_fg
                }),
        )
        .fill(if is_flat {
            unorm_ink(theme.is_light, 0.04)
        } else {
            sec_fill
        })
        .stroke(Stroke::new(1.0_f32, unorm_ink(theme.is_light, 0.08)))
        .min_size(vec2(0.0, 30.0))
        .corner_radius(CornerRadius::same(12));
        let resp = ui.add_enabled(!is_flat, reset_btn);
        if resp.hovered() && !is_flat {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if resp.clicked() {
            dsp.eq_gains = [0.0; 10];
            actions.save_dsp_config = true;
        }
    });

    ui.add_space(10.0);
    render_eq_response_curve(ui, theme, &dsp.eq_gains, dsp.eq_enabled);
    ui.add_space(8.0);
    render_eq_band_sliders(ui, theme, dsp, actions);
}

fn render_eq_response_curve(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    gains: &eq::Gains,
    enabled: bool,
) {
    let w = ui.available_width().max(120.0);
    let (rect, _) = ui.allocate_exact_size(vec2(w, 84.0), Sense::empty());
    let p = ui.painter();

    p.rect_filled(rect, CornerRadius::same(10), unorm_ink(theme.is_light, 0.04));
    p.rect_stroke(
        rect,
        CornerRadius::same(10),
        Stroke::new(1.0_f32, unorm_ink(theme.is_light, 0.08)),
        StrokeKind::Inside,
    );

    let inner = rect.shrink2(vec2(8.0, 6.0));
    let mid_y = inner.center().y;
    p.line_segment(
        [pos2(inner.left(), mid_y), pos2(inner.right(), mid_y)],
        Stroke::new(1.0_f32, unorm_ink(theme.is_light, 0.14)),
    );

    let curve = eq::response(gains);
    const SAMPLES: usize = 60;
    let f_min = 20.0_f32;
    let f_ratio = 20_000.0_f32 / f_min;
    let half_h = inner.height() * 0.5;
    let mut pts: Vec<Pos2> = Vec::with_capacity(SAMPLES);
    for i in 0..SAMPLES {
        let t = i as f32 / (SAMPLES - 1) as f32;
        let freq = f_min * f_ratio.powf(t);
        let db = curve(freq).clamp(-14.0, 14.0);
        let x = inner.left() + t * inner.width();
        let y = mid_y - (db / 14.0) * half_h;
        pts.push(pos2(x, y));
    }

    let line_col = if enabled {
        theme.primary
    } else {
        unorm_ink(theme.is_light, 0.35)
    };
    p.add(Shape::line(pts, Stroke::new(1.75_f32, line_col)));

    let label_col = unorm_ink(theme.is_light, 0.40);
    p.text(
        pos2(inner.left() + 2.0, inner.top() + 5.0),
        egui::Align2::LEFT_CENTER,
        "+12",
        theme.mono(9.0),
        label_col,
    );
    p.text(
        pos2(inner.left() + 2.0, inner.bottom() - 5.0),
        egui::Align2::LEFT_CENTER,
        "-12",
        theme.mono(9.0),
        label_col,
    );
}

fn render_eq_band_sliders(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    dsp: &mut AudioDspConfig,
    actions: &mut ViewsActions,
) {
    let total_w = ui.available_width().max(200.0);
    let col_w = total_w / 10.0;
    let total_h = 176.0_f32;
    let (full_rect, _) = ui.allocate_exact_size(vec2(total_w, total_h), Sense::empty());
    let track_top = full_rect.top() + 18.0;
    let track_bottom = full_rect.bottom() - 20.0;
    let track_h = (track_bottom - track_top).max(20.0);
    let mid_y = (track_top + track_bottom) * 0.5;

    for (i, label) in EQ_BAND_LABELS.iter().enumerate() {
        let col_left = full_rect.left() + (i as f32) * col_w;
        let col_rect = Rect::from_min_max(
            pos2(col_left, full_rect.top()),
            pos2(col_left + col_w, full_rect.bottom()),
        );
        let hit_rect = Rect::from_min_max(
            pos2(col_left + 1.0, track_top - 4.0),
            pos2(col_left + col_w - 1.0, track_bottom + 4.0),
        );
        let resp = ui.interact(
            hit_rect,
            Id::new(("bong_settings_eq_band", i)),
            Sense::click_and_drag(),
        );
        if resp.hovered() || resp.dragged() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }

        if resp.double_clicked() {
            dsp.eq_gains[i] = 0.0;
            actions.save_dsp_config = true;
        } else if resp.dragged() || resp.clicked() {
            if let Some(pos) = resp.interact_pointer_pos() {
                let norm = ((track_bottom - pos.y) / track_h).clamp(0.0, 1.0);
                let raw_db = (norm * 2.0 - 1.0) * eq::MAX_DB;
                let snapped = (raw_db * 2.0).round() * 0.5;
                let clamped = snapped.clamp(-eq::MAX_DB, eq::MAX_DB);
                if (dsp.eq_gains[i] - clamped).abs() > f32::EPSILON {
                    dsp.eq_gains[i] = clamped;
                }
            }
            if resp.clicked() {
                actions.save_dsp_config = true;
            }
        }
        if resp.drag_stopped() {
            actions.save_dsp_config = true;
        }

        let gain = dsp.eq_gains[i].clamp(-eq::MAX_DB, eq::MAX_DB);
        let norm = (gain + eq::MAX_DB) / (2.0 * eq::MAX_DB);
        let cx = col_rect.center().x;
        let knob_y = track_bottom - norm * track_h;
        let p = ui.painter();

        // Top numeric dB readout.
        let val_text = if gain.abs() < 0.05 {
            "0".to_string()
        } else if (gain.fract()).abs() < 0.05 {
            format!("{gain:+.0}")
        } else {
            format!("{gain:+.1}")
        };
        let val_col = if dsp.eq_enabled && gain.abs() >= 0.05 {
            theme.primary
        } else {
            theme.on_surface_variant
        };
        p.text(
            pos2(cx, full_rect.top() + 8.0),
            egui::Align2::CENTER_CENTER,
            val_text,
            theme.mono(9.5),
            val_col,
        );

        // Track background + 0 dB center tick.
        let track_rect = Rect::from_min_max(
            pos2(cx - 1.75, track_top),
            pos2(cx + 1.75, track_bottom),
        );
        p.rect_filled(track_rect, CornerRadius::same(2), unorm_ink(theme.is_light, 0.14));
        p.line_segment(
            [pos2(cx - 4.0, mid_y), pos2(cx + 4.0, mid_y)],
            Stroke::new(1.0_f32, unorm_ink(theme.is_light, 0.22)),
        );

        // Active segment from 0 dB center to knob.
        let active_col = if dsp.eq_enabled {
            theme.primary
        } else {
            unorm_ink(theme.is_light, 0.35)
        };
        if (knob_y - mid_y).abs() > 0.5 {
            let active_rect = Rect::from_min_max(
                pos2(cx - 1.75, knob_y.min(mid_y)),
                pos2(cx + 1.75, knob_y.max(mid_y)),
            );
            p.rect_filled(active_rect, CornerRadius::same(2), active_col);
        }

        // Thumb knob.
        let knob_r = if resp.hovered() || resp.dragged() {
            6.5
        } else {
            5.5
        };
        let knob_fill = if dsp.eq_enabled {
            theme.primary
        } else {
            unorm_ink(theme.is_light, 0.50)
        };
        p.circle_filled(pos2(cx, knob_y), knob_r, knob_fill);
        p.circle_filled(pos2(cx, knob_y), 2.0, theme.on_primary);

        // Bottom frequency label.
        p.text(
            pos2(cx, full_rect.bottom() - 8.0),
            egui::Align2::CENTER_CENTER,
            *label,
            theme.mono(9.5),
            theme.on_surface_variant,
        );
    }
}

fn format_crossfade_ms(ms: u32) -> String {
    if ms < 1_000 {
        format!("{ms} ms")
    } else {
        format!("{:.1}s", (ms as f32) / 1_000.0)
    }
}

#[allow(clippy::too_many_arguments)]
fn render_system_tab(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    state: &AudioState,
    cfg: &mut AppearanceConfig,
    ram: ProcessMemoryMb,
    gpu_adapter_name: &str,
    settings_since: Option<f64>,
    storage: Option<(&mut cache::Storage, &Path, &mut Option<String>)>,
    downloads: Option<&mut DownloadsUiState>,
    changed: &mut bool,
    actions: &mut ViewsActions,
) {
    let avail_w = ui.available_width();
    if avail_w >= 720.0 {
        let col_w = ((avail_w - COLUMN_GAP_X) * 0.5).max(260.0);
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(vec2(col_w, 0.0), Layout::top_down(Align::Min), |ui| {
                ui.set_width(col_w);
                render_storage_card(ui, theme, settings_since, storage, actions);
                if let Some(dl) = downloads {
                    ui.add_space(SECTION_GAP_Y);
                    render_downloads_storage_card(ui, theme, settings_since, dl, actions);
                }
            });
            ui.add_space(COLUMN_GAP_X);
            ui.allocate_ui_with_layout(vec2(col_w, 0.0), Layout::top_down(Align::Min), |ui| {
                ui.set_width(col_w);
                render_window_tray_card(ui, theme, cfg, settings_since, changed);
                ui.add_space(SECTION_GAP_Y);
                render_system_info_card(
                    ui,
                    theme,
                    state,
                    cfg,
                    ram,
                    gpu_adapter_name,
                    settings_since,
                );
            });
        });
    } else {
        render_storage_card(ui, theme, settings_since, storage, actions);
        if let Some(dl) = downloads {
            ui.add_space(SECTION_GAP_Y);
            render_downloads_storage_card(ui, theme, settings_since, dl, actions);
        }
        ui.add_space(SECTION_GAP_Y);
        render_window_tray_card(ui, theme, cfg, settings_since, changed);
        ui.add_space(SECTION_GAP_Y);
        render_system_info_card(
            ui,
            theme,
            state,
            cfg,
            ram,
            gpu_adapter_name,
            settings_since,
        );
    }
}

fn render_window_tray_card(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    cfg: &mut AppearanceConfig,
    settings_since: Option<f64>,
    changed: &mut bool,
) {
    ui.label(
        RichText::new(theme.tr("Cửa sổ & Khay hệ thống", "Window & System Tray"))
            .font(theme.semibold(16.0))
            .color(theme.on_surface),
    );
    ui.add_space(8.0);

    arrive::item(ui, settings_since, 0, arrive::RISE, |ui| {
        classic_section_card(ui, theme, |ui| {
            ui.label(
                RichText::new(theme.tr("Khi bấm nút đóng (×)", "When closing window (×)"))
                    .font(theme.medium(13.5))
                    .color(theme.on_surface),
            );
            ui.add_space(2.0);
            let desc = match cfg.system.close_action {
                CloseAction::MinimizeToTray => theme.tr(
                    "Ẩn Bông xuống khay hệ thống và tiếp tục phát nhạc.",
                    "Hide Bông to the system tray while playback continues.",
                ),
                CloseAction::SwitchToMiniPlayer => theme.tr(
                    "Thu gọn thành cửa sổ Mini Player nổi và tiếp tục phát nhạc.",
                    "Switch to the floating Mini Player while playback continues.",
                ),
                CloseAction::Exit => theme.tr(
                    "Thoát hẳn Bông và dừng phát nhạc.",
                    "Quit Bông completely and stop playback.",
                ),
            };
            ui.label(
                RichText::new(desc)
                    .font(theme.regular(11.5))
                    .color(theme.on_surface_variant),
            );
            ui.add_space(10.0);

            let outer_radius = CornerRadius::same(theme.classic.chip_radius.saturating_add(4));
            let pill_radius = CornerRadius::same(theme.classic.chip_radius);
            let (active_fill, _, active_fg) = theme.chip(true);

            Frame::new()
                .fill(unorm_ink(theme.is_light, 0.05))
                .stroke(Stroke::new(1.0_f32, unorm_ink(theme.is_light, 0.08)))
                .corner_radius(outer_radius)
                .inner_margin(Margin::same(4))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                        for action in CloseAction::ALL {
                            let selected = cfg.system.close_action == action;
                            let font = if selected {
                                theme.medium(12.5)
                            } else {
                                theme.ui_font(12.5)
                            };
                            let label = i18n::close_action_label(theme.lang, action);
                            let galley = ui.painter().layout_no_wrap(
                                label.to_owned(),
                                font,
                                Color32::PLACEHOLDER,
                            );
                            let text_size = galley.size();
                            let size = vec2(text_size.x + 24.0, 30.0);
                            let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
                            let hovered = resp.hovered();
                            if hovered {
                                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                            }

                            let fill = if selected {
                                active_fill
                            } else if hovered {
                                unorm_ink(theme.is_light, 0.09)
                            } else {
                                Color32::TRANSPARENT
                            };
                            let fg = if selected {
                                active_fg
                            } else if hovered {
                                theme.on_surface
                            } else {
                                theme.on_surface_variant
                            };

                            if fill != Color32::TRANSPARENT {
                                ui.painter().rect_filled(rect, pill_radius, fill);
                            }
                            let text_pos = pos2(
                                rect.center().x - text_size.x * 0.5,
                                rect.center().y - text_size.y * 0.5,
                            );
                            ui.painter().galley(text_pos, galley, fg);

                            if resp.clicked() && !selected {
                                cfg.system.close_action = action;
                                *changed = true;
                            }
                        }
                    });
                });
        });
    });
}

fn render_downloads_storage_card(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    settings_since: Option<f64>,
    downloads: &mut DownloadsUiState,
    actions: &mut ViewsActions,
) {
    ui.label(
        RichText::new(theme.tr("Tải xuống ngoại tuyến", "Offline Downloads"))
            .font(theme.semibold(16.0))
            .color(theme.on_surface),
    );
    ui.add_space(8.0);

    arrive::item(ui, settings_since, 1, arrive::RISE, |ui| {
        classic_section_card(ui, theme, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(theme.tr("Nhạc đã tải xuống", "Downloaded music"))
                        .font(theme.medium(14.0))
                        .color(theme.on_surface),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!(
                            "{} {} • {}",
                            downloads.items.len(),
                            theme.tr("bài", "tracks"),
                            format_bytes_human(downloads.total_bytes)
                        ))
                        .font(theme.mono(13.0))
                        .color(theme.primary),
                    );
                });
            });
            ui.add_space(4.0);
            let dir_str = downloads.downloads_dir.display().to_string();
            let dir_resp = ui.add(
                egui::Label::new(
                    RichText::new(&dir_str)
                        .font(theme.regular(11.5))
                        .color(theme.on_surface_variant),
                )
                .truncate(),
            );
            dir_resp.on_hover_text(&dir_str);
            ui.add_space(10.0);

            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.spacing_mut().item_spacing.y = 6.0;
                let (sec_fill, sec_hover, sec_fg) = theme.secondary_button();
                if icons::pill_icon_button(
                    ui,
                    theme,
                    theme.tr("Mở thư mục tải xuống", "Open downloads folder"),
                    12.5,
                    sec_fill,
                    sec_hover,
                    sec_fg,
                    13.0,
                    |p, c, fg| icons::paint_folder_icon(p, c, 13.0, fg),
                )
                .clicked()
                {
                    actions.open_downloads_dir = true;
                }

                let has_any = !downloads.items.is_empty() || !downloads.active.is_empty();
                if downloads.confirm_clear_all {
                    let confirm_btn = egui::Button::new(
                        RichText::new(theme.tr("Xác nhận xóa tất cả?", "Confirm delete all?"))
                            .font(theme.medium(12.5))
                            .color(Color32::WHITE),
                    )
                    .fill(theme.error)
                    .stroke(Stroke::NONE)
                    .min_size(vec2(0.0, 32.0))
                    .corner_radius(CornerRadius::same(12));
                    let c_resp = ui.add(confirm_btn);
                    if c_resp.hovered() {
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                    }
                    if c_resp.clicked() {
                        downloads.confirm_clear_all = false;
                        actions.clear_all_downloads = true;
                    }

                    let cancel_btn = egui::Button::new(
                        RichText::new(theme.tr("Hủy", "Cancel"))
                            .font(theme.medium(12.5))
                            .color(sec_fg),
                    )
                    .fill(sec_fill)
                    .stroke(Stroke::new(1.0_f32, unorm_ink(theme.is_light, 0.08)))
                    .min_size(vec2(0.0, 32.0))
                    .corner_radius(CornerRadius::same(12));
                    if ui.add(cancel_btn).clicked() {
                        downloads.confirm_clear_all = false;
                    }
                } else {
                    let btn = egui::Button::new(
                        RichText::new(theme.tr("Xóa toàn bộ bài đã tải", "Clear all downloads"))
                            .font(theme.medium(12.5))
                            .color(if has_any {
                                theme.error
                            } else {
                                theme.on_surface_variant
                            }),
                    )
                    .fill(if has_any {
                        theme.error_container
                    } else {
                        unorm_ink(theme.is_light, 0.04)
                    })
                    .stroke(Stroke::new(1.0_f32, unorm_ink(theme.is_light, 0.08)))
                    .min_size(vec2(0.0, 32.0))
                    .corner_radius(CornerRadius::same(12));
                    let resp = ui.add_enabled(has_any, btn);
                    if resp.hovered() && has_any {
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                    }
                    if resp.clicked() {
                        downloads.confirm_clear_all = true;
                    }
                }
            });
        });
    });
}

fn render_storage_card(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    settings_since: Option<f64>,
    storage: Option<(&mut cache::Storage, &Path, &mut Option<String>)>,
    actions: &mut ViewsActions,
) {
    ui.label(
        RichText::new(theme.tr("Lưu trữ & Bộ nhớ đệm", "Storage & Cache"))
            .font(theme.semibold(16.0))
            .color(theme.on_surface),
    );
    ui.add_space(8.0);

    arrive::item(ui, settings_since, 0, arrive::RISE, |ui| {
        classic_section_card(ui, theme, |ui| {
            ui.label(
                RichText::new(theme.tr("Bộ nhớ đệm có thể tạo lại", "Rebuildable cache"))
                    .font(theme.medium(14.0))
                    .color(theme.on_surface),
            );
            ui.label(
                RichText::new(theme.tr(
                    "Ảnh bìa và dữ liệu tạm (thumbs, http_cache, stream_cache) có thể tải lại; thư viện, cài đặt và nhật ký được giữ nguyên.",
                    "Thumbnails and temporary caches (thumbs, http_cache, stream_cache) can be redownloaded; library, settings, and logs are kept.",
                ))
                .font(theme.regular(12.0))
                .color(theme.on_surface_variant),
            );
            ui.add_space(10.0);

            let (size_label, clearing, status_text) = if let Some((st, dir, status)) = storage {
                let now_secs = ui.input(|i| i.time);
                let sz = st.size(ui.ctx(), dir, now_secs);
                if let Some(freed) = st.take_freed() {
                    *status = Some(format!(
                        "{} {}",
                        theme.tr("Đã giải phóng", "Freed"),
                        cache::size_text(freed)
                    ));
                }
                let text = sz.map_or_else(
                    || theme.tr("Đang tính...", "Calculating...").to_owned(),
                    cache::size_text,
                );
                (text, st.clearing(), status.as_deref().map(str::to_owned))
            } else {
                ("0 MB".to_owned(), false, None)
            };

            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(size_label)
                            .font(theme.mono(13.5))
                            .color(theme.primary),
                    );
                    if let Some(ref msg) = status_text {
                        ui.label(
                            RichText::new(msg)
                                .font(theme.regular(11.5))
                                .color(theme.on_surface_variant),
                        );
                    }
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let (sec_fill, _, sec_fg) = theme.secondary_button();
                    let btn_label = if clearing {
                        theme.tr("Đang xóa...", "Clearing...")
                    } else {
                        theme.tr("Xóa bộ nhớ đệm", "Clear cache")
                    };
                    let btn = egui::Button::new(
                        RichText::new(btn_label)
                            .font(theme.medium(12.5))
                            .color(if clearing {
                                theme.on_surface_variant
                            } else {
                                sec_fg
                            }),
                    )
                    .fill(if clearing {
                        unorm_ink(theme.is_light, 0.04)
                    } else {
                        sec_fill
                    })
                    .stroke(Stroke::new(1.0_f32, unorm_ink(theme.is_light, 0.08)))
                    .min_size(vec2(0.0, 32.0))
                    .corner_radius(CornerRadius::same(12));
                    let resp = ui.add_enabled(!clearing, btn);
                    if resp.hovered() && !clearing {
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                    }
                    if resp.clicked() {
                        actions.clear_cache = true;
                    }
                });
            });
        });
    });
}

fn render_system_info_card(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    state: &AudioState,
    cfg: &AppearanceConfig,
    ram: ProcessMemoryMb,
    gpu_adapter_name: &str,
    settings_since: Option<f64>,
) {
    ui.label(
        RichText::new(theme.tr("Thông tin ứng dụng & Hệ thống", "App & System Info"))
            .font(theme.semibold(16.0))
            .color(theme.on_surface),
    );
    ui.add_space(8.0);

    arrive::item(ui, settings_since, 1, arrive::RISE, |ui| {
        classic_section_card(ui, theme, |ui| {
            ui.label(
                RichText::new(format!("Bông v{}", env!("CARGO_PKG_VERSION")))
                    .font(theme.medium(14.0))
                    .color(theme.on_surface),
            );
            ui.add_space(6.0);
            ui.label(
                RichText::new(format!(
                    "{}: {}  |  Preset: {}  |  Font: {}  |  Mono: JetBrains Mono",
                    theme.tr("Giao diện", "Shell"),
                    cfg.theme_family.display_name(),
                    cfg.preset.display_name(),
                    cfg.resolved_font().display_name()
                ))
                .font(theme.regular(12.0))
                .color(theme.on_surface_variant),
            );
            ui.add_space(6.0);
            ui.label(
                RichText::new(format!("GPU Adapter (D3D11): {gpu_adapter_name}"))
                    .font(theme.mono(12.0))
                    .color(theme.on_surface),
            );
            ui.label(
                RichText::new(format!(
                    "RAM PrivateWS: {:.1} MB  |  WS: {:.1} MB  |  Commit: {:.1} MB",
                    ram.private_working_set_mb, ram.working_set_mb, ram.private_commit_mb
                ))
                .font(theme.mono(12.0))
                .color(theme.primary),
            );
            ui.label(
                RichText::new(format!(
                    "Engine generation_id: {}  |  active_voices: {}",
                    state.generation_id, state.active_voices
                ))
                .font(theme.mono(12.0))
                .color(theme.on_surface_variant),
            );
        });
    });
}

fn hairline_divider(ui: &mut egui::Ui, theme: &BongTheme) {
    ui.add_space(12.0);
    let w = ui.available_width().max(1.0);
    let (rect, _) = ui.allocate_exact_size(vec2(w, 1.0), Sense::empty());
    ui.painter().line_segment(
        [rect.left_center(), rect.right_center()],
        Stroke::new(1.0_f32, unorm_ink(theme.is_light, 0.08)),
    );
    ui.add_space(12.0);
}

fn classic_section_card(
    ui: &mut egui::Ui,
    theme: &BongTheme,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    let radius = CornerRadius::same(theme.classic.panel_radius.max(theme.classic.card_radius));
    Frame::new()
        .fill(unorm_ink(theme.is_light, 0.05))
        .corner_radius(radius)
        .stroke(Stroke::new(1.0_f32, unorm_ink(theme.is_light, 0.08)))
        .inner_margin(Margin::same(16))
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                add_contents(ui);
            });
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::classic::theme::ThemePreset;
    use crate::ui::fonts::configure_vietnamese_fonts;

    #[test]
    fn settings_view_renders_theme_family_and_all_five_preset_cards() {
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let mut cfg = AppearanceConfig::default();
        let theme = BongTheme::from_appearance(&cfg, None, FLUENT_FALLBACK_ACCENT, false);
        theme.apply(&ctx);
        let state = AudioState {
            is_playing: false,
            is_buffering: false,
            is_crossfading: false,
            next_ready: false,
            position_ms: 0,
            duration_ms: 0,
            active_track: None,
            loading_track: None,
            queue: Vec::new().into(),
            queue_index: None,
            crossfade_ms: 20_000,
            crossfade_style: CrossfadeStyle::AutoDj,
            repeat_mode: bong::models::RepeatMode::Off,
            shuffle_enabled: false,
            volume: 0.8,
            auto_radio_enabled: true,
            instant_pause: false,
            generation_id: 1,
            confirmed_generation_id: 1,
            active_voices: 0,
            active_stream_preset: None,
            last_error: None,
        };
        let ram = ProcessMemoryMb::default();

        let mut tab = SettingsTab::Appearance;
        let mut out = egui::FullOutput::default();
        for t in [0.0, 0.5] {
            out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 1600.0))),
                    time: Some(t),
                    ..Default::default()
                },
                |ctx| {
                    arrive::begin_frame(ctx);
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let (_, _, _, changed) = render_settings_view(
                            ui,
                            &theme,
                            &state,
                            &mut cfg,
                            &mut tab,
                            ram,
                            "TestGPU",
                            false,
                        );
                        assert!(!changed);
                    });
                },
            );
        }
        for id in PresetId::ALL {
            let found = out.shapes.iter().any(|cs| match &cs.shape {
                egui::Shape::Text(t) => t.galley.job.text.contains(id.display_name()),
                _ => false,
            });
            assert!(found, "preset card '{}' must render", id.display_name());
        }
        for expected in [
            "Hệ giao diện",
            "Nút điều khiển trên Taskbar",
            "Giao diện",
            "Âm thanh",
            "Equalizer",
            "Hệ thống",
        ] {
            assert!(
                out.shapes.iter().any(|cs| match &cs.shape {
                    egui::Shape::Text(t) => t.galley.job.text.contains(expected),
                    _ => false,
                }),
                "settings appearance tab must render '{expected}'"
            );
        }
        assert!(!out.shapes.iter().any(|cs| match &cs.shape {
            egui::Shape::Text(t) => t.galley.job.text.contains("Plus Jakarta Sans")
                || t.galley.job.text.contains("Font 4-weight"),
            _ => false,
        }));

        tab = SettingsTab::Audio;
        for t in [1.0, 1.5] {
            out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 1600.0))),
                    time: Some(t),
                    ..Default::default()
                },
                |ctx| {
                    arrive::begin_frame(ctx);
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let (_, _, _, changed) = render_settings_view(
                            ui,
                            &theme,
                            &state,
                            &mut cfg,
                            &mut tab,
                            ram,
                            "TestGPU",
                            false,
                        );
                        assert!(!changed);
                    });
                },
            );
        }
        for expected in [
            "Auto DJ",
            "Smooth",
            "S-Curve êm",
            "Linear",
            "Tuyến tính",
            "20.0s",
            "Tạm dừng tức thì",
        ] {
            assert!(
                out.shapes.iter().any(|cs| match &cs.shape {
                    egui::Shape::Text(t) => t.galley.job.text.contains(expected),
                    _ => false,
                }),
                "settings audio tab must render '{expected}'"
            );
        }
    }

    #[test]
    fn rendered_preset_grid_renders_five_disjoint_cards() {
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let theme = BongTheme::from_preset(ThemePreset::BongWarm);
        theme.apply(&ctx);
        let mut cfg = AppearanceConfig::default();
        let mut changed = false;
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, 900.0))),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    render_preset_grid(ui, &theme, &mut cfg, &mut changed);
                });
            },
        );
        let cards: Vec<Rect> = out
            .shapes
            .iter()
            .filter_map(|cs| match &cs.shape {
                egui::Shape::Rect(r) if (r.rect.height() - PRESET_CARD_H).abs() < 0.01 => {
                    Some(r.rect)
                }
                _ => None,
            })
            .collect();
        assert_eq!(cards.len(), 5);
    }

    #[test]
    fn settings_renders_volume_step_and_cache_storage_across_dark_and_light() {
        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            let ctx = egui::Context::default();
            configure_vietnamese_fonts(&ctx);
            let mut cfg = AppearanceConfig {
                preset: PresetId::Clarity,
                theme_mode: mode,
                ..Default::default()
            };
            let theme = BongTheme::from_appearance(
                &cfg,
                None,
                FLUENT_FALLBACK_ACCENT,
                mode == ThemeMode::Light,
            );
            theme.apply(&ctx);
            let state = AudioState {
                is_playing: false,
                is_buffering: false,
                is_crossfading: false,
                next_ready: false,
                position_ms: 0,
                duration_ms: 0,
                active_track: None,
                loading_track: None,
                queue: Vec::new().into(),
                queue_index: None,
                crossfade_ms: 0,
                crossfade_style: CrossfadeStyle::Smooth,
                repeat_mode: bong::models::RepeatMode::Off,
                shuffle_enabled: false,
                volume: 0.8,
                auto_radio_enabled: false,
                instant_pause: false,
                generation_id: 1,
                confirmed_generation_id: 1,
                active_voices: 0,
                active_stream_preset: None,
                last_error: None,
            };
            let mut storage = cache::Storage::default();
            let mut cache_status = None;
            let temp_dir = std::env::temp_dir().join("bong-settings-cache-ui-test");

            let mut tab = SettingsTab::Audio;
            let mut audio_out = egui::FullOutput::default();
            for t in [0.0, 2.0] {
                audio_out = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 2400.0))),
                        time: Some(t),
                        ..Default::default()
                    },
                    |ctx| {
                        arrive::begin_frame(ctx);
                        egui::CentralPanel::default().show(ctx, |ui| {
                            let _ = render_settings_view_with_storage(
                                ui,
                                &theme,
                                &state,
                                &mut cfg,
                                &mut tab,
                                ProcessMemoryMb::default(),
                                "TestGPU",
                                false,
                                Some((&mut storage, &temp_dir, &mut cache_status)),
                            );
                        });
                    },
                );
            }
            for expected in ["Bước âm lượng", "5%", "Tạm dừng tức thì"] {
                assert!(
                    audio_out.shapes.iter().any(|cs| match &cs.shape {
                        egui::Shape::Text(t) => t.galley.job.text.contains(expected),
                        _ => false,
                    }),
                    "mode {mode:?} audio tab must render '{expected}'"
                );
            }

            tab = SettingsTab::System;
            let mut sys_out = egui::FullOutput::default();
            for t in [2.5, 4.5] {
                sys_out = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 2400.0))),
                        time: Some(t),
                        ..Default::default()
                    },
                    |ctx| {
                        arrive::begin_frame(ctx);
                        egui::CentralPanel::default().show(ctx, |ui| {
                            let _ = render_settings_view_with_storage(
                                ui,
                                &theme,
                                &state,
                                &mut cfg,
                                &mut tab,
                                ProcessMemoryMb::default(),
                                "TestGPU",
                                false,
                                Some((&mut storage, &temp_dir, &mut cache_status)),
                            );
                        });
                    },
                );
            }
            for expected in [
                "Lưu trữ & Bộ nhớ đệm",
                "thumbs, http_cache, stream_cache",
                "Xóa bộ nhớ đệm",
            ] {
                assert!(
                    sys_out.shapes.iter().any(|cs| match &cs.shape {
                        egui::Shape::Text(t) => t.galley.job.text.contains(expected),
                        _ => false,
                    }),
                    "mode {mode:?} system tab must render '{expected}'"
                );
            }
        }
    }

    #[test]
    fn settings_audio_dsp_and_eq_render_across_all_presets_dark_and_light() {
        let state = AudioState {
            is_playing: false,
            is_buffering: false,
            is_crossfading: false,
            next_ready: false,
            position_ms: 0,
            duration_ms: 0,
            active_track: None,
            loading_track: None,
            queue: Vec::new().into(),
            queue_index: None,
            crossfade_ms: 3_500,
            crossfade_style: CrossfadeStyle::AutoDj,
            repeat_mode: bong::models::RepeatMode::Off,
            shuffle_enabled: false,
            volume: 0.8,
            auto_radio_enabled: true,
            instant_pause: false,
            generation_id: 1,
            confirmed_generation_id: 1,
            active_voices: 0,
            active_stream_preset: None,
            last_error: None,
        };
        let ram = ProcessMemoryMb::default();

        for preset in PresetId::ALL {
            for mode in [ThemeMode::Dark, ThemeMode::Light] {
                let mut cfg = AppearanceConfig {
                    preset,
                    theme_mode: mode,
                    ..Default::default()
                };
                cfg.audio_dsp.eq_enabled = true;
                cfg.audio_dsp.eq_gains = eq::PRESETS[1].1;
                cfg.audio_dsp.dynamic_loudness = true;
                cfg.audio_dsp.late_night = true;
                cfg.audio_dsp.peak_limiter = true;
                cfg.audio_dsp.taskbar_thumbbar = true;

                let theme = BongTheme::from_appearance(
                    &cfg,
                    None,
                    Color32::WHITE,
                    mode == ThemeMode::Light,
                );
                let ctx = egui::Context::default();
                configure_vietnamese_fonts(&ctx);
                theme.apply(&ctx);

                let tab_expectations: [(SettingsTab, &[&str]); 4] = [
                    (
                        SettingsTab::Appearance,
                        &["Giao diện & Chủ đề", "Nút điều khiển trên Taskbar"],
                    ),
                    (
                        SettingsTab::Audio,
                        &[
                            "Auto DJ",
                            "Bước âm lượng",
                            "Tạm dừng tức thì",
                            "Dynamic Loudness (ISO 226)",
                            "Chế độ ban đêm (Late Night)",
                            "Giới hạn đỉnh (Peak Limiter)",
                        ],
                    ),
                    (
                        SettingsTab::Equalizer,
                        &["Equalizer 10 băng tần", "Chống rè (Headroom)", "Reset", "31", "16k"],
                    ),
                    (
                        SettingsTab::System,
                        &[
                            "Lưu trữ & Bộ nhớ đệm",
                            "Xóa bộ nhớ đệm",
                            "Cửa sổ & Khay hệ thống",
                            "Khi bấm nút đóng (×)",
                            "Thu về khay",
                            "Mini Player",
                            "Thoát hẳn",
                            "Thông tin ứng dụng & Hệ thống",
                        ],
                    ),
                ];

                let mut t = 0.0_f64;
                for (tab_kind, expected_labels) in tab_expectations {
                    let mut tab = tab_kind;
                    let mut out = egui::FullOutput::default();
                    for width in [1280.0_f32, 640.0_f32] {
                        for _ in 0..2 {
                            t += 0.5;
                            out = ctx.run(
                                egui::RawInput {
                                    screen_rect: Some(Rect::from_min_size(
                                        pos2(0.0, 0.0),
                                        vec2(width, 2400.0),
                                    )),
                                    time: Some(t),
                                    ..Default::default()
                                },
                                |ctx| {
                                    arrive::begin_frame(ctx);
                                    egui::CentralPanel::default().show(ctx, |ui| {
                                        let _ = render_settings_view(
                                            ui,
                                            &theme,
                                            &state,
                                            &mut cfg,
                                            &mut tab,
                                            ram,
                                            "Intel UHD",
                                            false,
                                        );
                                    });
                                },
                            );
                        }
                        for tab_label in SettingsTab::ALL.map(|t| i18n::settings_tab_label(theme.lang, t)) {
                            assert!(
                                out.shapes.iter().any(|cs| match &cs.shape {
                                    egui::Shape::Text(txt) => txt.galley.job.text.contains(tab_label),
                                    _ => false,
                                }),
                                "preset {preset:?} mode {mode:?} tab {tab_kind:?} w={width} must render tab '{tab_label}'"
                            );
                        }
                        for expected in expected_labels {
                            assert!(
                                out.shapes.iter().any(|cs| match &cs.shape {
                                    egui::Shape::Text(txt) => txt.galley.job.text.contains(expected),
                                    _ => false,
                                }),
                                "preset {preset:?} mode {mode:?} tab {tab_kind:?} w={width} must render '{expected}'"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn settings_tabs_isolate_controls_without_duplication() {
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let mut cfg = AppearanceConfig::default();
        let theme = BongTheme::from_appearance(&cfg, None, FLUENT_FALLBACK_ACCENT, false);
        theme.apply(&ctx);
        let state = AudioState {
            is_playing: false,
            is_buffering: false,
            is_crossfading: false,
            next_ready: false,
            position_ms: 0,
            duration_ms: 0,
            active_track: None,
            loading_track: None,
            queue: Vec::new().into(),
            queue_index: None,
            crossfade_ms: 2_000,
            crossfade_style: CrossfadeStyle::AutoDj,
            repeat_mode: bong::models::RepeatMode::Off,
            shuffle_enabled: false,
            volume: 0.8,
            auto_radio_enabled: true,
            instant_pause: false,
            generation_id: 1,
            confirmed_generation_id: 1,
            active_voices: 0,
            active_stream_preset: None,
            last_error: None,
        };
        let ram = ProcessMemoryMb::default();

        let markers = [
            (SettingsTab::Appearance, "Nút điều khiển trên Taskbar"),
            (SettingsTab::Audio, "Dynamic Loudness (ISO 226)"),
            (SettingsTab::Equalizer, "Chống rè (Headroom)"),
            (SettingsTab::System, "Xóa bộ nhớ đệm"),
        ];

        let mut t = 0.0_f64;
        for (active, expected_marker) in markers {
            let mut tab = active;
            let mut out = egui::FullOutput::default();
            for _ in 0..2 {
                t += 0.5;
                out = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 1600.0))),
                        time: Some(t),
                        ..Default::default()
                    },
                    |ctx| {
                        arrive::begin_frame(ctx);
                        egui::CentralPanel::default().show(ctx, |ui| {
                            let _ = render_settings_view(
                                ui,
                                &theme,
                                &state,
                                &mut cfg,
                                &mut tab,
                                ram,
                                "TestGPU",
                                false,
                            );
                        });
                    },
                );
            }
            for (other_tab, marker) in markers {
                let present = out.shapes.iter().any(|cs| match &cs.shape {
                    egui::Shape::Text(txt) => txt.galley.job.text.contains(marker),
                    _ => false,
                });
                if other_tab == active {
                    assert!(present, "tab {active:?} must render '{expected_marker}'");
                } else {
                    assert!(
                        !present,
                        "tab {active:?} must not duplicate '{marker}' from {other_tab:?}"
                    );
                }
            }
        }
    }
}
