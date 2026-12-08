use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use egui::epaint::Shadow;
use egui::{Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle};

/// Theme preset identifier; structured for Wave 3 `M3eTonal` and `LinuxRice` extensions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemePreset {
    #[default]
    BongWarm,
}

/// Material 3 Expressive strict tonal elevation palette (`Bông Warm` default).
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
    pub error: Color32,
    pub error_container: Color32,
    pub ready_badge: Color32,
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
                on_secondary_container: Color32::from_rgb(0xF3, 0xEC, 0xE6),
                on_surface: Color32::from_rgb(0xF3, 0xEC, 0xE6),
                on_surface_variant: Color32::from_rgb(0xB8, 0xAC, 0xA2),
                error: Color32::from_rgb(0xF2, 0xB8, 0xB5),
                error_container: Color32::from_rgb(0x5E, 0x1F, 0x1D),
                ready_badge: Color32::from_rgb(0x7C, 0xD9, 0x92),
            },
        }
    }

    pub fn preset_label(&self) -> &'static str {
        match self.preset {
            ThemePreset::BongWarm => "Bông Warm (Mặc định)",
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
        style.visuals.panel_fill = self.surface;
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

        let w = &mut style.visuals.widgets;
        w.noninteractive.bg_fill = self.surface_container;
        w.noninteractive.weak_bg_fill = self.surface_container_low;
        w.noninteractive.bg_stroke = Stroke::NONE;
        w.noninteractive.fg_stroke = Stroke::new(1.0_f32, self.on_surface_variant);
        w.noninteractive.corner_radius = CornerRadius::same(12);

        w.inactive.bg_fill = self.surface_container_high;
        w.inactive.weak_bg_fill = self.surface_container;
        w.inactive.bg_stroke = Stroke::NONE;
        w.inactive.fg_stroke = Stroke::new(1.0_f32, self.on_surface);
        w.inactive.corner_radius = CornerRadius::same(14);

        w.hovered.bg_fill = self.secondary_container;
        w.hovered.weak_bg_fill = self.secondary_container;
        w.hovered.bg_stroke = Stroke::NONE;
        w.hovered.fg_stroke = Stroke::new(1.0_f32, self.on_secondary_container);
        w.hovered.corner_radius = CornerRadius::same(14);
        w.hovered.expansion = 0.0;

        w.active.bg_fill = self.primary_container;
        w.active.weak_bg_fill = self.primary_container;
        w.active.bg_stroke = Stroke::NONE;
        w.active.fg_stroke = Stroke::new(1.0_f32, self.on_primary_container);
        w.active.corner_radius = CornerRadius::same(14);
        w.active.expansion = 0.0;

        w.open.bg_fill = self.secondary_container;
        w.open.weak_bg_fill = self.secondary_container;
        w.open.bg_stroke = Stroke::NONE;
        w.open.fg_stroke = Stroke::new(1.0_f32, self.on_secondary_container);

        style.spacing.item_spacing = egui::vec2(10.0, 8.0);
        style.spacing.button_padding = egui::vec2(12.0, 7.0);
        style.spacing.slider_rail_height = 4.0;
        style.spacing.scroll.bar_width = 6.0;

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

/// Builds 3-role Vietnamese-safe `FontDefinitions` (Display, Body, Tabular Mono) from
/// `assets/fonts/` if present, otherwise Windows system fonts (`Segoe UI Variable` / `Segoe UI`
/// + `Cascadia Mono` / `Consolas`) with zero `eframe` default_fonts bloat.
pub fn build_vietnamese_font_definitions() -> (FontDefinitions, Vec<PathBuf>) {
    let windir = std::env::var("WINDIR")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    let win_fonts = windir.join("Fonts");

    let body_candidates = [
        PathBuf::from("assets/fonts/BeVietnamPro-Regular.ttf"),
        win_fonts.join("SegUIVar.ttf"),
        win_fonts.join("segoeui.ttf"),
        PathBuf::from(r"C:\Windows\Fonts\segoeui.ttf"),
        win_fonts.join("arial.ttf"),
        PathBuf::from(r"C:\Windows\Fonts\arial.ttf"),
    ];
    let display_candidates = [
        PathBuf::from("assets/fonts/BricolageGrotesque-SemiBold.ttf"),
        win_fonts.join("segoeuib.ttf"),
        PathBuf::from(r"C:\Windows\Fonts\segoeuib.ttf"),
    ];
    let mono_candidates = [
        PathBuf::from("assets/fonts/JetBrainsMono-Regular.ttf"),
        win_fonts.join("CascadiaMono.ttf"),
        PathBuf::from(r"C:\Windows\Fonts\CascadiaMono.ttf"),
        win_fonts.join("consola.ttf"),
        PathBuf::from(r"C:\Windows\Fonts\consola.ttf"),
    ];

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

pub fn configure_vietnamese_fonts(ctx: &egui::Context) {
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
        tracing::warn!("Windows system fonts not found; falling back to default egui fonts");
    }
}
