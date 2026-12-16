use egui::epaint::Shadow;
use egui::{Color32, CornerRadius, FontId, Stroke, TextStyle};

use crate::ui::classic::preset::{
    AccentMode, AccentSource, AppearanceConfig, ClassicPreset, PresetId, ThemeMode,
    YTM_IDLE_ACCENT,
};
use crate::ui::color::{
    hct_tone_color, mix_rgb, relative_luminance, rgb_to_hct, unorm_ink, unorm_tint, wcag_contrast,
};
use crate::ui::fonts::{FontWeight, bold, light, medium, regular, semibold};
use crate::ui::i18n::{self, AppLanguage};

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
pub const TEXT_DIM: Color32 = Color32::from_rgb(184, 179, 192);
#[cfg_attr(not(test), allow(dead_code))]
pub const TEXT_FAINT: Color32 = Color32::from_rgb(180, 176, 188);

pub const TEXT_LIGHT: Color32 = Color32::from_rgb(0x16, 0x14, 0x1A);
pub const TEXT_DIM_LIGHT: Color32 = Color32::from_rgb(0x56, 0x52, 0x5E);
pub const TEXT_FAINT_LIGHT: Color32 = Color32::from_rgb(0x7C, 0x76, 0x84);

/// Pure ink (`WHITE` or `BLACK`) maximizing contrast; keeps >= 4.58:1 on any opaque fill.
#[inline]
pub fn ink_on(fill: Color32) -> Color32 {
    if wcag_contrast(Color32::WHITE, fill) >= wcag_contrast(Color32::BLACK, fill) {
        Color32::WHITE
    } else {
        Color32::BLACK
    }
}

/// Deepens bright accents in Light Mode until WCAG contrast against `bg` is at least `min_contrast`.
pub fn deepen_for_light(accent: Color32, bg: Color32, min_contrast: f32) -> Color32 {
    if wcag_contrast(accent, bg) >= min_contrast {
        return accent;
    }
    let mut r = f32::from(accent.r());
    let mut g = f32::from(accent.g());
    let mut b = f32::from(accent.b());
    for _ in 0..24 {
        r *= 0.88;
        g *= 0.88;
        b *= 0.88;
        let cand = Color32::from_rgb(
            r.round().clamp(0.0, 255.0) as u8,
            g.round().clamp(0.0, 255.0) as u8,
            b.round().clamp(0.0, 255.0) as u8,
        );
        if wcag_contrast(cand, bg) >= min_contrast {
            return cand;
        }
    }
    TEXT_LIGHT
}

/// Component-wise lerp on premultiplied channels (correct for translucent UNORM tokens).
pub fn lerp_premul(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let m = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    Color32::from_rgba_premultiplied(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()), m(a.a(), b.a()))
}

/// Ease-in-out (smoothstep) of raw Now Playing open progress, Light Mode only.
pub fn np_chrome_t(is_light: bool, raw_np_t: f32) -> f32 {
    if !is_light {
        return 0.0;
    }
    let t = raw_np_t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Theme palette + resolved Classic preset appearance tokens.
#[derive(Debug, Clone, Copy)]
pub struct BongTheme {
    pub lang: AppLanguage,
    pub preset: ThemePreset,
    pub classic: ClassicPreset,
    pub is_light: bool,
    /// Light -> Dark chrome blend (`0..1`) while Now Playing opens; `0.0` outside a transition.
    pub chrome_t: f32,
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
        let classic = PresetId::BetterYtm.spec();
        match preset {
            ThemePreset::BongWarm => Self {
                lang: AppLanguage::default(),
                preset,
                classic,
                is_light: false,
                chrome_t: 0.0,
                accent_controls: false,
                classic_titlebar: false,
                centered_search_bar: false,
                seek_knob_always: false,
                anim_bg: false,
                bg_speed: 1.0,
                bg_brightness: 1.0,
                flat_bg: false,
                flat_color: None,
                sync_page_bg: false,
                glass_on: true,
                dim_bright: true,
                anim_speed: 1.0,
                surface: Color32::from_rgb(0x0C, 0x0A, 0x0E),
                surface_container_low: Color32::from_rgb(0x16, 0x13, 0x18),
                surface_container: Color32::from_rgb(0x1D, 0x1A, 0x20),
                surface_container_high: Color32::from_rgb(0x27, 0x23, 0x2B),
                surface_container_highest: Color32::from_rgb(0x33, 0x2E, 0x37),
                primary: YTM_IDLE_ACCENT,
                on_primary: Color32::WHITE,
                primary_container: Color32::from_rgb(0x4D, 0x14, 0x1C),
                on_primary_container: Color32::from_rgb(0xFF, 0xD9, 0xDD),
                secondary_container: Color32::from_rgb(0x32, 0x2D, 0x36),
                on_secondary_container: TEXT,
                on_surface: TEXT,
                on_surface_variant: TEXT_DIM,
                text_faint: TEXT_FAINT,
                active_title: Color32::from_rgb(0xFF, 0x8A, 0x97),
                error: Color32::from_rgb(0xF2, 0xB8, 0xB5),
                error_container: Color32::from_rgb(0x5E, 0x1F, 0x1D),
            },
            ThemePreset::M3eTonal => Self {
                lang: AppLanguage::default(),
                preset,
                classic,
                is_light: false,
                chrome_t: 0.0,
                accent_controls: false,
                classic_titlebar: false,
                centered_search_bar: false,
                seek_knob_always: false,
                anim_bg: false,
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
            AccentMode::Cover => cover_accent.unwrap_or(YTM_IDLE_ACCENT),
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
            let base = classic.resolved_solid_light();
            (
                base,
                mix_rgb(base, Color32::BLACK, 0.03),
                mix_rgb(base, Color32::BLACK, 0.06),
                mix_rgb(base, Color32::BLACK, 0.10),
                mix_rgb(base, Color32::BLACK, 0.14),
                TEXT_LIGHT,
                TEXT_DIM_LIGHT,
                TEXT_FAINT_LIGHT,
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
                classic.text_dim_dark.unwrap_or(TEXT_DIM),
                TEXT_FAINT,
                Color32::from_rgb(0xF2, 0xB8, 0xB5),
                Color32::from_rgb(0x5E, 0x1F, 0x1D),
            )
        };

        let (hue, chroma, _) = rgb_to_hct(raw_accent.r(), raw_accent.g(), raw_accent.b());
        let is_achromatic_white = chroma < 8.0 && relative_luminance(raw_accent) > 0.72;

        let (
            primary,
            on_primary,
            primary_container,
            on_primary_container,
            secondary_container,
            on_secondary_container,
            active_title,
        ) = if is_light {
            let primary = if is_achromatic_white {
                TEXT_LIGHT
            } else {
                // ytm-rs deepens current titles to 4.5 against the elevated surface container.
                deepen_for_light(raw_accent, surface_container_high, 4.5)
            };
            let on_primary = ink_on(primary);
            let primary_container = mix_rgb(surface, primary, 0.16);
            let on_primary_container = if wcag_contrast(primary, primary_container) >= 4.5 {
                primary
            } else {
                on_surface
            };
            let secondary_container = mix_rgb(surface_container_high, primary, 0.08);
            let active_title = if wcag_contrast(primary, surface_container) >= 3.0 {
                primary
            } else {
                TEXT_LIGHT
            };
            (
                primary,
                on_primary,
                primary_container,
                on_primary_container,
                secondary_container,
                on_surface,
                active_title,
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
            let on_primary = ink_on(primary);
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
            lang: cfg.language,
            preset: ThemePreset::BongWarm,
            classic,
            is_light,
            chrome_t: 0.0,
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

    #[inline]
    pub fn tr<'a>(&self, vi: &'a str, en: &'a str) -> &'a str {
        i18n::tr(self.lang, vi, en)
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn light(&self, size: f32) -> FontId {
        if self.classic.all_bold {
            bold(size)
        } else {
            light(size)
        }
    }

    pub fn regular(&self, size: f32) -> FontId {
        if self.classic.all_bold {
            bold(size)
        } else {
            regular(size)
        }
    }

    pub fn medium(&self, size: f32) -> FontId {
        if self.classic.all_bold {
            bold(size)
        } else {
            medium(size)
        }
    }

    pub fn semibold(&self, size: f32) -> FontId {
        if self.classic.all_bold {
            return bold(size);
        }
        semibold(size)
    }

    pub fn bold(&self, size: f32) -> FontId {
        bold(size)
    }

    pub fn display(&self, size: f32) -> FontId {
        FontId::new(size, egui::FontFamily::Name("display".into()))
    }

    /// Artist/time text: the preset's `artist_alpha` over `on_surface` (one alpha), else `on_surface_variant`.
    pub fn byline_color(&self) -> Color32 {
        self.classic
            .artist_alpha
            .map_or(self.on_surface_variant, |a| unorm_tint(self.on_surface, a))
    }

    /// Eyebrow strapline color (`strap_alpha` over `on_surface` via strict UNORM).
    pub fn strap_color(&self) -> Color32 {
        if self.classic.strap_alpha >= 0.999 {
            self.on_surface_variant
        } else {
            unorm_tint(self.on_surface, self.classic.strap_alpha)
        }
    }

    /// Resting card subtitle color (`card_look.subtitle_alpha` over `on_surface` via strict UNORM).
    pub fn card_subtitle_color(&self) -> Color32 {
        if self.classic.card_look.subtitle_alpha >= 0.999 {
            self.on_surface_variant
        } else {
            unorm_tint(self.on_surface, self.classic.card_look.subtitle_alpha)
        }
    }

    /// Section heading `RichText` with preset `heading_font()` and `heading_tracking_em`.
    pub fn heading_rich_text(&self, title: impl Into<String>) -> egui::RichText {
        let mut rt = egui::RichText::new(title)
            .font(self.heading_font())
            .color(self.on_surface);
        if self.classic.heading_tracking_em.abs() > 1e-4 {
            rt = rt.extra_letter_spacing(
                self.classic.heading_tracking_em * self.classic.heading_px,
            );
        }
        rt
    }

    /// ytm-rs-ref has no monospace UI text: numeric readouts use the preset's own UI weight.
    pub fn mono(&self, size: f32) -> FontId {
        self.medium(size)
    }

    pub fn weighted(&self, weight: FontWeight, size: f32) -> FontId {
        match weight {
            FontWeight::Light => self.light(size),
            FontWeight::Regular => self.regular(size),
            FontWeight::Medium => self.medium(size),
            FontWeight::SemiBold => self.semibold(size),
            FontWeight::Bold | FontWeight::ExtraBold => self.bold(size),
        }
    }

    /// Section / shelf heading font from the preset's `heading_px` + `heading_weight`.
    pub fn heading_font(&self) -> FontId {
        self.weighted(self.classic.heading_weight, self.classic.heading_px)
    }

    pub fn body_font(&self, size: f32) -> FontId {
        self.regular(size)
    }

    pub fn ui_font(&self, size: f32) -> FontId {
        self.medium(size)
    }

    pub fn menu_fill(&self) -> Color32 {
        self.classic
            .menu_color
            .filter(|_| !self.is_light)
            .unwrap_or(if self.is_light {
                Color32::WHITE
            } else {
                self.surface_container_highest
            })
    }

    pub fn menu_stroke(&self) -> Stroke {
        let a = if self.is_light {
            self.classic.menu_border_alpha.max(0.08)
        } else {
            self.classic.menu_border_alpha
        };
        if a > 0.0 {
            Stroke::new(1.0_f32, unorm_ink(self.is_light, a))
        } else {
            Stroke::NONE
        }
    }

    /// Resolves seek progress fill color, inverting white preset tokens to `TEXT_LIGHT` in Light Mode.
    pub fn progress_color(&self) -> Color32 {
        match self.classic.progress_color {
            Some(c) if self.is_light && relative_luminance(c) > 0.72 => TEXT_LIGHT,
            Some(c) => c,
            None => self.primary,
        }
    }

    /// Keeps Now Playing Fullscreen always dark over album artwork even when Light Mode is active.
    pub fn dark_for_now_playing(&self) -> Self {
        if !self.is_light {
            return *self;
        }
        let base = self.classic.solid_dark;
        let lift = Color32::from_rgb(248, 245, 252);
        let surface_container_low = mix_rgb(base, lift, 0.04);
        let surface_container = mix_rgb(base, lift, 0.07);
        let surface_container_high = mix_rgb(base, lift, 0.11);
        let surface_container_highest = mix_rgb(base, lift, 0.16);
        let raw_accent = match self.classic.accent {
            AccentMode::Fixed(c) => c,
            AccentMode::Cover | AccentMode::System => self.primary,
        };
        let (hue, chroma, _) = rgb_to_hct(raw_accent.r(), raw_accent.g(), raw_accent.b());
        let is_achromatic_white = chroma < 8.0 && relative_luminance(raw_accent) > 0.72;
        let (primary, on_primary, primary_container, on_primary_container, secondary_container, active_title) =
            if is_achromatic_white {
                (
                    Color32::WHITE,
                    Color32::from_rgb(18, 18, 22),
                    Color32::from_rgb(56, 56, 64),
                    Color32::WHITE,
                    Color32::from_rgb(42, 42, 48),
                    Color32::WHITE,
                )
            } else {
                let p = if wcag_contrast(raw_accent, surface_container_high) >= 4.5 {
                    raw_accent
                } else {
                    hct_tone_color(hue, chroma.clamp(40.0, 80.0), 74.0)
                };
                let on_p = ink_on(p);
                let pc = mix_rgb(base, p, 0.28);
                let on_pc = mix_rgb(p, Color32::WHITE, 0.78);
                let sc = mix_rgb(surface_container_high, p, 0.10);
                let at = if chroma >= 12.0 {
                    hct_tone_color(hue, chroma.clamp(32.0, 68.0), 82.0)
                } else {
                    Color32::WHITE
                };
                (p, on_p, pc, on_pc, sc, at)
            };
        Self {
            is_light: false,
            surface: base,
            surface_container_low,
            surface_container,
            surface_container_high,
            surface_container_highest,
            primary,
            on_primary,
            primary_container,
            on_primary_container,
            secondary_container,
            on_secondary_container: TEXT,
            on_surface: TEXT,
            on_surface_variant: self.classic.text_dim_dark.unwrap_or(TEXT_DIM),
            text_faint: TEXT_FAINT,
            active_title,
            error: Color32::from_rgb(0xF2, 0xB8, 0xB5),
            error_container: Color32::from_rgb(0x5E, 0x1F, 0x1D),
            ..*self
        }
    }

    /// Light -> Dark chrome blend at eased Now Playing progress `t` (`0.0` = Light, `1.0` =
    /// exactly `dark_for_now_playing()`). Dark themes are returned unchanged.
    pub fn lerp_to_dark(&self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        if !self.is_light || t <= 0.0 {
            return *self;
        }
        let d = self.dark_for_now_playing();
        if t >= 1.0 {
            return d;
        }
        let l = |a: Color32, b: Color32| lerp_premul(a, b, t);
        let surface = l(self.surface, d.surface);
        let primary = l(self.primary, d.primary);
        let primary_container = l(self.primary_container, d.primary_container);
        let secondary_container = l(self.secondary_container, d.secondary_container);
        // Text never lerps through mid-gray; snap ink to whichever pure pole maximizes contrast.
        let ink = ink_on(surface);
        Self {
            is_light: ink == Color32::BLACK,
            chrome_t: t,
            surface,
            surface_container_low: l(self.surface_container_low, d.surface_container_low),
            surface_container: l(self.surface_container, d.surface_container),
            surface_container_high: l(self.surface_container_high, d.surface_container_high),
            surface_container_highest: l(
                self.surface_container_highest,
                d.surface_container_highest,
            ),
            primary,
            on_primary: ink_on(primary),
            primary_container,
            on_primary_container: ink_on(primary_container),
            secondary_container,
            on_secondary_container: ink_on(secondary_container),
            on_surface: ink,
            on_surface_variant: ink,
            text_faint: ink,
            active_title: ink,
            error: l(self.error, d.error),
            error_container: l(self.error_container, d.error_container),
            ..*self
        }
    }

    /// Returns `(fill, hover_fill, fg)` for selectable filter/tab chips (`ytm-rs` `widgets.rs:657`).
    pub fn chip(&self, selected: bool) -> (Color32, Color32, Color32) {
        if selected {
            if self.classic.chip_accent {
                (self.primary, self.primary, self.on_primary)
            } else {
                (self.on_surface, self.on_surface, ink_on(self.on_surface))
            }
        } else {
            (
                unorm_ink(self.is_light, 0.09),
                unorm_ink(self.is_light, 0.15),
                self.on_surface,
            )
        }
    }

    /// Returns `(fill, hover_fill, fg)` for secondary pill buttons (`ytm-rs` `widgets.rs:593`).
    pub fn secondary_button(&self) -> (Color32, Color32, Color32) {
        let [a, h] = self.classic.button_fill;
        (
            unorm_ink(self.is_light, a),
            unorm_ink(self.is_light, a + h),
            self.on_surface,
        )
    }

    /// Returns `(fill, hover_fill, fg)` for primary `"Phát tất cả"` CTAs (`ytm-rs` `widgets.rs:591`).
    pub fn primary_cta(&self) -> (Color32, Color32, Color32) {
        if self.is_light {
            (self.on_surface, Color32::BLACK, Color32::WHITE)
        } else {
            (
                Color32::from_gray(240),
                Color32::WHITE,
                Color32::from_gray(12),
            )
        }
    }

    pub fn bar_height(&self) -> f32 {
        if self.classic.player_bar_floating {
            self.classic.bar_height + self.classic.bar_margin[1]
        } else {
            self.classic.bar_height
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
            self.classic.bar_height + self.classic.bar_margin[1] + 24.0
        } else {
            0.0
        }
    }

    pub fn content_margin(&self) -> egui::Margin {
        egui::Margin {
            left: 24,
            right: 16,
            top: self.classic.page_top_inset.round().clamp(0.0, 127.0) as i8,
            bottom: 20,
        }
    }

    pub fn scaled_anim_secs(&self, base_secs: f32) -> f32 {
        if self.anim_speed <= 0.01 {
            0.0
        } else {
            (base_secs / self.anim_speed).clamp(0.01, 2.0)
        }
    }

    pub fn linux_rice_from_seed(seed_rgb: [u8; 3]) -> Self {
        let (hue, raw_chroma, _) = rgb_to_hct(seed_rgb[0], seed_rgb[1], seed_rgb[2]);
        let accent_chroma = raw_chroma.clamp(38.0, 72.0);
        let neutral_chroma = (raw_chroma * 0.14).clamp(6.0, 14.0);
        let secondary_chroma = (raw_chroma * 0.34).clamp(16.0, 30.0);

        Self {
            lang: AppLanguage::default(),
            preset: ThemePreset::LinuxRice,
            classic: PresetId::BetterYtm.spec(),
            is_light: false,
            chrome_t: 0.0,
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
            text_faint: hct_tone_color(hue, neutral_chroma * 0.75, 68.0),
            active_title: hct_tone_color(hue, accent_chroma, 83.0),
            error: Color32::from_rgb(0xFF, 0xB4, 0xAB),
            error_container: Color32::from_rgb(0x78, 0x1D, 0x1D),
        }
    }

    pub fn active_row_title_color(&self, cover_accent: Option<Color32>) -> Color32 {
        if self.classic.id == PresetId::BetterYtm {
            return if self.is_light {
                self.on_surface
            } else {
                Color32::WHITE
            };
        }
        if self.classic.row_look.accent_playing_title {
            return self.primary;
        }
        if let Some(acc) = cover_accent {
            let (hue, chroma, _) = rgb_to_hct(acc.r(), acc.g(), acc.b());
            if chroma >= 12.0 {
                return if self.is_light {
                    hct_tone_color(hue, chroma.clamp(38.0, 78.0), 36.0)
                } else {
                    hct_tone_color(hue, chroma.clamp(32.0, 68.0), 82.0)
                };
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
            unorm_tint(base, f32::from(a) / 255.0)
        }
    }

    pub fn central_panel_fill(&self) -> Color32 {
        let a = self.central_fill_alpha();
        if a == 255 {
            self.surface
        } else {
            unorm_tint(self.surface, f32::from(a) / 255.0)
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
        crate::ui::classic::vector::set_active_preset(ctx, self.classic.id);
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

        style.visuals.window_shadow = Shadow::NONE;
        style.visuals.popup_shadow = Shadow::NONE;
        style.visuals.window_stroke = Stroke::NONE;
        style.visuals.window_corner_radius = CornerRadius::same(16);
        style.visuals.menu_corner_radius = CornerRadius::same(14);
        style.visuals.slider_trailing_fill = true;

        style.visuals.selection.bg_fill = unorm_tint(self.primary, 0.28);
        style.visuals.selection.stroke = Stroke::NONE;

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
        style.interaction.selectable_labels = false;

        let mut scroll = egui::style::ScrollStyle::floating();
        scroll.bar_width = self.classic.scrollbar_width;
        scroll.floating_width = 6.0;
        scroll.floating_allocated_width = 0.0;
        scroll.handle_min_length = 28.0;
        scroll.bar_inner_margin = 4.0;
        scroll.bar_outer_margin = 5.0;
        scroll.dormant_handle_opacity = 0.0; // invisible at rest, fades in on scroll/hover
        scroll.active_handle_opacity = 0.58;
        scroll.interact_handle_opacity = 0.90;
        scroll.dormant_background_opacity = 0.0;
        scroll.active_background_opacity = 0.0;
        scroll.interact_background_opacity = 0.0;
        scroll.foreground_color = true;
        style.spacing.scroll = scroll;

        style.text_styles.insert(TextStyle::Heading, self.display(20.0));
        style.text_styles.insert(TextStyle::Body, self.regular(14.0));
        style.text_styles.insert(TextStyle::Button, self.medium(13.5));
        style.text_styles.insert(TextStyle::Small, self.regular(12.0));
        style.text_styles.insert(TextStyle::Monospace, self.mono(12.5));

        ctx.set_style(style);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::color::{blend_over, unorm_ink, unorm_white};
    use crate::ui::fonts::configure_vietnamese_fonts;
    use crate::ui::wallpaper::WallpaperBackdrop;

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
            assert_eq!(style.visuals.selection.stroke, Stroke::NONE);
            assert_eq!(style.visuals.widgets.noninteractive.bg_stroke, Stroke::NONE);
            assert_eq!(style.visuals.widgets.inactive.bg_stroke, Stroke::NONE);
            assert_eq!(style.visuals.widgets.hovered.bg_stroke, Stroke::NONE);
            assert_eq!(style.visuals.widgets.active.bg_stroke, Stroke::NONE);
            assert!(style.spacing.scroll.floating);
            assert!((style.spacing.scroll.bar_width - 11.0).abs() < 1e-4);
            assert!((style.spacing.scroll.floating_width - 6.0).abs() < 1e-4);
            assert_eq!(style.spacing.scroll.floating_allocated_width, 0.0);
            assert!((style.spacing.scroll.bar_outer_margin - 5.0).abs() < 1e-4);
            assert!((style.spacing.scroll.dormant_handle_opacity - 0.0).abs() < 1e-4);
            assert!((style.spacing.scroll.active_handle_opacity - 0.58).abs() < 1e-4);
            assert!((style.spacing.scroll.interact_handle_opacity - 0.90).abs() < 1e-4);
            assert!((style.spacing.scroll.handle_min_length - 28.0).abs() < 1e-4);

            let white_pill = unorm_white(0.07);
            let base_bg = Color32::from_rgb(0x0F, 0x0E, 0x0D);
            let blended = blend_over(white_pill, base_bg);
            assert!(
                wcag_contrast(theme.active_row_title_color(None), blended) >= 4.5,
                "active row title accent must have >= 4.5:1 contrast"
            );
            assert!(
                wcag_contrast(
                    theme.active_row_title_color(Some(Color32::from_rgb(40, 20, 10))),
                    blended
                ) >= 4.5
            );
        }
        let warm = BongTheme::from_preset(ThemePreset::BongWarm);
        assert_eq!(warm.primary, YTM_IDLE_ACCENT);
        assert_ne!(warm.primary, Color32::from_rgb(0xF2, 0x8B, 0x50));
    }

    #[test]
    fn all_five_presets_pass_wcag_aa_including_queue_row_duration_in_light_and_dark() {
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
                    Color32::from_rgb(0x60, 0xCD, 0xFF),
                    false,
                );
                let ctx = egui::Context::default();
                theme.apply(&ctx);
                let scroll = ctx.style().spacing.scroll;
                assert!(scroll.floating);
                assert!((scroll.bar_width - 11.0).abs() < 1e-4, "{preset_id:?} scrollbar must be 11px");

                assert!(wcag_contrast(theme.on_surface, theme.surface) >= 4.5);
                assert!(wcag_contrast(theme.on_surface_variant, theme.surface) >= 4.5);

                let drawer_bg = if theme.is_light {
                    theme.surface
                } else {
                    theme.surface_elevated()
                };
                let row_fill = unorm_ink(theme.is_light, theme.classic.row_look.current_alpha);
                let row_bg = blend_over(row_fill, drawer_bg);
                let dur_contrast = wcag_contrast(theme.text_faint, row_bg);
                let min_dur = if theme.is_light { 3.0 } else { 4.5 };
                assert!(
                    dur_contrast >= min_dur,
                    "{preset_id:?} {mode:?}: duration contrast {dur_contrast:.2} < {min_dur}"
                );
            }
        }
    }

    #[test]
    fn light_mode_derives_surface_bypasses_dark_menu_and_deepens_bright_accents() {
        assert_eq!(
            crate::ui::classic::preset::derived_light(Color32::BLACK),
            Color32::from_rgb(243, 243, 243)
        );
        assert_eq!(
            crate::ui::classic::preset::derived_light(Color32::from_rgb(0xFF, 0xFF, 0xFF)),
            Color32::from_rgb(252, 252, 252)
        );

        let light_bg = Color32::from_rgb(0xF3, 0xF3, 0xF3);
        let deepened = deepen_for_light(Color32::from_rgb(0x60, 0xCD, 0xFF), light_bg, 3.0);
        assert!(wcag_contrast(deepened, light_bg) >= 3.0);

        for preset_id in PresetId::ALL {
            let light_theme = BongTheme::from_appearance(
                &AppearanceConfig {
                    preset: preset_id,
                    theme_mode: ThemeMode::Light,
                    ..Default::default()
                },
                Some(Color32::from_rgb(0xFF, 0xEE, 0x40)),
                Color32::from_rgb(0x60, 0xCD, 0xFF),
                true,
            );
            assert!(light_theme.is_light);
            assert_eq!(light_theme.on_surface, TEXT_LIGHT);
            assert_eq!(light_theme.on_surface_variant, TEXT_DIM_LIGHT);
            assert_eq!(light_theme.text_faint, TEXT_FAINT_LIGHT);
            assert_eq!(light_theme.menu_fill(), Color32::WHITE);
            assert!(wcag_contrast(light_theme.primary, light_theme.surface) >= 3.0);
            assert!(relative_luminance(light_theme.progress_color()) < 0.5);

            let np_dark = light_theme.dark_for_now_playing();
            assert!(!np_dark.is_light);
            assert_eq!(np_dark.on_surface, TEXT);
            assert_eq!(np_dark.surface, light_theme.classic.solid_dark);
        }
    }

    #[test]
    fn light_to_dark_chrome_lerp_endpoints_and_midpoint_for_all_presets() {
        use crate::ui::classic::chrome::{notch_fill, notch_fill_blend};
        assert_eq!(np_chrome_t(true, 0.0), 0.0);
        assert_eq!(np_chrome_t(true, 0.5), 0.5);
        assert_eq!(np_chrome_t(true, 1.0), 1.0);
        assert_eq!(np_chrome_t(false, 0.5), 0.0, "dark themes never blend");

        for preset_id in PresetId::ALL {
            let light = BongTheme::from_appearance(
                &AppearanceConfig {
                    preset: preset_id,
                    theme_mode: ThemeMode::Light,
                    ..Default::default()
                },
                None,
                Color32::from_rgb(0x60, 0xCD, 0xFF),
                true,
            );
            let dark = light.dark_for_now_playing();
            let t0 = light.lerp_to_dark(0.0);
            assert!(t0.is_light && t0.on_surface == light.on_surface);
            assert_eq!(notch_fill_blend(&t0), notch_fill(true));
            let t1 = light.lerp_to_dark(1.0);
            assert!(!t1.is_light && t1.on_surface == dark.on_surface);
            assert_eq!(notch_fill_blend(&t1), notch_fill(false));

            let mid = light.lerp_to_dark(0.5);
            assert_eq!(mid.chrome_t, 0.5);
            assert!(
                wcag_contrast(mid.on_surface, mid.surface) >= 4.5,
                "{preset_id:?}: mid lerp ink contrast < 4.5"
            );
            assert_ne!(mid.surface, light.surface);
            assert_ne!(mid.surface, dark.surface);
            assert_ne!(notch_fill_blend(&mid), notch_fill(true));
            assert_ne!(notch_fill_blend(&mid), notch_fill(false));

            // Dark themes pass through untouched.
            assert_eq!(dark.lerp_to_dark(0.5).surface, dark.surface);
        }
    }

    #[test]
    fn apple_music_refine_all_bold_preserves_bold_800_and_monospace() {
        let amr = BongTheme::from_appearance(
            &AppearanceConfig {
                preset: PresetId::AppleMusicRefine,
                ..Default::default()
            },
            None,
            Color32::WHITE,
            false,
        );
        assert_eq!(amr.light(12.0), bold(12.0));
        assert_eq!(amr.regular(14.0), bold(14.0));
        assert_eq!(amr.medium(13.0), bold(13.0));
        assert_eq!(amr.semibold(15.0), bold(15.0));
        assert_eq!(amr.weighted(FontWeight::Light, 11.0), bold(11.0));
        assert_eq!(amr.weighted(FontWeight::Regular, 13.0), bold(13.0));
        assert_eq!(amr.weighted(FontWeight::Medium, 13.0), bold(13.0));
        assert_eq!(amr.weighted(FontWeight::SemiBold, 14.0), bold(14.0));
        assert_eq!(amr.weighted(FontWeight::Bold, 16.0), bold(16.0));
        assert_eq!(amr.body_font(13.0), bold(13.0));
        assert_eq!(amr.ui_font(14.0), bold(14.0));
        assert_eq!(amr.mono(11.5), bold(11.5));

        let ctx = egui::Context::default();
        amr.apply(&ctx);
        let style = ctx.style();
        assert_eq!(style.text_styles[&TextStyle::Body], bold(14.0));
        assert_eq!(style.text_styles[&TextStyle::Small], bold(12.0));
        assert_eq!(style.text_styles[&TextStyle::Button], bold(13.5));
        assert_eq!(style.text_styles[&TextStyle::Monospace], bold(12.5));

        let bytm = BongTheme::from_appearance(
            &AppearanceConfig {
                preset: PresetId::BetterYtm,
                ..Default::default()
            },
            None,
            Color32::WHITE,
            false,
        );
        assert_eq!(bytm.regular(14.0), regular(14.0));
        assert_eq!(bytm.medium(13.0), medium(13.0));
        assert_eq!(bytm.semibold(15.0), semibold(15.0));
        assert_eq!(bytm.weighted(FontWeight::Medium, 13.0), medium(13.0));
        assert_eq!(bytm.weighted(FontWeight::SemiBold, 15.0), semibold(15.0));
        assert_eq!(bytm.weighted(FontWeight::Bold, 16.0), bold(16.0));
    }

    #[test]
    fn linux_rice_backdrop_paints_on_background_layer_underneath_all_panels_with_wcag_contrast() {
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let mut backdrop = WallpaperBackdrop::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(960.0, 600.0));
        let mut theme = BongTheme::from_preset(ThemePreset::LinuxRice);
        let mut switch_back_clicked = false;
        let mut btn_rect = egui::Rect::NOTHING;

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

                egui::CentralPanel::default()
                    .frame(egui::Frame::new().fill(theme.central_panel_fill()))
                    .show(ctx, |ui| {
                        let resp = ui.button("Bông");
                        btn_rect = resp.rect;
                        if resp.clicked() {
                            switch_back_clicked = true;
                        }
                    });
            },
        );
        let tex_id = backdrop.texture_id().expect("backdrop texture loaded");
        assert!(out.shapes.iter().any(|cs| matches!(&cs.shape, egui::Shape::Mesh(m) if m.texture_id == tex_id)));

        let brightest_prebaked_bg = Color32::from_rgb(143, 143, 143);
        let scrimmed_bg = blend_over(WallpaperBackdrop::SCRIM_COLOR, brightest_prebaked_bg);
        assert!(wcag_contrast(theme.on_surface, scrimmed_bg) >= 4.5);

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
                        if ui.button("Bông").clicked() {
                            switch_back_clicked = true;
                        }
                    });
            },
        );
        assert!(switch_back_clicked);
    }

    #[test]
    fn clarity_dark_and_light_theme_tokens_and_green_playing_titles() {
        let spotify_green = Color32::from_rgb(0x1D, 0xB9, 0x54);
        let warm_brown = Color32::from_rgb(180, 100, 40);
        let dark = BongTheme::from_appearance(
            &AppearanceConfig {
                preset: PresetId::Clarity,
                theme_mode: ThemeMode::Dark,
                ..Default::default()
            },
            Some(warm_brown),
            Color32::from_rgb(0x60, 0xCD, 0xFF),
            false,
        );
        assert!(!dark.is_light);
        assert_eq!(dark.classic.page_bg, crate::ui::classic::preset::PageBg::Solid);
        assert!(!dark.classic.cover_on_pages(false));
        assert_eq!(dark.classic.solid_dark, Color32::from_rgb(0x0C, 0x0A, 0x0E));
        assert_eq!(
            dark.classic.resolved_solid_light(),
            Color32::from_rgb(0xF6, 0xF4, 0xF8)
        );
        assert_eq!(dark.primary, spotify_green);
        assert_eq!(dark.surface, Color32::from_rgb(0x0C, 0x0A, 0x0E));
        assert!(dark.surface.b() > dark.surface.r());
        assert_eq!(dark.on_surface_variant, Color32::from_rgb(0xB3, 0xB3, 0xB3));
        assert_eq!(dark.menu_fill(), Color32::from_rgb(0x0E, 0x0E, 0x12));
        assert_eq!(dark.active_row_title_color(Some(warm_brown)), spotify_green);

        let light = BongTheme::from_appearance(
            &AppearanceConfig {
                preset: PresetId::Clarity,
                theme_mode: ThemeMode::Light,
                ..Default::default()
            },
            Some(warm_brown),
            Color32::from_rgb(0x60, 0xCD, 0xFF),
            true,
        );
        assert!(light.is_light);
        assert_eq!(light.surface, Color32::from_rgb(0xF6, 0xF4, 0xF8));
        assert_eq!(light.on_surface, TEXT_LIGHT);
        assert_eq!(light.on_surface_variant, TEXT_DIM_LIGHT);
        assert_eq!(light.menu_fill(), Color32::WHITE);
        assert_eq!(light.progress_color(), TEXT_LIGHT);
        assert!(wcag_contrast(light.primary, light.surface) >= 3.0);
        assert!(wcag_contrast(light.active_row_title_color(None), light.surface_container) >= 3.0);
        assert_eq!(
            light.dark_for_now_playing().on_surface_variant,
            Color32::from_rgb(0xB3, 0xB3, 0xB3)
        );
    }

    #[test]
    fn fluent_system_accent_derives_contrast_safe_dark_and_light_variants() {
        let accents = [
            (Color32::from_rgb(0x00, 0x78, 0xD7), true),
            (Color32::from_rgb(0xFF, 0xB9, 0x00), true),
            (Color32::from_rgb(0xE8, 0x11, 0x23), true),
            (Color32::from_rgb(0x10, 0x7C, 0x10), true),
            (Color32::from_rgb(0x60, 0xCD, 0xFF), true),
            (Color32::from_rgb(0xF0, 0xF0, 0xF0), false),
            (Color32::from_rgb(0x10, 0x10, 0x10), false),
        ];
        for (sys, chromatic) in accents {
            let dark = BongTheme::from_appearance(
                &AppearanceConfig {
                    preset: PresetId::Fluent,
                    theme_mode: ThemeMode::Dark,
                    ..Default::default()
                },
                None,
                sys,
                false,
            );
            let light = BongTheme::from_appearance(
                &AppearanceConfig {
                    preset: PresetId::Fluent,
                    theme_mode: ThemeMode::Light,
                    ..Default::default()
                },
                None,
                sys,
                true,
            );
            for (label, t) in [("dark", &dark), ("light", &light)] {
                let p_surf = wcag_contrast(t.primary, t.surface);
                let on_p = wcag_contrast(t.on_primary, t.primary);
                assert!(p_surf >= 4.5, "{sys:?} {label}: primary/surface {p_surf:.2} < 4.5");
                assert!(on_p >= 4.5, "{sys:?} {label}: on_primary/primary {on_p:.2} < 4.5");
            }
            if chromatic {
                assert!(
                    relative_luminance(light.primary) <= relative_luminance(dark.primary),
                    "{sys:?}: light primary ({:?}) should not be brighter than dark primary ({:?})",
                    light.primary,
                    dark.primary
                );
            }
        }
    }

    #[test]
    fn five_presets_interactive_surfaces_meet_wcag_aa_dark_and_light() {
        let covers = [
            Color32::from_rgb(0xFF, 0xEE, 0x40),
            Color32::from_rgb(0x10, 0x20, 0x40),
        ];
        let sys_accent = Color32::from_rgb(0x00, 0x78, 0xD7);

        for preset_id in PresetId::ALL {
            for mode in [ThemeMode::Dark, ThemeMode::Light] {
                let mut min_primary = f32::INFINITY;
                let mut min_secondary = f32::INFINITY;
                let mut min_chip_idle = f32::INFINITY;
                let mut min_chip_sel = f32::INFINITY;
                let mut min_sec_btn = f32::INFINITY;
                let mut min_cta = f32::INFINITY;
                let mut min_lerp = f32::INFINITY;

                for cover in covers {
                    let theme = BongTheme::from_appearance(
                        &AppearanceConfig {
                            preset: preset_id,
                            theme_mode: mode,
                            ..Default::default()
                        },
                        Some(cover),
                        sys_accent,
                        mode == ThemeMode::Light,
                    );
                    let bg = theme.surface;

                    let c_prim = wcag_contrast(theme.on_surface, bg);
                    let c_sec = wcag_contrast(theme.on_surface_variant, bg);
                    let c_faint = wcag_contrast(theme.text_faint, bg);
                    min_primary = min_primary.min(c_prim);
                    min_secondary = min_secondary.min(c_sec);
                    assert!(c_prim >= 4.5, "{preset_id:?} {mode:?}: primary text {c_prim:.2}");
                    assert!(c_sec >= 4.5, "{preset_id:?} {mode:?}: secondary text {c_sec:.2}");
                    assert!(c_faint >= 3.0, "{preset_id:?} {mode:?}: text_faint {c_faint:.2}");

                    let (ci_fill, ci_hover, ci_fg) = theme.chip(false);
                    let ci_idle_c = wcag_contrast(ci_fg, blend_over(ci_fill, bg));
                    let ci_hover_c = wcag_contrast(ci_fg, blend_over(ci_hover, bg));
                    min_chip_idle = min_chip_idle.min(ci_idle_c.min(ci_hover_c));
                    assert!(ci_idle_c >= 4.5, "{preset_id:?} {mode:?}: chip idle {ci_idle_c:.2}");
                    assert!(ci_hover_c >= 4.5, "{preset_id:?} {mode:?}: chip hover {ci_hover_c:.2}");

                    let (cs_fill, _, cs_fg) = theme.chip(true);
                    let cs_fg_c = wcag_contrast(cs_fg, cs_fill);
                    let cs_bg_c = wcag_contrast(cs_fill, bg);
                    min_chip_sel = min_chip_sel.min(cs_fg_c);
                    assert!(cs_fg_c >= 4.5, "{preset_id:?} {mode:?}: chip sel fg {cs_fg_c:.2}");
                    assert!(cs_bg_c >= 3.0, "{preset_id:?} {mode:?}: chip sel vs bg {cs_bg_c:.2}");

                    let (sb_fill, sb_hover, sb_fg) = theme.secondary_button();
                    let sb_idle_c = wcag_contrast(sb_fg, blend_over(sb_fill, bg));
                    let sb_hover_c = wcag_contrast(sb_fg, blend_over(sb_hover, bg));
                    min_sec_btn = min_sec_btn.min(sb_idle_c.min(sb_hover_c));
                    assert!(sb_idle_c >= 4.5, "{preset_id:?} {mode:?}: sec btn idle {sb_idle_c:.2}");
                    assert!(sb_hover_c >= 4.5, "{preset_id:?} {mode:?}: sec btn hover {sb_hover_c:.2}");

                    let (cta_fill, cta_hover, cta_fg) = theme.primary_cta();
                    let cta_fg_c = wcag_contrast(cta_fg, cta_fill);
                    let cta_hover_c = wcag_contrast(cta_fg, cta_hover);
                    let cta_bg_c = wcag_contrast(cta_fill, bg);
                    min_cta = min_cta.min(cta_fg_c.min(cta_hover_c));
                    assert!(cta_fg_c >= 4.5, "{preset_id:?} {mode:?}: cta fg {cta_fg_c:.2}");
                    assert!(cta_hover_c >= 4.5, "{preset_id:?} {mode:?}: cta hover {cta_hover_c:.2}");
                    assert!(cta_bg_c >= 3.0, "{preset_id:?} {mode:?}: cta vs bg {cta_bg_c:.2}");

                    let row_bg = blend_over(unorm_ink(theme.is_light, theme.classic.row_look.current_alpha), bg);
                    let row_c = wcag_contrast(theme.active_row_title_color(Some(cover)), row_bg);
                    assert!(row_c >= 4.5, "{preset_id:?} {mode:?}: active row {row_c:.2}");

                    if mode == ThemeMode::Light {
                        for t in [0.0_f32, 0.5, 1.0] {
                            let m = theme.lerp_to_dark(t);
                            let m_prim = wcag_contrast(m.on_surface, m.surface);
                            let m_var = wcag_contrast(m.on_surface_variant, m.surface);
                            let m_on_p = wcag_contrast(m.on_primary, m.primary);
                            let m_icon_hov = wcag_contrast(
                                m.on_surface,
                                blend_over(unorm_ink(m.is_light, 0.10), m.surface),
                            );
                            let var_min = if t == 0.0 || t == 1.0 { 4.5 } else { 3.0 };
                            min_lerp = min_lerp.min(m_prim.min(m_var).min(m_on_p).min(m_icon_hov));
                            assert!(m_prim >= 4.5, "{preset_id:?} t={t}: on_surface {m_prim:.2}");
                            assert!(m_var >= var_min, "{preset_id:?} t={t}: on_surface_variant {m_var:.2}");
                            assert!(m_on_p >= 4.5, "{preset_id:?} t={t}: on_primary {m_on_p:.2}");
                            assert!(m_icon_hov >= 3.0, "{preset_id:?} t={t}: icon hover {m_icon_hov:.2}");
                        }
                    }
                }
                eprintln!(
                    "MATRIX|{:?}|{:?}|prim={:.2}|sec={:.2}|chip_idle={:.2}|chip_sel={:.2}|sec_btn={:.2}|cta={:.2}|lerp={}",
                    preset_id,
                    mode,
                    min_primary,
                    min_secondary,
                    min_chip_idle,
                    min_chip_sel,
                    min_sec_btn,
                    min_cta,
                    if mode == ThemeMode::Light {
                        format!("{min_lerp:.2}")
                    } else {
                        "-".to_string()
                    }
                );
            }
        }
    }

    #[test]
    fn spicy_2c3_dark_and_light_wcag_aa_including_strap_subtitle_and_np_lerp() {
        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            let theme = BongTheme::from_appearance(
                &AppearanceConfig {
                    preset: PresetId::Spicy,
                    theme_mode: mode,
                    ..Default::default()
                },
                Some(Color32::from_rgb(0xFF, 0xEE, 0x40)),
                Color32::WHITE,
                mode == ThemeMode::Light,
            );
            let bg = theme.surface;

            let c_strap = wcag_contrast(blend_over(theme.strap_color(), bg), bg);
            let c_sub = wcag_contrast(blend_over(theme.card_subtitle_color(), bg), bg);
            let c_byline = wcag_contrast(blend_over(theme.byline_color(), bg), bg);
            assert!(c_strap >= 4.5, "Spicy {mode:?} strap contrast {c_strap:.2} < 4.5");
            assert!(c_sub >= 4.5, "Spicy {mode:?} subtitle contrast {c_sub:.2} < 4.5");
            assert!(c_byline >= 4.5, "Spicy {mode:?} byline contrast {c_byline:.2} < 4.5");

            let (ci_fill, _, ci_fg) = theme.chip(false);
            assert!(wcag_contrast(ci_fg, blend_over(ci_fill, bg)) >= 4.5);
            let (cs_fill, _, cs_fg) = theme.chip(true);
            assert!(wcag_contrast(cs_fg, cs_fill) >= 4.5);
            let (sb_fill, _, sb_fg) = theme.secondary_button();
            assert!(wcag_contrast(sb_fg, blend_over(sb_fill, bg)) >= 4.5);
            let (cta_fill, _, cta_fg) = theme.primary_cta();
            assert!(wcag_contrast(cta_fg, cta_fill) >= 4.5);

            if mode == ThemeMode::Light {
                for t in [0.0_f32, 0.5, 1.0] {
                    let lerped = theme.lerp_to_dark(t);
                    assert!(wcag_contrast(lerped.on_surface, lerped.surface) >= 4.5);
                    assert!(wcag_contrast(lerped.on_primary, lerped.primary) >= 4.5);
                }
            }
        }
    }
}
