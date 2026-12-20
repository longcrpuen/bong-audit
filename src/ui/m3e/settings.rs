//! Material 3 Expressive (M3E) slide-over Settings Side Sheet (Wave UI-1c).
//!
//! Pure tonal elevation (`surface_container_low` / `surface_container` / `surface_container_high`),
//! 20 px outer / 4 px inner grouped card radii, zero blur, zero hard gray borders,
//! strictly D3D11 UNORM-safe premultiplied alpha, and native Win32 PNG/JPG picker.

use std::path::{Path, PathBuf};

use bong::config::{
    AppLanguage, M3E_SCRIM_DEFAULT, M3E_SCRIM_MAX, M3E_SCRIM_MIN, M3eColorPreset, M3eColorScheme,
    M3eContrast, M3eMotionPreset, M3eSeedSource, UiFamily, format_hex_rgb, parse_hex_rgb,
};
use egui::{
    Align, Color32, CornerRadius, CursorIcon, FontFamily, FontId, Frame, Id, Layout, Margin, Order,
    Rect, RichText, Sense, Stroke, Ui, Vec2, pos2, vec2,
};

use crate::ui::classic::preset::{AppearanceConfig, ThemeMode};
use crate::ui::classic::vector::{self, IconKey};
use crate::ui::color::{unorm_black, unorm_tint};
use crate::ui::fonts;
use crate::ui::i18n::{
    M3eTextKey, m3e_color_preset_label, m3e_contrast_label, m3e_motion_preset_label,
    m3e_scheme_label, m3e_seed_source_label, m3e_text, m3e_ui_family_label, tr,
};
use crate::ui::m3e::color::{M3ePalette, generate_palette, palette_for_preset};
use crate::ui::m3e::controls::{self, ExpressiveSwitchState, SegmentedControlState};
use crate::ui::m3e::shapes::{self, M3eShapeKind};

const CURATED_HEX_SWATCHES: [&str; 6] = [
    "#B9D89C", "#4CC2FF", "#FF8A65", "#B39DDB", "#F48FB1", "#80CBC4",
];

const BENTO_PRESETS: [(&str, M3eTextKey); 3] = [
    ("center_stage", M3eTextKey::BentoCenterStage),
    ("editorial_split", M3eTextKey::BentoEditorialSplit),
    ("minimal_zen", M3eTextKey::BentoMinimalZen),
];

/// Persistent UI state for the M3E settings side sheet.
#[derive(Default)]
pub struct M3eSettingsDrawerState {
    swatch_cache_key: Option<([u8; 3], M3eContrast, bool)>,
    scheme_swatches: [[Color32; 3]; 9],
    preset_swatch_cache_key: Option<(M3eColorScheme, M3eContrast, bool)>,
    preset_swatches: [[Color32; 2]; 9],
    hex_input: String,
    synced_hex: String,
    ui_family_seg: SegmentedControlState,
    theme_mode_seg: SegmentedControlState,
    contrast_seg: SegmentedControlState,
    seed_source_seg: SegmentedControlState,
    motion_seg: SegmentedControlState,
    bento_seg: SegmentedControlState,
    wallpaper_switch: ExpressiveSwitchState,
}

impl M3eSettingsDrawerState {
    fn swatches_for(
        &mut self,
        seed: [u8; 3],
        contrast: M3eContrast,
        is_dark: bool,
    ) -> &[[Color32; 3]; 9] {
        let key = (seed, contrast, is_dark);
        if self.swatch_cache_key != Some(key) {
            for (idx, &scheme) in M3eColorScheme::ALL.iter().enumerate() {
                let pal = generate_palette(seed, scheme, contrast, is_dark);
                self.scheme_swatches[idx] = [pal.primary, pal.secondary, pal.tertiary];
            }
            self.swatch_cache_key = Some(key);
        }
        &self.scheme_swatches
    }

    fn preset_swatches_for(
        &mut self,
        scheme: M3eColorScheme,
        contrast: M3eContrast,
        is_dark: bool,
    ) -> &[[Color32; 2]; 9] {
        let key = (scheme, contrast, is_dark);
        if self.preset_swatch_cache_key != Some(key) {
            for (idx, &preset) in M3eColorPreset::ALL.iter().enumerate() {
                let pal = palette_for_preset(preset, scheme, contrast, is_dark);
                let seed = preset.seed_rgb();
                self.preset_swatches[idx] = [pal.primary, Color32::from_rgb(seed[0], seed[1], seed[2])];
            }
            self.preset_swatch_cache_key = Some(key);
        }
        &self.preset_swatches
    }

    fn sync_hex_from_config(&mut self, config_hex: &str) {
        if self.synced_hex != config_hex {
            self.hex_input = config_hex.to_string();
            self.synced_hex = config_hex.to_string();
        }
    }

    fn set_hex(&mut self, normalized_hex: &str) {
        self.hex_input = normalized_hex.to_string();
        self.synced_hex = normalized_hex.to_string();
    }
}

/// Read-only frame inputs supplied by `M3eShell` to the settings drawer.
pub struct M3eSettingsInput<'a> {
    pub palette: &'a M3ePalette,
    pub seed: [u8; 3],
    pub lang: AppLanguage,
    pub is_dark: bool,
    pub edit_mode: bool,
    pub wallpaper_loading: bool,
    pub wallpaper_error: Option<&'a str>,
}

/// Actions emitted by the settings drawer during a frame.
#[derive(Default)]
pub struct M3eSettingsOutput {
    pub config_changed: bool,
    pub close_requested: bool,
    pub pick_wallpaper: bool,
    pub clear_wallpaper: bool,
    pub toggle_edit_mode: bool,
    pub apply_bento_preset: Option<&'static str>,
    pub reset_bento_layout: bool,
    pub switch_to_classic: bool,
    pub needs_repaint: bool,
}

#[inline]
fn mono_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

#[inline]
fn sub_item_rounding(is_first: bool, is_last: bool) -> CornerRadius {
    match (is_first, is_last) {
        (true, true) => CornerRadius::same(14),
        (true, false) => CornerRadius {
            nw: 14,
            ne: 14,
            sw: 4,
            se: 4,
        },
        (false, false) => CornerRadius::same(4),
        (false, true) => CornerRadius {
            nw: 4,
            ne: 4,
            sw: 14,
            se: 14,
        },
    }
}

/// Renders the M3E slide-over Settings Side Sheet on `Order::Foreground` when `open == true`.
///
/// When `open == false`, returns immediately without emitting any layers or shapes.
pub fn render_m3e_settings_drawer(
    ctx: &egui::Context,
    open: bool,
    appearance: &mut AppearanceConfig,
    drawer_state: &mut M3eSettingsDrawerState,
    input: M3eSettingsInput<'_>,
) -> M3eSettingsOutput {
    let mut out = M3eSettingsOutput::default();
    if !open {
        return out;
    }

    drawer_state.sync_hex_from_config(&appearance.m3e.custom_seed_hex);
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        out.close_requested = true;
    }

    let screen = ctx.screen_rect();
    if screen.width() <= 0.0 || screen.height() <= 0.0 {
        return out;
    }

    let sheet_w = 384.0_f32
        .min((screen.width() - 48.0).max(280.0))
        .min(screen.width());
    let sheet_rect = Rect::from_min_max(
        pos2(screen.right() - sheet_w, screen.top()),
        pos2(screen.right(), screen.bottom()),
    );

    // Full-screen tonal backdrop scrim; clicking outside the sheet closes the drawer.
    egui::Area::new(Id::new("bong_m3e_settings_scrim"))
        .order(Order::Foreground)
        .movable(false)
        .constrain(false)
        .fade_in(false)
        .fixed_pos(screen.min)
        .default_size(screen.size())
        .show(ctx, |ui| {
            ui.painter()
                .rect_filled(screen, CornerRadius::ZERO, unorm_black(0.32));
            let left_rect = Rect::from_min_max(
                screen.min,
                pos2(sheet_rect.left().max(screen.left()), screen.max.y),
            );
            if left_rect.width() > 0.0
                && left_rect.height() > 0.0
                && ui.allocate_rect(left_rect, Sense::click()).clicked()
            {
                out.close_requested = true;
            }
        });

    let sheet_resp = egui::Area::new(Id::new("bong_m3e_settings_sheet"))
        .order(Order::Foreground)
        .movable(false)
        .constrain(false)
        .fade_in(false)
        .fixed_pos(sheet_rect.min)
        .default_size(sheet_rect.size())
        .show(ctx, |ui| {
            ui.set_clip_rect(sheet_rect);
            Frame::new()
                .fill(input.palette.surface_container_low)
                .corner_radius(CornerRadius {
                    nw: 28,
                    sw: 28,
                    ne: 0,
                    se: 0,
                })
                .stroke(Stroke::NONE)
                .inner_margin(Margin::ZERO)
                .show(ui, |ui| {
                    ui.set_min_size(sheet_rect.size());
                    ui.set_max_size(sheet_rect.size());

                    render_drawer_header(ui, input.palette, input.lang, &mut out);

                    crate::ui::classic::widgets::show_vertical_scroll(
                        ui,
                        "bong_m3e_settings_scroll",
                        false,
                        |ui| {
                            Frame::new()
                                .inner_margin(Margin {
                                    left: 16,
                                    right: 16,
                                    top: 4,
                                    bottom: 20,
                                })
                                .show(ui, |ui| {
                                    ui.set_width((sheet_w - 32.0).max(200.0));
                                    ui.spacing_mut().item_spacing.y = 12.0;

                                    render_card_ui_family_and_mode(
                                        ui,
                                        appearance,
                                        drawer_state,
                                        &input,
                                        &mut out,
                                    );
                                    render_card_color_schemes(
                                        ui,
                                        appearance,
                                        drawer_state,
                                        &input,
                                        &mut out,
                                    );
                                    render_card_contrast_and_seed(
                                        ui,
                                        appearance,
                                        drawer_state,
                                        &input,
                                        &mut out,
                                    );
                                    render_card_wallpaper(
                                        ui,
                                        appearance,
                                        drawer_state,
                                        &input,
                                        &mut out,
                                    );
                                    render_card_album_shape(ui, appearance, &input, &mut out);
                                    render_card_motion_and_bento(
                                        ui,
                                        appearance,
                                        drawer_state,
                                        &input,
                                        &mut out,
                                    );
                                });
                        },
                    );
                });
        });

    ctx.move_to_top(sheet_resp.response.layer_id);
    out
}

fn render_drawer_header(
    ui: &mut Ui,
    palette: &M3ePalette,
    lang: AppLanguage,
    out: &mut M3eSettingsOutput,
) {
    Frame::new()
        .inner_margin(Margin {
            left: 20,
            right: 16,
            top: 16,
            bottom: 10,
        })
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(m3e_text(lang, M3eTextKey::M3eSettings))
                        .font(font_semibold(ui.ctx(), 18.0))
                        .color(palette.on_surface),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let (rect, resp) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::click());
                    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                    let rounding = CornerRadius::same(17);
                    ui.painter()
                        .rect_filled(rect, rounding, palette.surface_container_high);
                    if resp.is_pointer_button_down_on() {
                        ui.painter().rect_filled(
                            rect,
                            rounding,
                            unorm_tint(palette.on_surface, 0.12),
                        );
                    } else if resp.hovered() {
                        ui.painter().rect_filled(
                            rect,
                            rounding,
                            unorm_tint(palette.on_surface, 0.08),
                        );
                    }
                    vector::paint_icon(
                        ui.painter(),
                        IconKey::Close,
                        rect.center(),
                        15.0,
                        palette.on_surface,
                    );
                    if resp.clicked() {
                        out.close_requested = true;
                    }
                });
            });
        });
}

fn grouped_card(ui: &mut Ui, palette: &M3ePalette, add_contents: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(palette.surface_container)
        .corner_radius(CornerRadius::same(20))
        .stroke(Stroke::NONE)
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 3.0;
            add_contents(ui);
        });
}

fn grouped_sub_item(
    ui: &mut Ui,
    palette: &M3ePalette,
    is_first: bool,
    is_last: bool,
    add_contents: impl FnOnce(&mut Ui),
) {
    Frame::new()
        .fill(palette.surface_container_high)
        .corner_radius(sub_item_rounding(is_first, is_last))
        .stroke(Stroke::NONE)
        .inner_margin(Margin {
            left: 12,
            right: 12,
            top: 10,
            bottom: 10,
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add_contents(ui);
        });
}

fn has_custom_fonts(ctx: &egui::Context) -> bool {
    ctx.fonts(|f| {
        f.families()
            .iter()
            .any(|fam| *fam == FontFamily::Name("semibold".into()))
    })
}

fn font_semibold(ctx: &egui::Context, size: f32) -> FontId {
    if has_custom_fonts(ctx) {
        fonts::semibold(size)
    } else {
        FontId::new(size, FontFamily::Proportional)
    }
}

fn font_medium(ctx: &egui::Context, size: f32) -> FontId {
    if has_custom_fonts(ctx) {
        fonts::medium(size)
    } else {
        FontId::new(size, FontFamily::Proportional)
    }
}

fn section_label(ui: &mut Ui, palette: &M3ePalette, text: &str) {
    ui.label(
        RichText::new(text)
            .font(font_medium(ui.ctx(), 12.5))
            .color(palette.on_surface_variant),
    );
    ui.add_space(6.0);
}

fn tonal_pill_button(
    ui: &mut Ui,
    label: &str,
    enabled: bool,
    fill: Color32,
    fg: Color32,
    size: Vec2,
) -> bool {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, mut resp) = ui.allocate_exact_size(size, sense);
    if enabled {
        resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    }
    let rounding = CornerRadius::same((size.y * 0.5).round().clamp(4.0, 24.0) as u8);
    let bg = if enabled {
        fill
    } else {
        unorm_tint(fill, 0.45)
    };
    let text_col = if enabled { fg } else { unorm_tint(fg, 0.50) };
    ui.painter().rect_filled(rect, rounding, bg);
    if enabled {
        if resp.is_pointer_button_down_on() {
            ui.painter()
                .rect_filled(rect, rounding, unorm_tint(fg, 0.12));
        } else if resp.hovered() {
            ui.painter()
                .rect_filled(rect, rounding, unorm_tint(fg, 0.08));
        }
    }
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        font_medium(ui.ctx(), 12.0),
        text_col,
    );
    enabled && resp.clicked()
}

fn render_card_ui_family_and_mode(
    ui: &mut Ui,
    appearance: &mut AppearanceConfig,
    drawer_state: &mut M3eSettingsDrawerState,
    input: &M3eSettingsInput<'_>,
    out: &mut M3eSettingsOutput,
) {
    let p = input.palette;
    let lang = input.lang;
    let motion = appearance.m3e.motion_preset;
    grouped_card(ui, p, |ui| {
        grouped_sub_item(ui, p, true, false, |ui| {
            section_label(ui, p, m3e_text(lang, M3eTextKey::UiFamily));
            let opts = [
                (
                    UiFamily::Classic,
                    m3e_ui_family_label(lang, UiFamily::Classic),
                ),
                (
                    UiFamily::M3eExpressive,
                    m3e_ui_family_label(lang, UiFamily::M3eExpressive),
                ),
            ];
            let (picked, seg_rep) = controls::m3e_segmented_control(
                ui,
                &opts,
                appearance.ui_family,
                p,
                motion,
                &mut drawer_state.ui_family_seg,
            );
            out.needs_repaint |= seg_rep;
            if let Some(chosen) = picked {
                match chosen {
                    UiFamily::Classic => {
                        appearance.ui_family = UiFamily::Classic;
                        out.switch_to_classic = true;
                        out.config_changed = true;
                    }
                    UiFamily::M3eExpressive => {
                        if appearance.ui_family != UiFamily::M3eExpressive {
                            appearance.ui_family = UiFamily::M3eExpressive;
                            out.config_changed = true;
                        }
                    }
                }
            }
        });

        grouped_sub_item(ui, p, false, true, |ui| {
            section_label(ui, p, tr(lang, "Chế độ nền", "Theme mode"));
            let opts = [
                (true, m3e_text(lang, M3eTextKey::DarkMode)),
                (false, m3e_text(lang, M3eTextKey::LightMode)),
            ];
            let (picked, seg_rep) = controls::m3e_segmented_control(
                ui,
                &opts,
                input.is_dark,
                p,
                motion,
                &mut drawer_state.theme_mode_seg,
            );
            out.needs_repaint |= seg_rep;
            if let Some(dark) = picked {
                let target_mode = if dark {
                    ThemeMode::Dark
                } else {
                    ThemeMode::Light
                };
                if appearance.theme_mode != target_mode {
                    appearance.theme_mode = target_mode;
                    out.config_changed = true;
                }
            }
        });
    });
}

fn render_card_color_schemes(
    ui: &mut Ui,
    appearance: &mut AppearanceConfig,
    drawer_state: &mut M3eSettingsDrawerState,
    input: &M3eSettingsInput<'_>,
    out: &mut M3eSettingsOutput,
) {
    let p = input.palette;
    let lang = input.lang;
    let preset_swatches = *drawer_state.preset_swatches_for(
        appearance.m3e.color_scheme,
        appearance.m3e.contrast,
        input.is_dark,
    );
    let swatches = *drawer_state.swatches_for(input.seed, appearance.m3e.contrast, input.is_dark);

    grouped_card(ui, p, |ui| {
        grouped_sub_item(ui, p, true, false, |ui| {
            section_label(ui, p, m3e_text(lang, M3eTextKey::ColorPresets));

            let cols = 3usize;
            let gap = 6.0;
            let avail = ui.available_width();
            let card_w = ((avail - gap * (cols - 1) as f32) / cols as f32).max(70.0);
            let card_h = 58.0;

            for row in 0..3 {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for col in 0..cols {
                        let idx = row * cols + col;
                        if let Some(&preset) = M3eColorPreset::ALL.get(idx) {
                            let active = appearance.m3e.seed_source == M3eSeedSource::Preset
                                && appearance.m3e.color_preset == preset;
                            let (rect, resp) =
                                ui.allocate_exact_size(vec2(card_w, card_h), Sense::click());
                            let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                            let rounding = CornerRadius::same(12);
                            let (bg, fg) = if active {
                                (p.secondary_container, p.on_secondary_container)
                            } else {
                                (p.surface_container, p.on_surface)
                            };
                            ui.painter().rect_filled(rect, rounding, bg);
                            if resp.is_pointer_button_down_on() {
                                ui.painter()
                                    .rect_filled(rect, rounding, unorm_tint(fg, 0.12));
                            } else if resp.hovered() {
                                ui.painter()
                                    .rect_filled(rect, rounding, unorm_tint(fg, 0.08));
                            }

                            let [primary_col, seed_col] = preset_swatches[idx];
                            let swatch_center = pos2(rect.center().x, rect.top() + 17.0);
                            ui.painter().circle_filled(swatch_center, 9.0, primary_col);
                            ui.painter().circle_filled(swatch_center, 4.0, seed_col);

                            let label = m3e_color_preset_label(lang, preset);
                            let galley = ui.painter().layout(
                                label.to_string(),
                                font_medium(ui.ctx(), 11.0),
                                fg,
                                (card_w - 10.0).max(32.0),
                            );
                            let tx = rect.center().x - galley.size().x * 0.5;
                            let ty = rect.top() + 30.0;
                            ui.painter().galley(pos2(tx, ty), galley, fg);

                            if resp.clicked()
                                && (appearance.m3e.seed_source != M3eSeedSource::Preset
                                    || appearance.m3e.color_preset != preset)
                            {
                                appearance.m3e.color_preset = preset;
                                appearance.m3e.seed_source = M3eSeedSource::Preset;
                                out.config_changed = true;
                            }
                        }
                    }
                });
                if row < 2 {
                    ui.add_space(6.0);
                }
            }
        });

        grouped_sub_item(ui, p, false, true, |ui| {
            section_label(ui, p, m3e_text(lang, M3eTextKey::ColorScheme));

            let cols = 3usize;
            let gap = 6.0;
            let avail = ui.available_width();
            let card_w = ((avail - gap * (cols - 1) as f32) / cols as f32).max(70.0);
            let card_h = 56.0;

            for row in 0..3 {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for col in 0..cols {
                        let idx = row * cols + col;
                        if let Some(&scheme) = M3eColorScheme::ALL.get(idx) {
                            let active = appearance.m3e.color_scheme == scheme;
                            let (rect, resp) =
                                ui.allocate_exact_size(vec2(card_w, card_h), Sense::click());
                            let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                            let rounding = CornerRadius::same(12);
                            let (bg, fg) = if active {
                                (p.secondary_container, p.on_secondary_container)
                            } else {
                                (p.surface_container, p.on_surface)
                            };
                            ui.painter().rect_filled(rect, rounding, bg);
                            if resp.is_pointer_button_down_on() {
                                ui.painter()
                                    .rect_filled(rect, rounding, unorm_tint(fg, 0.12));
                            } else if resp.hovered() {
                                ui.painter()
                                    .rect_filled(rect, rounding, unorm_tint(fg, 0.08));
                            }

                            let dots = swatches[idx];
                            let dot_y = rect.top() + 14.0;
                            let cx = rect.center().x;
                            for (d_idx, &dot_col) in dots.iter().enumerate() {
                                let dx = (d_idx as f32 - 1.0) * 14.0;
                                ui.painter()
                                    .circle_filled(pos2(cx + dx, dot_y), 5.0, dot_col);
                            }

                            let label = m3e_scheme_label(lang, scheme);
                            let galley = ui.painter().layout(
                                label.to_string(),
                                font_medium(ui.ctx(), 11.0),
                                fg,
                                (card_w - 10.0).max(32.0),
                            );
                            let tx = rect.center().x - galley.size().x * 0.5;
                            let ty = rect.top() + 26.0;
                            ui.painter().galley(pos2(tx, ty), galley, fg);

                            if resp.clicked() && appearance.m3e.color_scheme != scheme {
                                appearance.m3e.color_scheme = scheme;
                                out.config_changed = true;
                            }
                        }
                    }
                });
                if row < 2 {
                    ui.add_space(6.0);
                }
            }
        });
    });
}

fn render_card_contrast_and_seed(
    ui: &mut Ui,
    appearance: &mut AppearanceConfig,
    drawer_state: &mut M3eSettingsDrawerState,
    input: &M3eSettingsInput<'_>,
    out: &mut M3eSettingsOutput,
) {
    let p = input.palette;
    let lang = input.lang;
    let motion = appearance.m3e.motion_preset;
    let show_custom = appearance.m3e.seed_source == M3eSeedSource::Custom;

    grouped_card(ui, p, |ui| {
        grouped_sub_item(ui, p, true, false, |ui| {
            section_label(ui, p, m3e_text(lang, M3eTextKey::Contrast));
            let opts = [
                (
                    M3eContrast::Standard,
                    m3e_contrast_label(lang, M3eContrast::Standard),
                ),
                (
                    M3eContrast::Medium,
                    m3e_contrast_label(lang, M3eContrast::Medium),
                ),
                (
                    M3eContrast::High,
                    m3e_contrast_label(lang, M3eContrast::High),
                ),
            ];
            let (picked, seg_rep) = controls::m3e_segmented_control(
                ui,
                &opts,
                appearance.m3e.contrast,
                p,
                motion,
                &mut drawer_state.contrast_seg,
            );
            out.needs_repaint |= seg_rep;
            if let Some(chosen) = picked {
                if appearance.m3e.contrast != chosen {
                    appearance.m3e.contrast = chosen;
                    out.config_changed = true;
                }
            }
        });

        grouped_sub_item(ui, p, false, !show_custom, |ui| {
            section_label(ui, p, m3e_text(lang, M3eTextKey::SeedSource));
            let opts = [
                (
                    M3eSeedSource::AlbumArt,
                    m3e_seed_source_label(lang, M3eSeedSource::AlbumArt),
                ),
                (
                    M3eSeedSource::Preset,
                    m3e_seed_source_label(lang, M3eSeedSource::Preset),
                ),
                (
                    M3eSeedSource::Wallpaper,
                    m3e_seed_source_label(lang, M3eSeedSource::Wallpaper),
                ),
                (
                    M3eSeedSource::Custom,
                    m3e_seed_source_label(lang, M3eSeedSource::Custom),
                ),
            ];
            let (picked, seg_rep) = controls::m3e_segmented_control(
                ui,
                &opts,
                appearance.m3e.seed_source,
                p,
                motion,
                &mut drawer_state.seed_source_seg,
            );
            out.needs_repaint |= seg_rep;
            if let Some(chosen) = picked {
                if appearance.m3e.seed_source != chosen {
                    appearance.m3e.seed_source = chosen;
                    out.config_changed = true;
                }
            }
        });

        if show_custom {
            grouped_sub_item(ui, p, false, true, |ui| {
                section_label(ui, p, m3e_text(lang, M3eTextKey::CustomColor));

                let parsed_input = parse_hex_rgb(&drawer_state.hex_input);
                let preview_rgb = parsed_input
                    .or_else(|| parse_hex_rgb(&appearance.m3e.custom_seed_hex))
                    .unwrap_or(input.seed);
                let preview_col =
                    Color32::from_rgb(preview_rgb[0], preview_rgb[1], preview_rgb[2]);

                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    let (sw_rect, _) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::hover());
                    ui.painter()
                        .circle_filled(sw_rect.center(), 13.0, preview_col);

                    let field_w = (ui.available_width() - 4.0).max(120.0);
                    Frame::new()
                        .fill(p.surface_container)
                        .corner_radius(CornerRadius::same(10))
                        .stroke(Stroke::NONE)
                        .inner_margin(Margin {
                            left: 10,
                            right: 10,
                            top: 6,
                            bottom: 6,
                        })
                        .show(ui, |ui| {
                            let edit = egui::TextEdit::singleline(&mut drawer_state.hex_input)
                                .id(Id::new("bong_m3e_custom_hex_input"))
                                .font(mono_font(13.0))
                                .frame(false)
                                .text_color(if parsed_input.is_some() {
                                    p.on_surface
                                } else {
                                    p.error
                                })
                                .hint_text(
                                    RichText::new("#B9D89C")
                                        .font(mono_font(13.0))
                                        .color(p.on_surface_variant),
                                )
                                .desired_width((field_w - 20.0).max(80.0));
                            let resp = ui.add(edit);
                            if resp.changed() {
                                if let Some(rgb) = parse_hex_rgb(&drawer_state.hex_input) {
                                    let normalized = format_hex_rgb(rgb);
                                    if appearance.m3e.custom_seed_hex != normalized {
                                        appearance.m3e.custom_seed_hex = normalized.clone();
                                        out.config_changed = true;
                                    }
                                    drawer_state.synced_hex = normalized;
                                }
                            } else if resp.lost_focus() && parse_hex_rgb(&drawer_state.hex_input).is_none()
                            {
                                drawer_state.hex_input = appearance.m3e.custom_seed_hex.clone();
                                drawer_state.synced_hex = appearance.m3e.custom_seed_hex.clone();
                            }
                        });
                });

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    for hex in CURATED_HEX_SWATCHES {
                        if let Some(rgb) = parse_hex_rgb(hex) {
                            let col = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                            let active = appearance.m3e.custom_seed_hex.eq_ignore_ascii_case(hex);
                            let (rect, resp) =
                                ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
                            let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                            ui.painter().circle_filled(rect.center(), 10.0, col);
                            if active {
                                ui.painter().circle_stroke(
                                    rect.center(),
                                    11.5,
                                    Stroke::new(2.0_f32, p.on_surface),
                                );
                            }
                            if resp.clicked() {
                                appearance.m3e.custom_seed_hex = hex.to_string();
                                drawer_state.set_hex(hex);
                                out.config_changed = true;
                            }
                        }
                    }
                });
            });
        }
    });
}

fn render_card_wallpaper(
    ui: &mut Ui,
    appearance: &mut AppearanceConfig,
    drawer_state: &mut M3eSettingsDrawerState,
    input: &M3eSettingsInput<'_>,
    out: &mut M3eSettingsOutput,
) {
    let p = input.palette;
    let lang = input.lang;

    grouped_card(ui, p, |ui| {
        grouped_sub_item(ui, p, true, false, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(m3e_text(lang, M3eTextKey::Wallpaper))
                        .font(font_medium(ui.ctx(), 13.0))
                        .color(p.on_surface),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let (sw_resp, sw_rep) = controls::m3e_expressive_switch(
                        ui,
                        appearance.m3e.wallpaper_enabled,
                        p,
                        appearance.m3e.motion_preset,
                        &mut drawer_state.wallpaper_switch,
                    );
                    out.needs_repaint |= sw_rep;
                    if sw_resp.clicked() {
                        appearance.m3e.wallpaper_enabled = !appearance.m3e.wallpaper_enabled;
                        out.config_changed = true;
                    }
                });
            });

            ui.add_space(8.0);
            let file_label = appearance
                .m3e
                .wallpaper_path
                .as_deref()
                .map(|raw| {
                    Path::new(raw)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or(raw)
                })
                .unwrap_or_else(|| m3e_text(lang, M3eTextKey::WallpaperNone));
            ui.label(
                RichText::new(file_label)
                    .font(fonts::regular(12.0))
                    .color(p.on_surface),
            );
            ui.add_space(2.0);
            let hint_key = if input.wallpaper_loading {
                M3eTextKey::WallpaperLoading
            } else {
                M3eTextKey::WallpaperFormatHint
            };
            ui.label(
                RichText::new(m3e_text(lang, hint_key))
                    .font(fonts::regular(11.0))
                    .color(p.on_surface_variant),
            );

            ui.add_space(8.0);
            let gap = 8.0;
            let btn_w = ((ui.available_width() - gap) * 0.5).max(90.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                if tonal_pill_button(
                    ui,
                    m3e_text(lang, M3eTextKey::ChooseWallpaper),
                    !input.wallpaper_loading,
                    p.primary_container,
                    p.on_primary_container,
                    vec2(btn_w, 34.0),
                ) {
                    out.pick_wallpaper = true;
                }
                let has_wallpaper = appearance.m3e.wallpaper_path.is_some();
                if tonal_pill_button(
                    ui,
                    m3e_text(lang, M3eTextKey::ClearWallpaper),
                    has_wallpaper,
                    p.surface_container,
                    p.on_surface,
                    vec2(btn_w, 34.0),
                ) {
                    out.clear_wallpaper = true;
                }
            });

            if let Some(err) = input.wallpaper_error {
                ui.add_space(8.0);
                Frame::new()
                    .fill(p.error_container)
                    .corner_radius(CornerRadius::same(10))
                    .stroke(Stroke::NONE)
                    .inner_margin(Margin {
                        left: 10,
                        right: 10,
                        top: 7,
                        bottom: 7,
                    })
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(
                            RichText::new(err)
                                .font(fonts::regular(11.5))
                                .color(p.on_error_container),
                        );
                    });
            }
        });

        grouped_sub_item(ui, p, false, true, |ui| {
            if !appearance.m3e.wallpaper_scrim.is_finite() {
                appearance.m3e.wallpaper_scrim = M3E_SCRIM_DEFAULT;
            }
            let scrim = appearance
                .m3e
                .wallpaper_scrim
                .clamp(M3E_SCRIM_MIN, M3E_SCRIM_MAX);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(m3e_text(lang, M3eTextKey::BackgroundScrim))
                        .font(font_medium(ui.ctx(), 12.5))
                        .color(p.on_surface_variant),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{:.0}%", scrim * 100.0))
                            .font(mono_font(12.0))
                            .color(p.on_surface),
                    );
                });
            });
            ui.add_space(6.0);
            if let Some(next_scrim) = render_tonal_slider(
                ui,
                p,
                scrim,
                M3E_SCRIM_MIN,
                M3E_SCRIM_MAX,
                "bong_m3e_scrim_slider",
            ) {
                appearance.m3e.wallpaper_scrim = next_scrim;
                out.config_changed = true;
            }
        });
    });
}

fn render_tonal_slider(
    ui: &mut Ui,
    palette: &M3ePalette,
    value: f32,
    min: f32,
    max: f32,
    id_salt: &str,
) -> Option<f32> {
    let span = (max - min).max(1e-5);
    let norm = ((value - min) / span).clamp(0.0, 1.0);
    let w = ui.available_width().max(60.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 24.0), Sense::click_and_drag());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let _ = id_salt;

    let pad = 8.0;
    let x0 = rect.left() + pad;
    let x1 = (rect.right() - pad).max(x0 + 1.0);
    let track_w = (x1 - x0).max(1.0);
    let knob_x = x0 + norm * track_w;
    let cy = rect.center().y;

    let track_rect = Rect::from_min_max(pos2(x0, cy - 3.0), pos2(x1, cy + 3.0));
    ui.painter()
        .rect_filled(track_rect, CornerRadius::same(3), palette.surface_container);
    let active_rect = Rect::from_min_max(pos2(x0, cy - 3.0), pos2(knob_x, cy + 3.0));
    ui.painter()
        .rect_filled(active_rect, CornerRadius::same(3), palette.primary);

    let thumb_r = if resp.dragged() || resp.hovered() {
        8.5
    } else {
        7.0
    };
    ui.painter()
        .circle_filled(pos2(knob_x, cy), thumb_r, palette.primary);

    if (resp.clicked() || resp.dragged()) && rect.width() > 0.0 {
        if let Some(pos) = resp.interact_pointer_pos() {
            let t = ((pos.x - x0) / track_w).clamp(0.0, 1.0);
            let next = (min + t * span).clamp(min, max);
            if (next - value).abs() > 1e-4 {
                return Some(next);
            }
        }
    }
    None
}

fn render_card_album_shape(
    ui: &mut Ui,
    appearance: &mut AppearanceConfig,
    input: &M3eSettingsInput<'_>,
    out: &mut M3eSettingsOutput,
) {
    let p = input.palette;
    let lang = input.lang;
    let current = M3eShapeKind::from_id(&appearance.m3e.album_shape);

    grouped_card(ui, p, |ui| {
        grouped_sub_item(ui, p, true, true, |ui| {
            section_label(ui, p, m3e_text(lang, M3eTextKey::AlbumShape));

            let cols = 4usize;
            let gap = 8.0;
            let avail = ui.available_width();
            let tile_w = ((avail - gap * (cols - 1) as f32) / cols as f32).max(48.0);
            let tile_h = 54.0;

            for row in 0..2 {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for col in 0..cols {
                        let idx = row * cols + col;
                        if let Some(&shape) = M3eShapeKind::ALBUM_PICKER_SHAPES.get(idx) {
                            let selected = current == shape;
                            let (rect, resp) =
                                ui.allocate_exact_size(vec2(tile_w, tile_h), Sense::click());
                            let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                            let rounding = CornerRadius::same(14);
                            let (bg, shape_fill) = if selected {
                                (p.primary_container, p.primary)
                            } else {
                                (p.surface_container, p.on_surface_variant)
                            };
                            ui.painter().rect_filled(rect, rounding, bg);
                            if resp.is_pointer_button_down_on() {
                                ui.painter().rect_filled(
                                    rect,
                                    rounding,
                                    unorm_tint(shape_fill, 0.12),
                                );
                            } else if resp.hovered() {
                                ui.painter().rect_filled(
                                    rect,
                                    rounding,
                                    unorm_tint(shape_fill, 0.08),
                                );
                            }

                            let preview_dim = tile_h.min(tile_w) * 0.62;
                            let preview_rect =
                                Rect::from_center_size(rect.center(), Vec2::splat(preview_dim));
                            shapes::paint_morphed_artwork(
                                ui.painter(),
                                preview_rect,
                                shape.polygon(),
                                None,
                                shape_fill,
                                Color32::WHITE,
                            );

                            if resp.clicked() && appearance.m3e.album_shape != shape.id() {
                                appearance.m3e.album_shape = shape.id().to_string();
                                out.config_changed = true;
                            }
                        }
                    }
                });
                if row == 0 {
                    ui.add_space(8.0);
                }
            }
        });
    });
}

fn render_card_motion_and_bento(
    ui: &mut Ui,
    appearance: &mut AppearanceConfig,
    drawer_state: &mut M3eSettingsDrawerState,
    input: &M3eSettingsInput<'_>,
    out: &mut M3eSettingsOutput,
) {
    let p = input.palette;
    let lang = input.lang;

    grouped_card(ui, p, |ui| {
        grouped_sub_item(ui, p, true, false, |ui| {
            section_label(ui, p, m3e_text(lang, M3eTextKey::MotionPreset));
            let opts = [
                (
                    M3eMotionPreset::Expressive,
                    m3e_motion_preset_label(lang, M3eMotionPreset::Expressive),
                ),
                (
                    M3eMotionPreset::Standard,
                    m3e_motion_preset_label(lang, M3eMotionPreset::Standard),
                ),
                (
                    M3eMotionPreset::Fluid,
                    m3e_motion_preset_label(lang, M3eMotionPreset::Fluid),
                ),
            ];
            let (picked, seg_rep) = controls::m3e_segmented_control(
                ui,
                &opts,
                appearance.m3e.motion_preset,
                p,
                appearance.m3e.motion_preset,
                &mut drawer_state.motion_seg,
            );
            out.needs_repaint |= seg_rep;
            if let Some(chosen) = picked {
                if appearance.m3e.motion_preset != chosen {
                    appearance.m3e.motion_preset = chosen;
                    out.config_changed = true;
                }
            }
        });

        grouped_sub_item(ui, p, false, false, |ui| {
            section_label(ui, p, m3e_text(lang, M3eTextKey::BentoPreset));
            let active_preset: &'static str = BENTO_PRESETS
                .iter()
                .map(|(id, _)| *id)
                .find(|id| *id == appearance.m3e.bento_preset.as_str())
                .unwrap_or(BENTO_PRESETS[0].0);
            let opts = [
                (
                    BENTO_PRESETS[0].0,
                    m3e_text(lang, BENTO_PRESETS[0].1),
                ),
                (
                    BENTO_PRESETS[1].0,
                    m3e_text(lang, BENTO_PRESETS[1].1),
                ),
                (
                    BENTO_PRESETS[2].0,
                    m3e_text(lang, BENTO_PRESETS[2].1),
                ),
            ];
            let (picked, seg_rep) = controls::m3e_segmented_control(
                ui,
                &opts,
                active_preset,
                p,
                appearance.m3e.motion_preset,
                &mut drawer_state.bento_seg,
            );
            out.needs_repaint |= seg_rep;
            if let Some(chosen) = picked {
                appearance.m3e.bento_preset = chosen.to_string();
                out.apply_bento_preset = Some(chosen);
                out.config_changed = true;
            }
        });

        grouped_sub_item(ui, p, false, true, |ui| {
            let gap = 8.0;
            let btn_w = ((ui.available_width() - gap) * 0.5).max(90.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                let edit_label = if input.edit_mode {
                    m3e_text(lang, M3eTextKey::Done)
                } else {
                    m3e_text(lang, M3eTextKey::EditLayout)
                };
                let (edit_bg, edit_fg) = if input.edit_mode {
                    (p.primary, p.on_primary)
                } else {
                    (p.secondary_container, p.on_secondary_container)
                };
                if tonal_pill_button(ui, edit_label, true, edit_bg, edit_fg, vec2(btn_w, 34.0)) {
                    out.toggle_edit_mode = true;
                }
                if tonal_pill_button(
                    ui,
                    m3e_text(lang, M3eTextKey::ResetLayout),
                    true,
                    p.surface_container,
                    p.on_surface,
                    vec2(btn_w, 34.0),
                ) {
                    out.reset_bento_layout = true;
                }
            });
        });
    });
}

/// Encodes a Win32 `GetOpenFileNameW` filter string (`label\0pattern\0\0`) in UTF-16.
pub fn format_win32_filter_utf16(label: &str, pattern: &str) -> Vec<u16> {
    let mut out: Vec<u16> = label.encode_utf16().filter(|&u| u != 0).collect();
    out.push(0);
    out.extend(pattern.encode_utf16().filter(|&u| u != 0));
    out.push(0);
    out.push(0);
    out
}

#[cfg(windows)]
#[repr(C)]
struct OpenFileNameW {
    l_struct_size: u32,
    hwnd_owner: *mut std::ffi::c_void,
    h_instance: *mut std::ffi::c_void,
    lpstr_filter: *const u16,
    lpstr_custom_filter: *mut u16,
    n_max_cust_filter: u32,
    n_filter_index: u32,
    lpstr_file: *mut u16,
    n_max_file: u32,
    lpstr_file_title: *mut u16,
    n_max_file_title: u32,
    lpstr_initial_dir: *const u16,
    lpstr_title: *const u16,
    flags: u32,
    n_file_offset: u16,
    n_file_extension: u16,
    lpstr_def_ext: *const u16,
    l_cust_data: isize,
    lpfn_hook: *const std::ffi::c_void,
    lp_template_name: *const u16,
    pv_reserved: *mut std::ffi::c_void,
    dw_reserved: u32,
    flags_ex: u32,
}

#[cfg(windows)]
#[link(name = "comdlg32")]
extern "system" {
    fn GetOpenFileNameW(lpofn: *mut OpenFileNameW) -> i32;
}

#[cfg(windows)]
struct PickerComGuard {
    should_uninit: bool,
}

#[cfg(windows)]
impl Drop for PickerComGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            // SAFETY: Paired with a successful `CoInitializeEx` on this worker thread.
            unsafe { windows::Win32::System::Com::CoUninitialize() };
        }
    }
}

/// Opens the native Windows file picker filtered strictly to PNG and JPG images.
#[cfg(windows)]
pub fn pick_wallpaper_file_native(lang: AppLanguage) -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};

    const OFN_EXPLORER: u32 = 0x0008_0000;
    const OFN_FILEMUSTEXIST: u32 = 0x0000_1000;
    const OFN_PATHMUSTEXIST: u32 = 0x0000_0800;
    const OFN_NOCHANGEDIR: u32 = 0x0000_0008;
    const OFN_HIDEREADONLY: u32 = 0x0000_0004;

    // SAFETY: Initialize STA COM for the Vista/Win11 Explorer file dialog on this picker thread.
    let co_hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let _com_guard = PickerComGuard {
        should_uninit: co_hr.is_ok(),
    };

    let filter = format_win32_filter_utf16(
        "PNG / JPG (*.png;*.jpg;*.jpeg)",
        "*.png;*.jpg;*.jpeg",
    );
    let title: Vec<u16> = m3e_text(lang, M3eTextKey::ChooseWallpaper)
        .encode_utf16()
        .filter(|&u| u != 0)
        .chain(std::iter::once(0))
        .collect();
    let mut file_buf = [0u16; 4096];

    let mut ofn = OpenFileNameW {
        l_struct_size: std::mem::size_of::<OpenFileNameW>() as u32,
        hwnd_owner: std::ptr::null_mut(),
        h_instance: std::ptr::null_mut(),
        lpstr_filter: filter.as_ptr(),
        lpstr_custom_filter: std::ptr::null_mut(),
        n_max_cust_filter: 0,
        n_filter_index: 1,
        lpstr_file: file_buf.as_mut_ptr(),
        n_max_file: file_buf.len() as u32,
        lpstr_file_title: std::ptr::null_mut(),
        n_max_file_title: 0,
        lpstr_initial_dir: std::ptr::null(),
        lpstr_title: title.as_ptr(),
        flags: OFN_EXPLORER
            | OFN_FILEMUSTEXIST
            | OFN_PATHMUSTEXIST
            | OFN_NOCHANGEDIR
            | OFN_HIDEREADONLY,
        n_file_offset: 0,
        n_file_extension: 0,
        lpstr_def_ext: std::ptr::null(),
        l_cust_data: 0,
        lpfn_hook: std::ptr::null(),
        lp_template_name: std::ptr::null(),
        pv_reserved: std::ptr::null_mut(),
        dw_reserved: 0,
        flags_ex: 0,
    };

    // SAFETY: `ofn` points to valid stack-owned UTF-16 buffers (`filter`, `title`, `file_buf`)
    // for the duration of the modal `GetOpenFileNameW` call, with `l_struct_size` matching `OPENFILENAMEW`.
    let ok = unsafe { GetOpenFileNameW(&mut ofn) };
    if ok == 0 {
        return None;
    }

    let len = file_buf.iter().position(|&u| u == 0).unwrap_or(file_buf.len());
    if len == 0 {
        return None;
    }
    Some(PathBuf::from(OsString::from_wide(&file_buf[..len])))
}

#[cfg(not(windows))]
pub fn pick_wallpaper_file_native(_lang: AppLanguage) -> Option<PathBuf> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use bong::config::DEFAULT_M3E_SEED;
    use egui::{PointerButton, Shape};

    fn collect_rendered_text(shapes: &[egui::epaint::ClippedShape]) -> String {
        fn walk(shape: &Shape, out: &mut String) {
            match shape {
                Shape::Text(ts) => {
                    out.push_str(&ts.galley.job.text);
                    out.push('\n');
                }
                Shape::Vec(children) => {
                    for child in children {
                        walk(child, out);
                    }
                }
                _ => {}
            }
        }
        let mut text = String::new();
        for cs in shapes {
            walk(&cs.shape, &mut text);
        }
        text
    }

    #[test]
    fn win32_filter_utf16_only_includes_png_and_jpg_and_double_terminates() {
        let encoded = format_win32_filter_utf16(
            "PNG / JPG (*.png;*.jpg;*.jpeg)",
            "*.png;*.jpg;*.jpeg",
        );
        assert!(encoded.ends_with(&[0, 0]));

        let mut segments = encoded.split(|&u| u == 0);
        let label = String::from_utf16(segments.next().expect("label")).expect("utf16 label");
        let pattern =
            String::from_utf16(segments.next().expect("pattern")).expect("utf16 pattern");
        let term = segments.next().expect("terminator");
        assert_eq!(label, "PNG / JPG (*.png;*.jpg;*.jpeg)");
        assert_eq!(pattern, "*.png;*.jpg;*.jpeg");
        assert!(term.is_empty());
        assert!(!label.to_ascii_lowercase().contains("webp"));
        assert!(!pattern.to_ascii_lowercase().contains("webp"));

        #[cfg(all(windows, target_pointer_width = "64"))]
        assert_eq!(std::mem::size_of::<OpenFileNameW>(), 152);
    }

    #[test]
    fn settings_drawer_renders_all_controls_headless_without_panicking() {
        let ctx = egui::Context::default();
        fonts::configure_vietnamese_fonts(&ctx);

        let palette = generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let mut appearance = AppearanceConfig {
            ui_family: UiFamily::M3eExpressive,
            ..Default::default()
        };
        appearance.m3e.seed_source = M3eSeedSource::Custom;
        appearance.m3e.wallpaper_path = Some(r"C:\Wallpapers\forest.png".to_string());
        let mut drawer_state = M3eSettingsDrawerState::default();

        // Closed drawer must emit zero shapes and empty output.
        let mut closed_out = M3eSettingsOutput {
            config_changed: true,
            ..Default::default()
        };
        let closed_frame = ctx.run(egui::RawInput::default(), |ctx| {
            closed_out = render_m3e_settings_drawer(
                ctx,
                false,
                &mut appearance,
                &mut drawer_state,
                M3eSettingsInput {
                    palette: &palette,
                    seed: DEFAULT_M3E_SEED,
                    lang: AppLanguage::Vi,
                    is_dark: true,
                    edit_mode: false,
                    wallpaper_loading: false,
                    wallpaper_error: None,
                },
            );
        });
        assert!(closed_frame.shapes.is_empty());
        assert!(!closed_out.config_changed);
        assert!(!closed_out.close_requested);

        // Open drawer renders all presets, schemes, contrast levels, seed sources, and Bento presets.
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 2000.0));
        for lang in [AppLanguage::Vi, AppLanguage::En] {
            let mut open_out = M3eSettingsOutput::default();
            let mut frame = egui::FullOutput::default();
            for step in 0..2 {
                frame = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        time: Some(step as f64 * 0.1),
                        ..Default::default()
                    },
                    |ctx| {
                        open_out = render_m3e_settings_drawer(
                            ctx,
                            true,
                            &mut appearance,
                            &mut drawer_state,
                            M3eSettingsInput {
                                palette: &palette,
                                seed: DEFAULT_M3E_SEED,
                                lang,
                                is_dark: true,
                                edit_mode: true,
                                wallpaper_loading: false,
                                wallpaper_error: Some("Sample wallpaper error"),
                            },
                        );
                    },
                );
            }
            assert!(!open_out.close_requested);
            assert!(
                !open_out.needs_repaint,
                "settled drawer must report needs_repaint == false for {lang:?}"
            );
            let rendered = collect_rendered_text(&frame.shapes);

            assert!(
                rendered.contains(m3e_text(lang, M3eTextKey::ColorPresets)),
                "missing ColorPresets heading for {lang:?}"
            );
            for preset in M3eColorPreset::ALL {
                let label = m3e_color_preset_label(lang, preset);
                assert!(
                    rendered.contains(label),
                    "missing color preset label {label:?} for {lang:?}"
                );
            }
            for scheme in M3eColorScheme::ALL {
                let label = m3e_scheme_label(lang, scheme);
                assert!(
                    rendered.contains(label),
                    "missing scheme label {label:?} for {lang:?}"
                );
            }
            for contrast in M3eContrast::ALL {
                let label = m3e_contrast_label(lang, contrast);
                assert!(
                    rendered.contains(label),
                    "missing contrast label {label:?} for {lang:?}"
                );
            }
            for source in M3eSeedSource::ALL {
                let label = m3e_seed_source_label(lang, source);
                assert!(
                    rendered.contains(label),
                    "missing seed source label {label:?} for {lang:?}"
                );
            }
            for preset_key in [
                M3eTextKey::BentoCenterStage,
                M3eTextKey::BentoEditorialSplit,
                M3eTextKey::BentoMinimalZen,
            ] {
                let label = m3e_text(lang, preset_key);
                assert!(
                    rendered.contains(label),
                    "missing bento preset label {label:?} for {lang:?}"
                );
            }
            assert!(rendered.contains("Sample wallpaper error"));
            assert!(rendered.contains("forest.png"));
        }

        // Clicking scrim to the left of the drawer closes it.
        let scrim_click = pos2(120.0, 240.0);
        let mut click_close_out = M3eSettingsOutput::default();
        for pressed in [true, false] {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                events: vec![
                    egui::Event::PointerMoved(scrim_click),
                    egui::Event::PointerButton {
                        pos: scrim_click,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                click_close_out = render_m3e_settings_drawer(
                    ctx,
                    true,
                    &mut appearance,
                    &mut drawer_state,
                    M3eSettingsInput {
                        palette: &palette,
                        seed: DEFAULT_M3E_SEED,
                        lang: AppLanguage::Vi,
                        is_dark: true,
                        edit_mode: false,
                        wallpaper_loading: false,
                        wallpaper_error: None,
                    },
                );
            });
        }
        assert!(click_close_out.close_requested);
    }
}
