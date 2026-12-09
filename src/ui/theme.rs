use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use egui::epaint::Shadow;
use egui::{
    Color32, ColorImage, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Order,
    Rect, Stroke, TextureHandle, TextureOptions, TextStyle, pos2,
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
pub const TEXT_DIM: Color32 = Color32::from_rgb(178, 172, 186);
pub const TEXT_FAINT: Color32 = Color32::from_rgb(130, 124, 140);
pub const ACTIVE_TITLE_WARM: Color32 = Color32::from_rgb(255, 176, 133);

/// Material 3 Expressive strict tonal elevation palette.
#[derive(Debug, Clone, Copy)]
pub struct BongTheme {
    pub preset: ThemePreset,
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
    pub fn from_preset(preset: ThemePreset) -> Self {
        match preset {
            ThemePreset::BongWarm => Self {
                preset,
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

    /// Generates a Matugen-style HCT tonal palette from an extracted wallpaper RGB seed.
    pub fn linux_rice_from_seed(seed_rgb: [u8; 3]) -> Self {
        let (hue, raw_chroma, _) = rgb_to_hct(seed_rgb[0], seed_rgb[1], seed_rgb[2]);
        let accent_chroma = raw_chroma.clamp(38.0, 72.0);
        let neutral_chroma = (raw_chroma * 0.14).clamp(6.0, 14.0);
        let secondary_chroma = (raw_chroma * 0.34).clamp(16.0, 30.0);

        Self {
            preset: ThemePreset::LinuxRice,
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
        [
            f32::from(self.surface.r()) / 255.0,
            f32::from(self.surface.g()) / 255.0,
            f32::from(self.surface.b()) / 255.0,
            1.0,
        ]
    }

    pub fn apply(&self, ctx: &egui::Context) {
        let mut style = (*ctx.style()).clone();
        style.visuals = egui::Visuals::dark();
        style.visuals.dark_mode = true;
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

        // Keep widget foreground strokes crisp neutral white so floating scrollbars (`foreground_color = true`)
        // never inherit a warm brownish or peach tint (`override_text_color` still drives body text).
        const SCROLL_HANDLE_WHITE: Color32 = Color32::from_rgb(245, 245, 245);
        let w = &mut style.visuals.widgets;
        w.noninteractive.bg_fill = self.surface_container;
        w.noninteractive.weak_bg_fill = self.surface_container_low;
        w.noninteractive.bg_stroke = Stroke::NONE;
        w.noninteractive.fg_stroke = Stroke::new(1.0_f32, SCROLL_HANDLE_WHITE);
        w.noninteractive.corner_radius = CornerRadius::same(12);

        w.inactive.bg_fill = self.surface_container_high;
        w.inactive.weak_bg_fill = self.surface_container;
        w.inactive.bg_stroke = Stroke::NONE;
        w.inactive.fg_stroke = Stroke::new(1.0_f32, SCROLL_HANDLE_WHITE);
        w.inactive.corner_radius = CornerRadius::same(14);

        w.hovered.bg_fill = self.secondary_container;
        w.hovered.weak_bg_fill = self.secondary_container;
        w.hovered.bg_stroke = Stroke::NONE;
        w.hovered.fg_stroke = Stroke::new(1.0_f32, SCROLL_HANDLE_WHITE);
        w.hovered.corner_radius = CornerRadius::same(14);
        w.hovered.expansion = 0.0;

        w.active.bg_fill = self.primary_container;
        w.active.weak_bg_fill = self.primary_container;
        w.active.bg_stroke = Stroke::NONE;
        w.active.fg_stroke = Stroke::new(1.0_f32, SCROLL_HANDLE_WHITE);
        w.active.corner_radius = CornerRadius::same(14);
        w.active.expansion = 0.0;

        w.open.bg_fill = self.secondary_container;
        w.open.weak_bg_fill = self.secondary_container;
        w.open.bg_stroke = Stroke::NONE;
        w.open.fg_stroke = Stroke::new(1.0_f32, SCROLL_HANDLE_WHITE);

        style.spacing.item_spacing = egui::vec2(10.0, 8.0);
        style.spacing.button_padding = egui::vec2(12.0, 7.0);
        style.spacing.slider_rail_height = 4.0;

        // Floating thin overlay scrollbar matching `ytm-rs/src/theme.rs` with crisp neutral white handle.
        let mut scroll = egui::style::ScrollStyle::floating();
        scroll.bar_width = 9.0;
        scroll.floating_width = 2.5;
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

        style.text_styles.insert(
            TextStyle::Heading,
            FontId::new(20.0, FontFamily::Name("display".into())),
        );
        style.text_styles.insert(
            TextStyle::Body,
            FontId::new(14.0, FontFamily::Proportional),
        );
        style.text_styles.insert(
            TextStyle::Button,
            FontId::new(13.5, FontFamily::Proportional),
        );
        style.text_styles.insert(
            TextStyle::Small,
            FontId::new(12.0, FontFamily::Proportional),
        );
        style.text_styles.insert(
            TextStyle::Monospace,
            FontId::new(12.5, FontFamily::Monospace),
        );

        ctx.set_style(style);
    }
}

pub fn display_font_id(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("display".into()))
}

pub fn semibold_font_id(size: f32) -> FontId {
    display_font_id(size)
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

#[cfg(windows)]
fn map_font_file_static(path: &Path) -> Option<&'static [u8]> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_GENERIC_READ, FILE_SHARE_DELETE, FILE_SHARE_READ,
        FILE_SHARE_WRITE, GetFileSizeEx, OPEN_EXISTING,
    };
    use windows::Win32::System::Memory::{
        CreateFileMappingW, FILE_MAP_READ, MapViewOfFile, PAGE_READONLY,
    };
    use windows::core::PCWSTR;

    static MAPPED_FONTS: OnceLock<Mutex<HashMap<PathBuf, &'static [u8]>>> = OnceLock::new();
    let cache = MAPPED_FONTS.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock() {
        if let Some(&slice) = guard.get(path) {
            return Some(slice);
        }
    }

    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    // SAFETY: Read-only Win32 file mapping keeps shared OS pages backed for process lifetime.
    let slice = unsafe {
        let Ok(file) = CreateFileW(
            PCWSTR(wide.as_ptr()),
            FILE_GENERIC_READ.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        ) else {
            return None;
        };

        let mut size_bytes: i64 = 0;
        let size_ok = GetFileSizeEx(file, &raw mut size_bytes).is_ok()
            && size_bytes > 0
            && size_bytes <= 64 * 1024 * 1024;
        if !size_ok {
            let _ = CloseHandle(file);
            return None;
        }
        let Ok(len) = usize::try_from(size_bytes) else {
            let _ = CloseHandle(file);
            return None;
        };

        let mapping = CreateFileMappingW(file, None, PAGE_READONLY, 0, 0, PCWSTR::null());
        let _ = CloseHandle(file);
        let Ok(mapping) = mapping else {
            return None;
        };

        let view = MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, 0);
        let _ = CloseHandle(mapping);
        if view.Value.is_null() {
            return None;
        }

        std::slice::from_raw_parts(view.Value.cast::<u8>(), len)
    };

    if let Ok(mut guard) = cache.lock() {
        let entry = guard.entry(path.to_path_buf()).or_insert(slice);
        return Some(*entry);
    }
    Some(slice)
}

#[cfg(not(windows))]
fn map_font_file_static(_path: &Path) -> Option<&'static [u8]> {
    None
}

fn load_first_font(candidates: &[PathBuf]) -> Option<(PathBuf, FontData)> {
    for path in candidates {
        if let Some(static_bytes) = map_font_file_static(path) {
            return Some((path.clone(), FontData::from_static(static_bytes)));
        }
        if let Ok(bytes) = std::fs::read(path) {
            return Some((path.clone(), FontData::from_owned(bytes)));
        }
    }
    None
}

fn asset_font_candidates(filename: &str) -> Vec<PathBuf> {
    let mut out = vec![PathBuf::from("assets").join("fonts").join(filename)];
    if let Ok(exe) = std::env::current_exe() {
        let mut dir = exe.parent();
        for _ in 0..4 {
            let Some(d) = dir else { break };
            out.push(d.join("assets").join("fonts").join(filename));
            dir = d.parent();
        }
    }
    out
}

/// Builds 3-role Vietnamese-safe `FontDefinitions` (Display `Bricolage Grotesque`, Body
/// `Be Vietnam Pro`, Tabular Mono `JetBrains Mono`) from `assets/fonts/`, falling back to
/// Windows system fonts (`SegUIVar.ttf`, `segoeuib.ttf`, `CascadiaMono.ttf`) with zero-copy mmap.
pub fn build_vietnamese_font_definitions() -> (FontDefinitions, Vec<PathBuf>) {
    let windir = std::env::var("WINDIR")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    let win_fonts = windir.join("Fonts");

    let mut body_candidates = asset_font_candidates("BeVietnamPro-Regular.ttf");
    body_candidates.extend([
        win_fonts.join("SegUIVar.ttf"),
        win_fonts.join("segoeui.ttf"),
        PathBuf::from(r"C:\Windows\Fonts\segoeui.ttf"),
        win_fonts.join("arial.ttf"),
        PathBuf::from(r"C:\Windows\Fonts\arial.ttf"),
    ]);

    let mut display_candidates = asset_font_candidates("BricolageGrotesque-SemiBold.ttf");
    display_candidates.extend([
        win_fonts.join("segoeuib.ttf"),
        PathBuf::from(r"C:\Windows\Fonts\segoeuib.ttf"),
    ]);

    let mut mono_candidates = asset_font_candidates("JetBrainsMono-Regular.ttf");
    mono_candidates.extend([
        win_fonts.join("CascadiaMono.ttf"),
        PathBuf::from(r"C:\Windows\Fonts\CascadiaMono.ttf"),
        win_fonts.join("consola.ttf"),
        PathBuf::from(r"C:\Windows\Fonts\consola.ttf"),
    ]);

    let Some((body_path, body_data)) = load_first_font(&body_candidates) else {
        return (FontDefinitions::default(), Vec::new());
    };

    let mut fonts = FontDefinitions::empty();
    let mut loaded_paths = vec![body_path];

    let body_key = "bong_body".to_owned();
    fonts.font_data.insert(body_key.clone(), Arc::new(body_data));

    let mut display_chain = Vec::with_capacity(2);
    if let Some((disp_path, disp_data)) = load_first_font(&display_candidates) {
        let disp_key = "bong_display".to_owned();
        fonts.font_data.insert(disp_key.clone(), Arc::new(disp_data));
        display_chain.push(disp_key);
        loaded_paths.push(disp_path);
    }
    display_chain.push(body_key.clone());

    let mut mono_chain = Vec::with_capacity(2);
    if let Some((mono_path, mono_data)) = load_first_font(&mono_candidates) {
        let mono_key = "bong_mono".to_owned();
        fonts.font_data.insert(mono_key.clone(), Arc::new(mono_data));
        mono_chain.push(mono_key);
        loaded_paths.push(mono_path);
    }
    // Keep body font as fallback in Monospace so Vietnamese diacritics never render as tofu.
    mono_chain.push(body_key.clone());

    fonts
        .families
        .insert(FontFamily::Proportional, vec![body_key]);
    fonts
        .families
        .insert(FontFamily::Name("display".into()), display_chain);
    fonts.families.insert(FontFamily::Monospace, mono_chain);

    (fonts, loaded_paths)
}

pub fn configure_vietnamese_fonts(ctx: &egui::Context) -> Vec<PathBuf> {
    let (fonts, loaded_paths) = build_vietnamese_font_definitions();
    if !loaded_paths.is_empty() {
        let joined = loaded_paths
            .iter()
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>()
            .join(", ");
        tracing::info!("Loaded Vietnamese 3-role fonts: {joined}");
        ctx.set_fonts(fonts);
    } else {
        tracing::warn!("Vietnamese 3-role fonts not found; falling back to default egui fonts");
    }
    loaded_paths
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
