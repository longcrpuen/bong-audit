use std::sync::Arc;

use egui::epaint::Shadow;
use egui::{
    Color32, ColorImage, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Order,
    Rect, Stroke, TextureHandle, TextureOptions, TextStyle, pos2,
};

use crate::ui::preset::{
    AccentMode, AccentSource, AppearanceConfig, ClassicPreset, PresetId, ThemeMode, UiFontFamily,
};

/// Theme preset identifier (`Bông Warm` Classic; `M3eTonal` and `LinuxRice` reserved for
/// dedicated future theme waves).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(not(test), allow(dead_code))]
pub enum ThemePreset {
    #[default]
    BongWarm,
    M3eTonal,
    LinuxRice,
}

#[cfg_attr(not(test), allow(dead_code))]
impl ThemePreset {
    pub const ALL: [ThemePreset; 3] = [
        ThemePreset::BongWarm,
        ThemePreset::M3eTonal,
        ThemePreset::LinuxRice,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::BongWarm => "bong_warm",
            Self::M3eTonal => "m3e_tonal",
            Self::LinuxRice => "linux_rice",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "bong_warm" | "bongwarm" | "warm" => Some(Self::BongWarm),
            "m3e_tonal" | "m3etonal" | "tonal" => Some(Self::M3eTonal),
            "linux_rice" | "linuxrice" | "rice" => Some(Self::LinuxRice),
            _ => None,
        }
    }
}

pub const TEXT: Color32 = Color32::from_rgb(242, 240, 245);
#[cfg_attr(not(test), allow(dead_code))]
pub const TEXT_DIM: Color32 = Color32::from_rgb(178, 172, 186);
#[cfg_attr(not(test), allow(dead_code))]
pub const TEXT_FAINT: Color32 = Color32::from_rgb(130, 124, 140);
#[cfg_attr(not(test), allow(dead_code))]
pub const ACTIVE_TITLE_WARM: Color32 = Color32::from_rgb(255, 176, 133);

/// Theme palette + resolved Classic preset appearance tokens.
#[derive(Debug, Clone, Copy)]
pub struct BongTheme {
    pub preset: ThemePreset,
    pub classic: ClassicPreset,
    pub is_light: bool,
    pub accent_controls: bool,
    pub classic_titlebar: bool,
    pub centered_search_bar: bool,
    pub seek_knob_always: bool,
    pub anim_bg: bool,
    pub bg_speed: f32,
    pub bg_brightness: f32,
    pub flat_bg: bool,
    pub flat_color: Option<Color32>,
    pub sync_page_bg: bool,
    pub glass_on: bool,
    pub dim_bright: bool,
    pub anim_speed: f32,
    pub surface: Color32,
    pub surface_container_low: Color32,
    pub surface_container: Color32,
    pub surface_container_high: Color32,
    pub surface_container_highest: Color32,
    pub primary: Color32,
    pub on_primary: Color32,
    pub primary_container: Color32,
    pub on_primary_container: Color32,
    pub secondary_container: Color32,
    pub on_secondary_container: Color32,
    pub on_surface: Color32,
    pub on_surface_variant: Color32,
    pub text_faint: Color32,
    pub active_title: Color32,
    pub error: Color32,
    pub error_container: Color32,
}

impl BongTheme {
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn from_preset(preset: ThemePreset) -> Self {
        let classic = PresetId::YtmRs.spec();
        match preset {
            ThemePreset::BongWarm => Self {
                preset,
                classic,
                is_light: false,
                accent_controls: false,
                classic_titlebar: false,
                centered_search_bar: false,
                seek_knob_always: false,
                anim_bg: true,
                bg_speed: 1.0,
                bg_brightness: 1.0,
                flat_bg: false,
                flat_color: None,
                sync_page_bg: false,
                glass_on: true,
                dim_bright: true,
                anim_speed: 1.0,
                surface: Color32::from_rgb(0x12, 0x10, 0x0E),
                surface_container_low: Color32::from_rgb(0x1A, 0x17, 0x14),
                surface_container: Color32::from_rgb(0x21, 0x1D, 0x19),
                surface_container_high: Color32::from_rgb(0x2B, 0x26, 0x21),
                surface_container_highest: Color32::from_rgb(0x36, 0x30, 0x2A),
                primary: Color32::from_rgb(0xF2, 0x8B, 0x50),
                on_primary: Color32::from_rgb(0x2B, 0x11, 0x00),
                primary_container: Color32::from_rgb(0x54, 0x29, 0x0E),
                on_primary_container: Color32::from_rgb(0xFF, 0xDC, 0xC6),
                secondary_container: Color32::from_rgb(0x38, 0x2F, 0x28),
                on_secondary_container: TEXT,
                on_surface: TEXT,
                on_surface_variant: TEXT_DIM,
                text_faint: TEXT_FAINT,
                active_title: ACTIVE_TITLE_WARM,
                error: Color32::from_rgb(0xF2, 0xB8, 0xB5),
                error_container: Color32::from_rgb(0x5E, 0x1F, 0x1D),
            },
            ThemePreset::M3eTonal => Self {
                preset,
                classic,
                is_light: false,
                accent_controls: false,
                classic_titlebar: false,
                centered_search_bar: false,
                seek_knob_always: false,
                anim_bg: true,
                bg_speed: 1.0,
                bg_brightness: 1.0,
                flat_bg: false,
                flat_color: None,
                sync_page_bg: false,
                glass_on: true,
                dim_bright: true,
                anim_speed: 1.0,
                surface: Color32::from_rgb(0x11, 0x13, 0x18),
                surface_container_low: Color32::from_rgb(0x19, 0x1B, 0x21),
                surface_container: Color32::from_rgb(0x1E, 0x20, 0x27),
                surface_container_high: Color32::from_rgb(0x28, 0x2B, 0x33),
                surface_container_highest: Color32::from_rgb(0x33, 0x36, 0x40),
                primary: Color32::from_rgb(0xAD, 0xC6, 0xFF),
                on_primary: Color32::from_rgb(0x10, 0x2F, 0x60),
                primary_container: Color32::from_rgb(0x29, 0x46, 0x77),
                on_primary_container: Color32::from_rgb(0xD8, 0xE2, 0xFF),
                secondary_container: Color32::from_rgb(0x3C, 0x46, 0x59),
                on_secondary_container: TEXT,
                on_surface: TEXT,
                on_surface_variant: TEXT_DIM,
                text_faint: TEXT_FAINT,
                active_title: Color32::from_rgb(0xC4, 0xD7, 0xFF),
                error: Color32::from_rgb(0xFF, 0xB4, 0xAB),
                error_container: Color32::from_rgb(0x93, 0x00, 0x0A),
            },
            ThemePreset::LinuxRice => Self::linux_rice_from_seed([0x5E, 0xA8, 0xD8]),
        }
    }

    /// Resolves a complete WCAG AA Light or Dark theme from `AppearanceConfig` and active preset.
    pub fn from_appearance(
        cfg: &AppearanceConfig,
        cover_accent: Option<Color32>,
        sys_accent: Color32,
        sys_light: bool,
    ) -> Self {
        let classic = cfg.preset.spec();
        let is_light = match cfg.theme_mode {
            ThemeMode::System => sys_light,
            ThemeMode::Light => true,
            ThemeMode::Dark => false,
        };

        let preset_accent = match classic.accent {
            AccentMode::Cover => cover_accent.unwrap_or(Color32::from_rgb(0xF2, 0x8B, 0x50)),
            AccentMode::Fixed(c) => c,
            AccentMode::System => sys_accent,
        };
        let raw_accent = match cfg.accent_source {
            AccentSource::Cover => cover_accent.unwrap_or(preset_accent),
            AccentSource::Preset => preset_accent,
            AccentSource::Custom => cfg.custom_accent_color(),
        };

        let (
            surface,
            surface_container_low,
            surface_container,
            surface_container_high,
            surface_container_highest,
            on_surface,
            on_surface_variant,
            text_faint,
            error,
            error_container,
        ) = if is_light {
            let base = classic.solid_light;
            (
                base,
                mix_rgb(base, Color32::BLACK, 0.03),
                mix_rgb(base, Color32::BLACK, 0.06),
                mix_rgb(base, Color32::BLACK, 0.10),
                mix_rgb(base, Color32::BLACK, 0.14),
                Color32::from_rgb(22, 21, 26),
                Color32::from_rgb(76, 73, 84),
                Color32::from_rgb(108, 104, 116),
                Color32::from_rgb(0xB3, 0x26, 0x1E),
                Color32::from_rgb(0xF9, 0xDE, 0xDC),
            )
        } else {
            let base = classic.solid_dark;
            let lift = Color32::from_rgb(248, 245, 252);
            (
                base,
                mix_rgb(base, lift, 0.04),
                mix_rgb(base, lift, 0.07),
                mix_rgb(base, lift, 0.11),
                mix_rgb(base, lift, 0.16),
                TEXT,
                Color32::from_rgb(184, 179, 192),
                Color32::from_rgb(138, 132, 148),
                Color32::from_rgb(0xF2, 0xB8, 0xB5),
                Color32::from_rgb(0x5E, 0x1F, 0x1D),
            )
        };

        let (hue, chroma, _) = rgb_to_hct(raw_accent.r(), raw_accent.g(), raw_accent.b());
        let is_achromatic_white = chroma < 8.0 && relative_luminance(raw_accent) > 0.72;

        let (primary, on_primary, primary_container, on_primary_container, secondary_container, on_secondary_container, active_title) =
            if is_light {
                let primary = if is_achromatic_white {
                    Color32::from_rgb(28, 28, 34)
                } else if wcag_contrast(raw_accent, surface_container_high) >= 4.5 {
                    raw_accent
                } else {
                    hct_tone_color(hue, chroma.clamp(38.0, 78.0), 36.0)
                };
                let on_primary = if relative_luminance(primary) > 0.42 {
                    Color32::from_rgb(20, 20, 24)
                } else {
                    Color32::WHITE
                };
                let primary_container = mix_rgb(surface, primary, 0.16);
                let on_primary_container = if wcag_contrast(primary, primary_container) >= 4.5 {
                    primary
                } else {
                    on_surface
                };
                let secondary_container = mix_rgb(surface_container_high, primary, 0.08);
                (
                    primary,
                    on_primary,
                    primary_container,
                    on_primary_container,
                    secondary_container,
                    on_surface,
                    primary,
                )
            } else if is_achromatic_white {
                (
                    Color32::WHITE,
                    Color32::from_rgb(18, 18, 22),
                    Color32::from_rgb(56, 56, 64),
                    Color32::WHITE,
                    Color32::from_rgb(42, 42, 48),
                    Color32::WHITE,
                    Color32::WHITE,
                )
            } else {
                let primary = if wcag_contrast(raw_accent, surface_container_high) >= 4.5 {
                    raw_accent
                } else {
                    hct_tone_color(hue, chroma.clamp(40.0, 80.0), 74.0)
                };
                let on_primary = if relative_luminance(primary) > 0.38 {
                    Color32::from_rgb(18, 18, 22)
                } else {
                    Color32::WHITE
                };
                let primary_container = mix_rgb(surface, primary, 0.28);
                let on_primary_container = mix_rgb(primary, Color32::WHITE, 0.78);
                let secondary_container = mix_rgb(surface_container_high, primary, 0.10);
                let active_title = if chroma >= 12.0 {
                    hct_tone_color(hue, chroma.clamp(32.0, 68.0), 82.0)
                } else {
                    Color32::WHITE
                };
                (
                    primary,
                    on_primary,
                    primary_container,
                    on_primary_container,
                    secondary_container,
                    TEXT,
                    active_title,
                )
            };

        Self {
            preset: ThemePreset::BongWarm,
            classic,
            is_light,
            accent_controls: cfg.accent_controls,
            classic_titlebar: cfg.classic_titlebar,
            centered_search_bar: cfg.centered_search_bar,
            seek_knob_always: cfg.seek_knob_always,
            anim_bg: cfg.anim_bg,
            bg_speed: cfg.bg_speed,
            bg_brightness: cfg.bg_brightness,
            flat_bg: cfg.flat_bg,
            flat_color: cfg.flat_color32(),
            sync_page_bg: cfg.sync_page_bg,
            glass_on: cfg.glass_on,
            dim_bright: cfg.dim_bright,
            anim_speed: cfg.anim_speed,
            surface,
            surface_container_low,
            surface_container,
            surface_container_high,
            surface_container_highest,
            primary,
            on_primary,
            primary_container,
            on_primary_container,
            secondary_container,
            on_secondary_container,
            on_surface,
            on_surface_variant,
            text_faint,
            active_title,
            error,
            error_container,
        }
    }

    pub fn player_bar_reserve_height(&self) -> f32 {
        if self.classic.player_bar_floating {
            self.classic.bar_height + self.classic.bar_margin[1] * 2.0
        } else {
            self.classic.bar_height
        }
    }

    pub fn surface_elevated(&self) -> Color32 {
        self.surface_container_high
    }

    pub fn page_bottom_spacer(&self) -> f32 {
        if self.classic.player_bar_floating {
            self.classic.bar_height + self.classic.bar_margin[1] + 12.0
        } else {
            0.0
        }
    }

    pub fn content_margin(&self) -> egui::Margin {
        egui::Margin {
            left: 24,
            right: 24,
            top: 68,
            bottom: 20,
        }
    }

    /// Scales UI transition durations by `anim_speed` (`0.0` = instant).
    pub fn scaled_anim_secs(&self, base_secs: f32) -> f32 {
        if self.anim_speed <= 0.01 {
            0.0
        } else {
            (base_secs / self.anim_speed).clamp(0.01, 2.0)
        }
    }

    /// Generates a Matugen-style HCT tonal palette from an extracted wallpaper RGB seed.
    pub fn linux_rice_from_seed(seed_rgb: [u8; 3]) -> Self {
        let (hue, raw_chroma, _) = rgb_to_hct(seed_rgb[0], seed_rgb[1], seed_rgb[2]);
        let accent_chroma = raw_chroma.clamp(38.0, 72.0);
        let neutral_chroma = (raw_chroma * 0.14).clamp(6.0, 14.0);
        let secondary_chroma = (raw_chroma * 0.34).clamp(16.0, 30.0);

        Self {
            preset: ThemePreset::LinuxRice,
            classic: PresetId::YtmRs.spec(),
            is_light: false,
            accent_controls: false,
            classic_titlebar: false,
            centered_search_bar: false,
            seek_knob_always: false,
            anim_bg: true,
            bg_speed: 1.0,
            bg_brightness: 1.0,
            flat_bg: false,
            flat_color: None,
            sync_page_bg: false,
            glass_on: true,
            dim_bright: true,
            anim_speed: 1.0,
            surface: hct_tone_color(hue, neutral_chroma, 7.0),
            surface_container_low: hct_tone_color(hue, neutral_chroma, 10.5),
            surface_container: hct_tone_color(hue, neutral_chroma, 14.0),
            surface_container_high: hct_tone_color(hue, neutral_chroma, 18.5),
            surface_container_highest: hct_tone_color(hue, neutral_chroma, 23.5),
            primary: hct_tone_color(hue, accent_chroma, 78.0),
            on_primary: hct_tone_color(hue, accent_chroma, 18.0),
            primary_container: hct_tone_color(hue, accent_chroma * 0.85, 30.0),
            on_primary_container: hct_tone_color(hue, accent_chroma * 0.90, 90.0),
            secondary_container: hct_tone_color(hue, secondary_chroma, 26.0),
            on_secondary_container: hct_tone_color(hue, secondary_chroma * 0.85, 89.0),
            on_surface: hct_tone_color(hue, neutral_chroma * 0.6, 92.0),
            on_surface_variant: hct_tone_color(hue, neutral_chroma * 0.85, 80.0),
            text_faint: hct_tone_color(hue, neutral_chroma * 0.75, 62.0),
            active_title: hct_tone_color(hue, accent_chroma, 83.0),
            error: Color32::from_rgb(0xFF, 0xB4, 0xAB),
            error_container: Color32::from_rgb(0x78, 0x1D, 0x1D),
        }
    }

    /// High-contrast light warm/cover accent for the active playing row title (`>= 4.5:1` WCAG
    /// contrast over `white(0.07)` blended onto `#0F0E0D`).
    pub fn active_row_title_color(&self, cover_accent: Option<Color32>) -> Color32 {
        if let Some(acc) = cover_accent {
            let (hue, chroma, _) = rgb_to_hct(acc.r(), acc.g(), acc.b());
            if chroma >= 12.0 {
                return hct_tone_color(hue, chroma.clamp(32.0, 68.0), 82.0);
            }
        }
        self.active_title
    }

    pub fn surface_fill_alpha(&self) -> u8 {
        match self.preset {
            ThemePreset::LinuxRice => 176,
            ThemePreset::BongWarm | ThemePreset::M3eTonal => 255,
        }
    }

    pub fn central_fill_alpha(&self) -> u8 {
        match self.preset {
            ThemePreset::LinuxRice => 146,
            ThemePreset::BongWarm | ThemePreset::M3eTonal => 255,
        }
    }

    pub fn panel_fill(&self, base: Color32) -> Color32 {
        let a = self.surface_fill_alpha();
        if a == 255 {
            base
        } else {
            Color32::from_rgba_unmultiplied(base.r(), base.g(), base.b(), a)
        }
    }

    pub fn central_panel_fill(&self) -> Color32 {
        let a = self.central_fill_alpha();
        if a == 255 {
            self.surface
        } else {
            Color32::from_rgba_unmultiplied(
                self.surface.r(),
                self.surface.g(),
                self.surface.b(),
                a,
            )
        }
    }

    pub fn clear_rgba(&self) -> [f32; 4] {
        let base = if self.flat_bg {
            self.flat_color.unwrap_or(self.surface)
        } else {
            self.surface
        };
        [
            f32::from(base.r()) / 255.0,
            f32::from(base.g()) / 255.0,
            f32::from(base.b()) / 255.0,
            1.0,
        ]
    }

    pub fn apply(&self, ctx: &egui::Context) {
        let mut style = (*ctx.style()).clone();
        style.visuals = if self.is_light {
            egui::Visuals::light()
        } else {
            egui::Visuals::dark()
        };
        style.visuals.dark_mode = !self.is_light;
        style.visuals.panel_fill = self.panel_fill(self.surface);
        style.visuals.window_fill = self.surface_container;
        style.visuals.extreme_bg_color = self.surface_container_low;
        style.visuals.faint_bg_color = self.surface_container_high;
        style.visuals.code_bg_color = self.surface_container_high;
        style.visuals.override_text_color = Some(self.on_surface);
        style.visuals.error_fg_color = self.error;
        style.visuals.warn_fg_color = self.primary;

        // Pure tonal elevation: zero shadows, zero blur, zero harsh borders.
        style.visuals.window_shadow = Shadow::NONE;
        style.visuals.popup_shadow = Shadow::NONE;
        style.visuals.window_stroke = Stroke::NONE;
        style.visuals.window_corner_radius = CornerRadius::same(16);
        style.visuals.menu_corner_radius = CornerRadius::same(14);
        style.visuals.slider_trailing_fill = true;

        style.visuals.selection.bg_fill = self.primary_container;
        style.visuals.selection.stroke = Stroke::new(1.0_f32, self.primary);

        // Keep widget foreground strokes crisp neutral so floating scrollbars (`foreground_color = true`)
        // never inherit a warm brownish or peach tint (`override_text_color` still drives body text).
        let scroll_handle = if self.is_light {
            Color32::from_rgb(48, 46, 54)
        } else {
            Color32::from_rgb(245, 245, 245)
        };
        let w = &mut style.visuals.widgets;
        w.noninteractive.bg_fill = self.surface_container;
        w.noninteractive.weak_bg_fill = self.surface_container_low;
        w.noninteractive.bg_stroke = Stroke::NONE;
        w.noninteractive.fg_stroke = Stroke::new(1.0_f32, scroll_handle);
        w.noninteractive.corner_radius = CornerRadius::same(12);

        w.inactive.bg_fill = self.surface_container_high;
        w.inactive.weak_bg_fill = self.surface_container;
        w.inactive.bg_stroke = Stroke::NONE;
        w.inactive.fg_stroke = Stroke::new(1.0_f32, scroll_handle);
        w.inactive.corner_radius = CornerRadius::same(14);

        w.hovered.bg_fill = self.secondary_container;
        w.hovered.weak_bg_fill = self.secondary_container;
        w.hovered.bg_stroke = Stroke::NONE;
        w.hovered.fg_stroke = Stroke::new(1.0_f32, scroll_handle);
        w.hovered.corner_radius = CornerRadius::same(14);
        w.hovered.expansion = 0.0;

        w.active.bg_fill = self.primary_container;
        w.active.weak_bg_fill = self.primary_container;
        w.active.bg_stroke = Stroke::NONE;
        w.active.fg_stroke = Stroke::new(1.0_f32, scroll_handle);
        w.active.corner_radius = CornerRadius::same(14);
        w.active.expansion = 0.0;

        w.open.bg_fill = self.secondary_container;
        w.open.weak_bg_fill = self.secondary_container;
        w.open.bg_stroke = Stroke::NONE;
        w.open.fg_stroke = Stroke::new(1.0_f32, scroll_handle);

        style.spacing.item_spacing = egui::vec2(10.0, 8.0);
        style.spacing.button_padding = egui::vec2(12.0, 7.0);
        style.spacing.slider_rail_height = 4.0;

        // Floating thin overlay scrollbar matching `ytm-rs/src/theme.rs` with crisp neutral handle.
        let mut scroll = egui::style::ScrollStyle::floating();
        scroll.bar_width = self.classic.scrollbar_width;
        scroll.floating_width = if (self.classic.scrollbar_width - 9.0).abs() < 0.1 {
            2.5
        } else {
            (self.classic.scrollbar_width * 0.28).clamp(2.0, 4.0)
        };
        scroll.floating_allocated_width = 0.0;
        scroll.handle_min_length = 36.0;
        scroll.bar_inner_margin = 4.0;
        scroll.bar_outer_margin = 4.0;
        scroll.dormant_handle_opacity = 0.0;
        scroll.active_handle_opacity = 0.40;
        scroll.interact_handle_opacity = 0.72;
        scroll.dormant_background_opacity = 0.0;
        scroll.active_background_opacity = 0.0;
        scroll.interact_background_opacity = 0.0;
        scroll.foreground_color = true;
        style.spacing.scroll = scroll;

        style.text_styles.insert(TextStyle::Heading, bold(20.0));
        style.text_styles.insert(TextStyle::Body, regular(14.0));
        style.text_styles.insert(TextStyle::Button, medium(13.5));
        style.text_styles.insert(TextStyle::Small, regular(12.0));
        style.text_styles.insert(
            TextStyle::Monospace,
            FontId::new(12.5, FontFamily::Monospace),
        );

        ctx.set_style(style);
    }
}

pub fn regular(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

pub fn medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("medium".into()))
}

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

pub fn display_font_id(size: f32) -> FontId {
    semibold(size)
}

pub fn semibold_font_id(size: f32) -> FontId {
    semibold(size)
}

pub fn mix_rgb(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let inv = 1.0 - t;
    Color32::from_rgb(
        (f32::from(a.r()) * inv + f32::from(b.r()) * t).round() as u8,
        (f32::from(a.g()) * inv + f32::from(b.g()) * t).round() as u8,
        (f32::from(a.b()) * inv + f32::from(b.b()) * t).round() as u8,
    )
}

fn srgb_channel_lum(c: u8) -> f32 {
    let v = f32::from(c) / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

pub fn relative_luminance(color: Color32) -> f32 {
    0.2126 * srgb_channel_lum(color.r())
        + 0.7152 * srgb_channel_lum(color.g())
        + 0.0722 * srgb_channel_lum(color.b())
}

pub fn wcag_contrast(fg: Color32, bg: Color32) -> f32 {
    let l1 = relative_luminance(fg);
    let l2 = relative_luminance(bg);
    (l1.max(l2) + 0.05) / (l1.min(l2) + 0.05)
}

/// Attenuates overly bright cover wash colors (when `dim_bright` is active) and scales by `bg_brightness`.
pub fn attenuate_wash_color(color: Color32, dim_bright: bool, brightness: f32, is_light: bool) -> Color32 {
    let lum = relative_luminance(color);
    let dim_factor = if !is_light && dim_bright && lum > 0.36 {
        (0.36 / lum).clamp(0.42, 1.0)
    } else {
        1.0
    };
    let scale = (dim_factor * brightness).clamp(0.15, 1.5);
    Color32::from_rgb(
        (f32::from(color.r()) * scale).round().clamp(0.0, 255.0) as u8,
        (f32::from(color.g()) * scale).round().clamp(0.0, 255.0) as u8,
        (f32::from(color.b()) * scale).round().clamp(0.0, 255.0) as u8,
    )
}

pub fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// `ytm-rs` `anim_bool_timed` parity: egui's linear bool animation remapped through cubic ease-out.
pub fn anim_bool_timed(ctx: &egui::Context, id: egui::Id, value: bool, secs: f32) -> f32 {
    ease_out_cubic(ctx.animate_bool_with_time(id, value, secs))
}

/// Converts an RGB color into perceptual `(hue_deg, chroma_0_100, tone_0_100)` for Matugen HCT.
pub fn rgb_to_hct(r: u8, g: u8, b: u8) -> (f32, f32, f32) {
    let rf = f32::from(r) / 255.0;
    let gf = f32::from(g) / 255.0;
    let bf = f32::from(b) / 255.0;

    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let delta = max - min;

    let hue = if delta <= 1e-5 {
        210.0
    } else if (max - rf).abs() <= 1e-5 {
        60.0 * (((gf - bf) / delta).rem_euclid(6.0))
    } else if (max - gf).abs() <= 1e-5 {
        60.0 * (((bf - rf) / delta) + 2.0)
    } else {
        60.0 * (((rf - gf) / delta) + 4.0)
    };

    let luma = 0.2126 * rf + 0.7152 * gf + 0.0722 * bf;
    let tone = (luma * 100.0).clamp(0.0, 100.0);
    let chroma = (delta * 100.0).clamp(0.0, 100.0);
    (hue, chroma, tone)
}

/// Synthesizes an sRGB `Color32` from Matugen-style `(hue_deg, chroma, tone)` coordinates.
pub fn hct_tone_color(hue_deg: f32, chroma: f32, tone: f32) -> Color32 {
    let t = (tone / 100.0).clamp(0.0, 1.0);
    let c = (chroma / 100.0).clamp(0.0, 1.0);
    let sat = (c * (1.0 - (2.0 * t - 1.0).abs() * 0.45)).clamp(0.0, 0.92);
    let h = hue_deg.rem_euclid(360.0) / 60.0;
    let x = 1.0 - ((h % 2.0) - 1.0).abs();

    let (r1, g1, b1) = match h as u32 {
        0 => (1.0, x, 0.0),
        1 => (x, 1.0, 0.0),
        2 => (0.0, 1.0, x),
        3 => (0.0, x, 1.0),
        4 => (x, 0.0, 1.0),
        _ => (1.0, 0.0, x),
    };

    // Perceptual luminance balance so tonal levels stay consistent across hues.
    let pure_luma = 0.2126 * r1 + 0.7152 * g1 + 0.0722 * b1;
    let r_mixed = t + (r1 - pure_luma) * sat * 0.72;
    let g_mixed = t + (g1 - pure_luma) * sat * 0.72;
    let b_mixed = t + (b1 - pure_luma) * sat * 0.72;

    Color32::from_rgb(
        (r_mixed.clamp(0.0, 1.0) * 255.0).round() as u8,
        (g_mixed.clamp(0.0, 1.0) * 255.0).round() as u8,
        (b_mixed.clamp(0.0, 1.0) * 255.0).round() as u8,
    )
}

/// One-time pre-baked wallpaper texture + extracted seed RGB for `Linux Rice` theme.
#[derive(Default)]
pub struct WallpaperBackdrop {
    texture: Option<TextureHandle>,
    loaded_key: Option<String>,
    seed_rgb: [u8; 3],
}

impl WallpaperBackdrop {
    pub const SCRIM_COLOR: Color32 = Color32::from_rgba_premultiplied(3, 4, 6, 108);

    pub fn has_texture(&self) -> bool {
        self.texture.is_some()
    }

    #[cfg(test)]
    pub fn texture_id(&self) -> Option<egui::TextureId> {
        self.texture.as_ref().map(TextureHandle::id)
    }

    /// Drops the GPU texture when switching away from `Linux Rice` to preserve idle RAM.
    pub fn clear(&mut self) {
        self.texture = None;
        self.loaded_key = None;
    }

    /// Pre-bakes the wallpaper ONCE on load or path change (max 1280x720 + box blur + dim).
    /// Returns the extracted seed RGB used to drive `BongTheme::linux_rice_from_seed`.
    pub fn ensure_loaded(&mut self, ctx: &egui::Context, path: Option<&str>) -> [u8; 3] {
        let key = path
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("__default_aurora__");

        if self.texture.is_some() && self.loaded_key.as_deref() == Some(key) {
            return self.seed_rgb;
        }

        let (img, seed) = prebake_wallpaper_image(path);
        let tex = ctx.load_texture("bong_linux_rice_backdrop", img, TextureOptions::LINEAR);
        self.texture = Some(tex);
        self.loaded_key = Some(key.to_string());
        self.seed_rgb = seed;
        seed
    }

    /// Paints the pre-baked backdrop + balanced dark readability scrim strictly on
    /// `egui::LayerId::background()` (`Order::Background`), underneath all `egui` panels/areas.
    pub fn paint(&self, ctx: &egui::Context) {
        let Some(ref tex) = self.texture else {
            return;
        };
        let screen = ctx.screen_rect();
        if screen.width() <= 1.0 || screen.height() <= 1.0 {
            return;
        }
        let tex_size = tex.size_vec2();
        let tex_aspect = (tex_size.x / tex_size.y.max(1.0)).max(0.01);
        let screen_aspect = screen.width() / screen.height().max(1.0);
        let uv = if screen_aspect > tex_aspect {
            let h = tex_aspect / screen_aspect;
            let pad = (1.0 - h) * 0.5;
            Rect::from_min_max(pos2(0.0, pad), pos2(1.0, 1.0 - pad))
        } else {
            let w = screen_aspect / tex_aspect;
            let pad = (1.0 - w) * 0.5;
            Rect::from_min_max(pos2(pad, 0.0), pos2(1.0 - pad, 1.0))
        };

        let painter = ctx.layer_painter(egui::LayerId::background());
        debug_assert_eq!(painter.layer_id().order, Order::Background);
        painter.image(tex.id(), screen, uv, Color32::WHITE);
        painter.rect_filled(screen, CornerRadius::ZERO, Self::SCRIM_COLOR);
    }
}

fn prebake_wallpaper_image(path: Option<&str>) -> (ColorImage, [u8; 3]) {
    if let Some(raw_path) = path.map(str::trim).filter(|s| !s.is_empty()) {
        if let Ok(img) = image::open(raw_path) {
            let resized = img.resize(1280, 720, image::imageops::FilterType::Triangle);
            let mut rgba = resized.to_rgba8();
            let w = rgba.width() as usize;
            let h = rgba.height() as usize;
            let buf = rgba.as_mut();
            let seed = extract_dominant_seed_rgb(buf);
            box_blur_rgba_2pass(buf, w, h, 8);
            dim_rgba(buf, 0.56);
            return (ColorImage::from_rgba_unmultiplied([w, h], buf), seed);
        }
    }

    // Built-in pre-baked aurora backdrop (640x360) when no custom path is set.
    let w = 640usize;
    let h = 360usize;
    let mut pixels = vec![0u8; w * h * 4];
    for y in 0..h {
        let fy = y as f32 / h as f32;
        for x in 0..w {
            let fx = x as f32 / w as f32;
            let glow_a = (1.0 - ((fx - 0.24).hypot(fy - 0.26) * 1.38)).clamp(0.0, 1.0);
            let glow_b = (1.0 - ((fx - 0.78).hypot(fy - 0.72) * 1.28)).clamp(0.0, 1.0);
            let r = (14.0 + glow_a * 38.0 + glow_b * 64.0).clamp(0.0, 255.0) as u8;
            let g = (20.0 + glow_a * 82.0 + glow_b * 48.0).clamp(0.0, 255.0) as u8;
            let b = (32.0 + glow_a * 124.0 + glow_b * 96.0).clamp(0.0, 255.0) as u8;
            let idx = (y * w + x) * 4;
            pixels[idx] = r;
            pixels[idx + 1] = g;
            pixels[idx + 2] = b;
            pixels[idx + 3] = 255;
        }
    }
    (
        ColorImage::from_rgba_unmultiplied([w, h], &pixels),
        [0x5E, 0xA8, 0xD8],
    )
}

pub fn extract_dominant_seed_rgb(rgba: &[u8]) -> [u8; 3] {
    let mut best_score = -1.0_f32;
    let mut best_rgb = [0x5E_u8, 0xA8, 0xD8];
    let mut sum_r = 0u64;
    let mut sum_g = 0u64;
    let mut sum_b = 0u64;
    let mut count = 0u64;

    for px in rgba.as_chunks::<4>().0.iter().step_by(17) {
        let r = px[0];
        let g = px[1];
        let b = px[2];
        sum_r += u64::from(r);
        sum_g += u64::from(g);
        sum_b += u64::from(b);
        count += 1;

        let max = r.max(g).max(b) as f32;
        let min = r.min(g).min(b) as f32;
        let sat = max - min;
        let luma = 0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32;
        // Prefer vivid mid-tone pixels over near-black or blown-out white.
        let mid_weight = 1.0 - ((luma - 135.0).abs() / 150.0).clamp(0.0, 0.85);
        let score = sat * mid_weight;
        if score > best_score {
            best_score = score;
            best_rgb = [r, g, b];
        }
    }

    if best_score < 18.0 && count > 0 {
        [
            (sum_r / count) as u8,
            (sum_g / count) as u8,
            (sum_b / count) as u8,
        ]
    } else {
        best_rgb
    }
}

fn box_blur_rgba_2pass(buf: &mut [u8], w: usize, h: usize, radius: usize) {
    if w == 0 || h == 0 || radius == 0 || buf.len() < w * h * 4 {
        return;
    }
    let mut tmp = vec![0u8; w * h * 4];
    for _ in 0..2 {
        // Horizontal pass
        for y in 0..h {
            let row = y * w * 4;
            for x in 0..w {
                let x0 = x.saturating_sub(radius);
                let x1 = (x + radius).min(w - 1);
                let cnt = (x1 - x0 + 1) as u32;
                let (mut sr, mut sg, mut sb) = (0u32, 0u32, 0u32);
                for xi in x0..=x1 {
                    let i = row + xi * 4;
                    sr += u32::from(buf[i]);
                    sg += u32::from(buf[i + 1]);
                    sb += u32::from(buf[i + 2]);
                }
                let out = row + x * 4;
                tmp[out] = (sr / cnt) as u8;
                tmp[out + 1] = (sg / cnt) as u8;
                tmp[out + 2] = (sb / cnt) as u8;
                tmp[out + 3] = 255;
            }
        }
        // Vertical pass
        for y in 0..h {
            let y0 = y.saturating_sub(radius);
            let y1 = (y + radius).min(h - 1);
            let cnt = (y1 - y0 + 1) as u32;
            for x in 0..w {
                let (mut sr, mut sg, mut sb) = (0u32, 0u32, 0u32);
                for yi in y0..=y1 {
                    let i = (yi * w + x) * 4;
                    sr += u32::from(tmp[i]);
                    sg += u32::from(tmp[i + 1]);
                    sb += u32::from(tmp[i + 2]);
                }
                let out = (y * w + x) * 4;
                buf[out] = (sr / cnt) as u8;
                buf[out + 1] = (sg / cnt) as u8;
                buf[out + 2] = (sb / cnt) as u8;
                buf[out + 3] = 255;
            }
        }
    }
}

fn dim_rgba(buf: &mut [u8], factor: f32) {
    let f = factor.clamp(0.0, 1.0);
    for px in buf.as_chunks_mut::<4>().0 {
        px[0] = (f32::from(px[0]) * f).round() as u8;
        px[1] = (f32::from(px[1]) * f).round() as u8;
        px[2] = (f32::from(px[2]) * f).round() as u8;
        px[3] = 255;
    }
}

static INTER_REGULAR: &[u8] = include_bytes!("../../assets/fonts/Inter-Regular.ttf");
static INTER_MEDIUM: &[u8] = include_bytes!("../../assets/fonts/Inter-Medium.ttf");
static INTER_SEMIBOLD: &[u8] = include_bytes!("../../assets/fonts/Inter-SemiBold.ttf");
static INTER_BOLD: &[u8] = include_bytes!("../../assets/fonts/Inter-Bold.ttf");

static PJS_REGULAR: &[u8] = include_bytes!("../../assets/fonts/PlusJakartaSans-Regular.ttf");
static PJS_MEDIUM: &[u8] = include_bytes!("../../assets/fonts/PlusJakartaSans-Medium.ttf");
static PJS_SEMIBOLD: &[u8] = include_bytes!("../../assets/fonts/PlusJakartaSans-SemiBold.ttf");
static PJS_BOLD: &[u8] = include_bytes!("../../assets/fonts/PlusJakartaSans-Bold.ttf");
static JETBRAINS_MONO: &[u8] = include_bytes!("../../assets/fonts/JetBrainsMono-Regular.ttf");

/// Builds 4-weight Vietnamese-safe `FontDefinitions` (`Proportional` 400, `"medium"` 500,
/// `"semibold"` 600, `"bold"` 700 + `Monospace`) for `Inter` or `Plus Jakarta Sans`.
pub fn build_font_definitions(family: UiFontFamily) -> FontDefinitions {
    let (r, m, s, b) = match family {
        UiFontFamily::Inter => (INTER_REGULAR, INTER_MEDIUM, INTER_SEMIBOLD, INTER_BOLD),
        UiFontFamily::PlusJakartaSans => (PJS_REGULAR, PJS_MEDIUM, PJS_SEMIBOLD, PJS_BOLD),
    };

    let mut fonts = FontDefinitions::empty();
    let regular_key = "bong_regular".to_owned();
    let medium_key = "bong_medium".to_owned();
    let semibold_key = "bong_semibold".to_owned();
    let bold_key = "bong_bold".to_owned();
    let mono_key = "bong_mono".to_owned();

    fonts
        .font_data
        .insert(regular_key.clone(), Arc::new(FontData::from_static(r)));
    fonts
        .font_data
        .insert(medium_key.clone(), Arc::new(FontData::from_static(m)));
    fonts
        .font_data
        .insert(semibold_key.clone(), Arc::new(FontData::from_static(s)));
    fonts
        .font_data
        .insert(bold_key.clone(), Arc::new(FontData::from_static(b)));
    fonts.font_data.insert(
        mono_key.clone(),
        Arc::new(FontData::from_static(JETBRAINS_MONO)),
    );

    fonts
        .families
        .insert(FontFamily::Proportional, vec![regular_key.clone()]);
    fonts
        .families
        .insert(FontFamily::Name("medium".into()), vec![medium_key]);
    fonts.families.insert(
        FontFamily::Name("semibold".into()),
        vec![semibold_key.clone()],
    );
    fonts
        .families
        .insert(FontFamily::Name("bold".into()), vec![bold_key]);
    fonts
        .families
        .insert(FontFamily::Name("display".into()), vec![semibold_key]);
    fonts
        .families
        .insert(FontFamily::Monospace, vec![mono_key, regular_key]);

    fonts
}

/// Generation-gated font installer: calls `ctx.set_fonts(...)` ONLY when `family` changes.
/// Returns `true` if the font atlas was updated, `false` when already active.
pub fn install_fonts(ctx: &egui::Context, family: UiFontFamily) -> bool {
    let cache_id = egui::Id::new("bong_installed_font_family");
    let already_installed = ctx.data(|d| d.get_temp::<UiFontFamily>(cache_id) == Some(family));
    if already_installed {
        return false;
    }
    ctx.set_fonts(build_font_definitions(family));
    ctx.data_mut(|d| d.insert_temp(cache_id, family));
    tracing::info!("Installed 4-weight Vietnamese font family: {}", family.display_name());
    true
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn configure_vietnamese_fonts(ctx: &egui::Context) {
    install_fonts(ctx, UiFontFamily::Inter);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_presets_roundtrip_and_maintain_tonal_hierarchy_without_hard_borders() {
        for preset in ThemePreset::ALL {
            assert_eq!(ThemePreset::parse(preset.as_str()), Some(preset));
            let theme = BongTheme::from_preset(preset);
            assert_eq!(theme.preset, preset);
            assert_ne!(theme.surface, theme.surface_container);
            assert_ne!(theme.surface_container, theme.surface_container_highest);

            let ctx = egui::Context::default();
            theme.apply(&ctx);
            let style = ctx.style();
            assert_eq!(style.visuals.window_stroke, Stroke::NONE);
            assert_eq!(style.visuals.widgets.noninteractive.bg_stroke, Stroke::NONE);
            assert_eq!(style.visuals.widgets.inactive.bg_stroke, Stroke::NONE);
            assert!(style.spacing.scroll.floating);
            assert!((style.spacing.scroll.bar_width - 9.0).abs() < 1e-4);
            assert!((style.spacing.scroll.floating_width - 2.5).abs() < 1e-4);
            assert!((style.spacing.scroll.floating_allocated_width - 0.0).abs() < 1e-4);
            assert!((style.spacing.scroll.handle_min_length - 36.0).abs() < 1e-4);
            assert!((style.spacing.scroll.bar_inner_margin - 4.0).abs() < 1e-4);
            assert!((style.spacing.scroll.bar_outer_margin - 4.0).abs() < 1e-4);
            assert!((style.spacing.scroll.dormant_handle_opacity - 0.0).abs() < 1e-4);
            assert!((style.spacing.scroll.active_handle_opacity - 0.40).abs() < 1e-4);
            assert!((style.spacing.scroll.interact_handle_opacity - 0.72).abs() < 1e-4);
            assert!((style.spacing.scroll.dormant_background_opacity - 0.0).abs() < 1e-4);
            assert!((style.spacing.scroll.active_background_opacity - 0.0).abs() < 1e-4);
            assert!((style.spacing.scroll.interact_background_opacity - 0.0).abs() < 1e-4);
            assert!(style.spacing.scroll.foreground_color);
            let crisp_white = Color32::from_rgb(245, 245, 245);
            assert_eq!(style.visuals.widgets.noninteractive.fg_stroke.color, crisp_white);
            assert_eq!(style.visuals.widgets.inactive.fg_stroke.color, crisp_white);
            assert_eq!(style.visuals.widgets.hovered.fg_stroke.color, crisp_white);
            assert_eq!(style.visuals.widgets.active.fg_stroke.color, crisp_white);

            let white_pill = Color32::from_white_alpha((0.07 * 255.0) as u8);
            let base_bg = Color32::from_rgb(0x0F, 0x0E, 0x0D);
            let inv_a = 1.0 - f32::from(white_pill.a()) / 255.0;
            let bg_lum = relative_luminance(white_pill) + relative_luminance(base_bg) * inv_a;
            let contrast_vs_active_row = |fg: Color32| {
                let l_fg = relative_luminance(fg);
                (l_fg.max(bg_lum) + 0.05) / (l_fg.min(bg_lum) + 0.05)
            };
            assert!(
                contrast_vs_active_row(theme.active_row_title_color(None)) >= 4.5,
                "active row title accent must have >= 4.5:1 contrast on white(0.07) over #0F0E0D"
            );
            assert!(
                contrast_vs_active_row(
                    theme.active_row_title_color(Some(Color32::from_rgb(40, 20, 10))),
                ) >= 4.5,
                "dynamically lightened dark cover accent must maintain >= 4.5:1 contrast"
            );
        }
        let warm = BongTheme::from_preset(ThemePreset::BongWarm);
        assert_eq!(warm.on_surface, Color32::from_rgb(242, 240, 245));
        assert_eq!(warm.on_surface_variant, Color32::from_rgb(178, 172, 186));
        assert_eq!(warm.text_faint, Color32::from_rgb(130, 124, 140));
        assert_eq!(warm.active_title, Color32::from_rgb(255, 176, 133));
    }

    #[test]
    fn linux_rice_hct_generator_produces_distinct_surfaces_from_seed() {
        let warm_seed = BongTheme::linux_rice_from_seed([0xE0, 0x5A, 0x38]);
        let cool_seed = BongTheme::linux_rice_from_seed([0x38, 0xA8, 0xE8]);
        assert_ne!(warm_seed.primary, cool_seed.primary);
        assert_eq!(warm_seed.surface_fill_alpha(), 176);
        assert_eq!(warm_seed.central_fill_alpha(), 146);
        assert_eq!(
            BongTheme::from_preset(ThemePreset::M3eTonal).surface_fill_alpha(),
            255
        );
    }

    fn srgb_channel_luminance(c: u8) -> f32 {
        let v = f32::from(c) / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    }

    fn relative_luminance(color: Color32) -> f32 {
        0.2126 * srgb_channel_luminance(color.r())
            + 0.7152 * srgb_channel_luminance(color.g())
            + 0.0722 * srgb_channel_luminance(color.b())
    }

    fn blend_premultiplied_over(src: Color32, dst: Color32) -> Color32 {
        let inv_a = 1.0 - (f32::from(src.a()) / 255.0);
        Color32::from_rgb(
            (f32::from(src.r()) + f32::from(dst.r()) * inv_a)
                .round()
                .clamp(0.0, 255.0) as u8,
            (f32::from(src.g()) + f32::from(dst.g()) * inv_a)
                .round()
                .clamp(0.0, 255.0) as u8,
            (f32::from(src.b()) + f32::from(dst.b()) * inv_a)
                .round()
                .clamp(0.0, 255.0) as u8,
        )
    }

    fn wcag_contrast(fg: Color32, bg: Color32) -> f32 {
        let l1 = relative_luminance(fg);
        let l2 = relative_luminance(bg);
        (l1.max(l2) + 0.05) / (l1.min(l2) + 0.05)
    }

    #[test]
    fn linux_rice_backdrop_paints_on_background_layer_underneath_all_panels_with_wcag_contrast() {
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let mut backdrop = WallpaperBackdrop::default();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(960.0, 600.0));
        let mut theme = BongTheme::from_preset(ThemePreset::LinuxRice);
        let mut switch_back_clicked = false;
        let mut btn_rect = Rect::NOTHING;

        // Pass 1: paint LinuxRice backdrop, then TopBottomPanel, SidePanel, and CentralPanel.
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                let seed = backdrop.ensure_loaded(ctx, None);
                theme = BongTheme::linux_rice_from_seed(seed);
                theme.apply(ctx);
                backdrop.paint(ctx);

                // Strictly LayerId::background() holds the 2 backdrop shapes (image + scrim)
                // and zero extra background layers exist.
                let bg_has_backdrop = ctx.graphics(|g| {
                    g.get(egui::LayerId::background())
                        .is_some_and(|list| !list.is_empty())
                });
                assert!(
                    bg_has_backdrop,
                    "WallpaperBackdrop must strictly emit image + scrim onto LayerId::background()"
                );
                let non_bg_layers: Vec<egui::LayerId> = ctx.memory(|m| {
                    m.layer_ids()
                        .filter(|id| *id != egui::LayerId::background())
                        .collect()
                });
                assert!(
                    non_bg_layers.is_empty(),
                    "WallpaperBackdrop must not register a secondary LayerId: {non_bg_layers:?}"
                );

                egui::TopBottomPanel::top("test_rice_top")
                    .frame(egui::Frame::new().fill(theme.panel_fill(theme.surface)))
                    .show(ctx, |ui| {
                        ui.label("Header");
                    });
                egui::SidePanel::left("test_rice_rail")
                    .frame(egui::Frame::new().fill(theme.panel_fill(theme.surface_container_low)))
                    .show(ctx, |ui| {
                        ui.label("Cài đặt");
                    });
                egui::CentralPanel::default()
                    .frame(egui::Frame::new().fill(theme.central_panel_fill()))
                    .show(ctx, |ui| {
                        let resp = ui.button("Bông Warm");
                        btn_rect = resp.rect;
                        if resp.clicked() {
                            switch_back_clicked = true;
                        }
                    });
            },
        );

        let tex_id = backdrop.texture_id().expect("backdrop texture loaded");
        let backdrop_idx = out
            .shapes
            .iter()
            .position(|cs| matches!(&cs.shape, egui::Shape::Mesh(m) if m.texture_id == tex_id))
            .expect("backdrop texture mesh must be emitted");
        assert_eq!(
            backdrop_idx, 0,
            "backdrop texture mesh must be shape 0 underneath every panel and widget"
        );
        assert!(
            matches!(
                &out.shapes[1].shape,
                egui::Shape::Rect(r) if r.fill == WallpaperBackdrop::SCRIM_COLOR
            ),
            "dark readability scrim must immediately follow backdrop at shape 1"
        );
        assert!(
            out.shapes.len() > 6,
            "all panel frames and foreground widgets must emit shapes on top of backdrop"
        );

        // Verify semi-transparent panel fills and >= 4.5:1 WCAG contrast even over bright wallpaper.
        assert!(theme.central_panel_fill().a() < 255);
        assert!(theme.panel_fill(theme.surface_container_low).a() < 255);
        let brightest_prebaked_bg = Color32::from_rgb(143, 143, 143); // pure white dimmed by 0.56
        let scrimmed_bg = blend_premultiplied_over(WallpaperBackdrop::SCRIM_COLOR, brightest_prebaked_bg);
        let panel_bg = blend_premultiplied_over(theme.central_panel_fill(), scrimmed_bg);
        assert!(wcag_contrast(theme.on_surface, scrimmed_bg) >= 4.5);
        assert!(wcag_contrast(theme.on_surface_variant, panel_bg) >= 4.5);

        // Pass 2: click the foreground button inside CentralPanel to prove zero hit-test occlusion.
        let click_pos = btn_rect.center();
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                events: vec![
                    egui::Event::PointerMoved(click_pos),
                    egui::Event::PointerButton {
                        pos: click_pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: Default::default(),
                    },
                    egui::Event::PointerButton {
                        pos: click_pos,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: Default::default(),
                    },
                ],
                ..Default::default()
            },
            |ctx| {
                backdrop.paint(ctx);
                egui::CentralPanel::default()
                    .frame(egui::Frame::new().fill(theme.central_panel_fill()))
                    .show(ctx, |ui| {
                        if ui.button("Bông Warm").clicked() {
                            switch_back_clicked = true;
                        }
                    });
            },
        );
        assert!(
            switch_back_clicked,
            "foreground controls must remain 100% interactive on top of LinuxRice backdrop"
        );
    }

    #[test]
    fn extract_dominant_seed_prefers_saturated_midtones() {
        let mut rgba = Vec::new();
        // Mostly dark pixels + one saturated teal accent patch.
        for _ in 0..80 {
            rgba.extend_from_slice(&[10, 12, 14, 255]);
        }
        for _ in 0..40 {
            rgba.extend_from_slice(&[35, 190, 210, 255]);
        }
        let seed = extract_dominant_seed_rgb(&rgba);
        assert_eq!(seed, [35, 190, 210]);
    }

    #[test]
    fn all_twelve_presets_pass_wcag_aa_in_light_and_dark_modes() {
        for preset_id in PresetId::ALL {
            for mode in [ThemeMode::Dark, ThemeMode::Light] {
                let cfg = AppearanceConfig {
                    preset: preset_id,
                    theme_mode: mode,
                    ..Default::default()
                };
                let theme = BongTheme::from_appearance(
                    &cfg,
                    Some(Color32::from_rgb(0x40, 0x90, 0xE0)),
                    Color32::from_rgb(0x4C, 0xC2, 0xFF),
                    false,
                );
                let c_primary_text = wcag_contrast(theme.on_surface, theme.surface);
                let c_variant_text = wcag_contrast(theme.on_surface_variant, theme.surface);
                assert!(
                    c_primary_text >= 4.5,
                    "{preset_id:?} {mode:?}: primary contrast {c_primary_text:.2} < 4.5"
                );
                assert!(
                    c_variant_text >= 4.5,
                    "{preset_id:?} {mode:?}: variant contrast {c_variant_text:.2} < 4.5"
                );
            }
        }
    }

    #[test]
    fn font_registry_loads_four_weights_and_install_fonts_is_idempotent() {
        for family in [UiFontFamily::Inter, UiFontFamily::PlusJakartaSans] {
            let defs = build_font_definitions(family);
            assert!(defs.families.contains_key(&FontFamily::Proportional));
            assert!(defs.families.contains_key(&FontFamily::Name("medium".into())));
            assert!(defs.families.contains_key(&FontFamily::Name("semibold".into())));
            assert!(defs.families.contains_key(&FontFamily::Name("bold".into())));
            assert!(defs.families.contains_key(&FontFamily::Monospace));
            assert!(defs.font_data.values().all(|d| matches!(d.font, std::borrow::Cow::Borrowed(_))));
        }

        let ctx = egui::Context::default();
        assert!(install_fonts(&ctx, UiFontFamily::Inter));
        assert!(!install_fonts(&ctx, UiFontFamily::Inter));
        assert!(install_fonts(&ctx, UiFontFamily::PlusJakartaSans));
        assert!(!install_fonts(&ctx, UiFontFamily::PlusJakartaSans));
    }

    #[test]
    fn ease_out_cubic_matches_ytm_rs_curve() {
        assert!((ease_out_cubic(0.0) - 0.0).abs() < 1e-6);
        assert!((ease_out_cubic(0.5) - 0.875).abs() < 1e-6);
        assert!((ease_out_cubic(1.0) - 1.0).abs() < 1e-6);
        assert!((ease_out_cubic(-0.5) - 0.0).abs() < 1e-6);
        assert!((ease_out_cubic(1.5) - 1.0).abs() < 1e-6);

        let mut prev = -1.0_f32;
        for step in 0..=10 {
            let v = ease_out_cubic(step as f32 / 10.0);
            assert!(v >= prev, "ease_out_cubic must be monotonic");
            prev = v;
        }
    }
}
