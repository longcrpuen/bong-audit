use std::path::{Path, PathBuf};

use egui::Color32;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PresetId {
    #[default]
    YtmRs,
    Classic,
    AppleMusic,
    Fluent,
    SpinningRecord,
    GlassyBlur,
    Minimal,
    Darky,
    Clarity,
    ModernPlayer,
}

impl PresetId {
    pub const ALL: [PresetId; 10] = [
        PresetId::YtmRs,
        PresetId::Classic,
        PresetId::AppleMusic,
        PresetId::Fluent,
        PresetId::SpinningRecord,
        PresetId::GlassyBlur,
        PresetId::Minimal,
        PresetId::Darky,
        PresetId::Clarity,
        PresetId::ModernPlayer,
    ];

    #[cfg_attr(not(test), allow(dead_code))]
    pub const fn id_str(self) -> &'static str {
        match self {
            Self::YtmRs => "ytm-rs",
            Self::Classic => "classic",
            Self::AppleMusic => "apple-music",
            Self::Fluent => "fluent",
            Self::SpinningRecord => "spinning-record",
            Self::GlassyBlur => "glassy-blur",
            Self::Minimal => "minimal",
            Self::Darky => "darky",
            Self::Clarity => "clarity",
            Self::ModernPlayer => "modern-player",
        }
    }

    pub const fn display_name(self) -> &'static str {
        match self {
            Self::YtmRs => "ytm-rs",
            Self::Classic => "Classic",
            Self::AppleMusic => "Apple Music",
            Self::Fluent => "Fluent",
            Self::SpinningRecord => "Spinning Record",
            Self::GlassyBlur => "Glassy Blur",
            Self::Minimal => "Minimal",
            Self::Darky => "Darky",
            Self::Clarity => "Clarity",
            Self::ModernPlayer => "ModernPlayer",
        }
    }

    pub const fn blurb(self) -> &'static str {
        match self {
            Self::YtmRs => "Màu nhấn theo bìa nhạc, thanh phát kính mờ mặc định.",
            Self::Classic => "Nền tối thuần với điểm nhấn đỏ cổ điển.",
            Self::AppleMusic => "Thanh phát gọn 64px, thông tin bài đặt ở giữa.",
            Self::Fluent => "Lấy màu hệ thống Windows, chỉ báo thanh bên dạng vạch.",
            Self::SpinningRecord => "Đĩa than xoay tròn liên tục khi phát trong Đang phát.",
            Self::GlassyBlur => "Kính mờ tối giản với thanh tiến trình dày 8px bo tròn.",
            Self::Minimal => "Nút phát viền mảnh, thanh dưới trong suốt thanh thoát.",
            Self::Darky => "Nền đen sâu, thông tin ở giữa và tiến trình nổi trên mép.",
            Self::Clarity => "Thanh phát nổi bo góc lớn, tiến trình nằm cạnh dưới.",
            Self::ModernPlayer => "Bo góc 24px đồng bộ từ ảnh bìa đến thẻ bài hát.",
        }
    }

    pub const fn spec(self) -> ClassicPreset {
        match self {
            Self::YtmRs => ClassicPreset {
                id: Self::YtmRs,
                accent: AccentMode::Cover,
                solid_dark: Color32::from_rgb(0x0C, 0x0A, 0x0E),
                font: UiFontFamily::Inter,
                ..ClassicPreset::base(Self::YtmRs)
            },
            Self::Classic => ClassicPreset {
                id: Self::Classic,
                accent: AccentMode::Fixed(Color32::from_rgb(0xFF, 0x30, 0x48)),
                solid_dark: Color32::from_rgb(0x0C, 0x0A, 0x0E),
                ambient_cover_sync: false,
                font: UiFontFamily::Inter,
                ..ClassicPreset::base(Self::Classic)
            },
            Self::AppleMusic => ClassicPreset {
                id: Self::AppleMusic,
                accent: AccentMode::Fixed(Color32::from_rgb(0xFA, 0x58, 0x6A)),
                solid_dark: Color32::from_rgb(0x00, 0x00, 0x00),
                bar_height: 64.0,
                bar_color: Some(Color32::from_rgb(0x00, 0x00, 0x00)),
                bar_layout: BarLayout::SongMiddle,
                progress_px: 3.0,
                progress_color: Some(Color32::WHITE),
                chrome_radius: 6,
                cover_radius: 12,
                font: UiFontFamily::Inter,
                ..ClassicPreset::base(Self::AppleMusic)
            },
            Self::Fluent => ClassicPreset {
                id: Self::Fluent,
                accent: AccentMode::System,
                solid_dark: Color32::from_rgb(0x20, 0x20, 0x20),
                solid_light: Color32::from_rgb(0xF3, 0xF3, 0xF3),
                nav_indicator: NavIndicatorStyle::LeftBar,
                bar_border: true,
                accent_controls_default: true,
                card_radius: 8,
                chip_radius: 4,
                thumb_radius: 4,
                cover_radius: 8,
                font: UiFontFamily::Inter,
                ..ClassicPreset::base(Self::Fluent)
            },
            Self::SpinningRecord => ClassicPreset {
                id: Self::SpinningRecord,
                accent: AccentMode::Cover,
                cover_shape: CoverShape::SpinningRecord,
                cover_brightness: 0.72,
                progress_color: Some(Color32::from_rgb(0xC4, 0xC4, 0xC4)),
                font: UiFontFamily::Inter,
                ..ClassicPreset::base(Self::SpinningRecord)
            },
            Self::GlassyBlur => ClassicPreset {
                id: Self::GlassyBlur,
                accent: AccentMode::Fixed(Color32::WHITE),
                cover_radius: 16,
                bar_color: Some(Color32::from_rgb(0x14, 0x14, 0x14)),
                progress_placement: ProgressPlacement::TopEdge,
                progress_px: 8.0,
                progress_thumb: false,
                sidebar: SidebarStyle::Glass,
                font: UiFontFamily::Inter,
                ..ClassicPreset::base(Self::GlassyBlur)
            },
            Self::Minimal => ClassicPreset {
                id: Self::Minimal,
                accent: AccentMode::Fixed(Color32::WHITE),
                play_button: PlayButtonStyle::Ghost,
                chip_style: ChipStyle::Ghost,
                progress_thumb: false,
                progress_alpha: 0.60,
                bar_alpha: 0.0,
                search_radius: 20,
                search_border_alpha: 0.10,
                row_radius: 14,
                font: UiFontFamily::PlusJakartaSans,
                ..ClassicPreset::base(Self::Minimal)
            },
            Self::Darky => ClassicPreset {
                id: Self::Darky,
                accent: AccentMode::Fixed(Color32::from_rgb(0xFA, 0x58, 0x6A)),
                solid_dark: Color32::from_rgb(0x00, 0x00, 0x00),
                bar_height: 64.0,
                bar_layout: BarLayout::SongMiddle,
                bar_color: Some(Color32::from_rgb(0x14, 0x14, 0x14)),
                progress_placement: ProgressPlacement::TopEdge,
                progress_px: 8.0,
                progress_thumb: false,
                cover_radius: 12,
                font: UiFontFamily::Inter,
                ..ClassicPreset::base(Self::Darky)
            },
            Self::Clarity => ClassicPreset {
                id: Self::Clarity,
                accent: AccentMode::Fixed(Color32::from_rgb(0x1D, 0xB9, 0x54)),
                player_bar_floating: true,
                bar_height: 92.0,
                bar_radius: 20,
                bar_margin: [16.0, 8.0],
                bar_color: Some(Color32::from_rgb(0x0E, 0x0E, 0x12)),
                progress_placement: ProgressPlacement::BottomEdge,
                progress_px: 4.0,
                cover_radius: 20,
                font: UiFontFamily::PlusJakartaSans,
                ..ClassicPreset::base(Self::Clarity)
            },
            Self::ModernPlayer => ClassicPreset {
                id: Self::ModernPlayer,
                accent: AccentMode::Cover,
                cover_radius: 24,
                card_radius: 24,
                thumb_radius: 24,
                chip_radius: 6,
                chip_height: 26.0,
                scrollbar_width: 6.0,
                font: UiFontFamily::PlusJakartaSans,
                ..ClassicPreset::base(Self::ModernPlayer)
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccentMode {
    Cover,
    Fixed(Color32),
    System,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BarLayout {
    #[default]
    Standard,
    SongMiddle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ProgressPlacement {
    #[default]
    TopEdge,
    BottomEdge,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlayButtonStyle {
    #[default]
    Filled,
    Ghost,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SidebarStyle {
    #[default]
    Glass,
    Solid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NavIndicatorStyle {
    #[default]
    Pill,
    LeftBar,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CoverShape {
    #[default]
    Rounded,
    SpinningRecord,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ChipStyle {
    #[default]
    Filled,
    Ghost,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UiFontFamily {
    #[default]
    Inter,
    PlusJakartaSans,
}

impl UiFontFamily {
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Inter => "Inter",
            Self::PlusJakartaSans => "Plus Jakarta Sans",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FontChoice {
    #[default]
    Preset,
    Inter,
    PlusJakartaSans,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeMode {
    System,
    Light,
    #[default]
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AccentSource {
    Cover,
    #[default]
    Preset,
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClassicPreset {
    pub id: PresetId,
    pub accent: AccentMode,
    pub solid_dark: Color32,
    pub solid_light: Color32,
    pub ambient_cover_sync: bool,
    pub bar_height: f32,
    pub bar_radius: u8,
    pub bar_alpha: f32,
    pub bar_color: Option<Color32>,
    pub bar_layout: BarLayout,
    pub bar_border: bool,
    pub player_bar_floating: bool,
    pub bar_margin: [f32; 2],
    pub progress_placement: ProgressPlacement,
    pub progress_px: f32,
    pub progress_color: Option<Color32>,
    pub progress_thumb: bool,
    pub progress_alpha: f32,
    pub play_button: PlayButtonStyle,
    pub sidebar: SidebarStyle,
    pub nav_indicator: NavIndicatorStyle,
    pub accent_controls_default: bool,
    pub cover_shape: CoverShape,
    pub cover_brightness: f32,
    pub cover_radius: u8,
    pub card_radius: u8,
    pub thumb_radius: u8,
    pub chrome_radius: u8,
    pub search_radius: u8,
    pub search_border_alpha: f32,
    pub row_radius: u8,
    pub chip_style: ChipStyle,
    pub chip_radius: u8,
    pub chip_height: f32,
    pub scrollbar_width: f32,
    pub font: UiFontFamily,
}

impl ClassicPreset {
    const fn base(id: PresetId) -> Self {
        Self {
            id,
            accent: AccentMode::Cover,
            solid_dark: Color32::from_rgb(0x0C, 0x0A, 0x0E),
            solid_light: Color32::from_rgb(0xF5, 0xF4, 0xF8),
            ambient_cover_sync: true,
            bar_height: 86.0,
            bar_radius: 18,
            bar_alpha: 0.55,
            bar_color: None,
            bar_layout: BarLayout::Standard,
            bar_border: false,
            player_bar_floating: false,
            bar_margin: [0.0, 0.0],
            progress_placement: ProgressPlacement::TopEdge,
            progress_px: 3.0,
            progress_color: None,
            progress_thumb: true,
            progress_alpha: 1.0,
            play_button: PlayButtonStyle::Filled,
            sidebar: SidebarStyle::Glass,
            nav_indicator: NavIndicatorStyle::Pill,
            accent_controls_default: false,
            cover_shape: CoverShape::Rounded,
            cover_brightness: 1.0,
            cover_radius: 12,
            card_radius: 8,
            thumb_radius: 5,
            chrome_radius: 12,
            search_radius: 21,
            search_border_alpha: 0.0,
            row_radius: 14,
            chip_style: ChipStyle::Filled,
            chip_radius: 16,
            chip_height: 32.0,
            scrollbar_width: 9.0,
            font: UiFontFamily::Inter,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppearanceConfig {
    pub preset: PresetId,
    pub theme_mode: ThemeMode,
    pub accent_source: AccentSource,
    pub custom_accent: [u8; 3],
    pub accent_controls: bool,
    pub classic_titlebar: bool,
    pub centered_search_bar: bool,
    pub smooth_scroll: bool,
    pub seek_knob_always: bool,
    pub anim_bg: bool,
    pub bg_speed: f32,
    pub bg_brightness: f32,
    pub flat_bg: bool,
    pub flat_color: Option<[u8; 3]>,
    pub glass_on: bool,
    pub dim_bright: bool,
    pub font_choice: FontChoice,
    pub ui_zoom: f32,
    pub anim_speed: f32,
}

impl Default for AppearanceConfig {
    fn default() -> Self {
        Self {
            preset: PresetId::YtmRs,
            theme_mode: ThemeMode::Dark,
            accent_source: AccentSource::Preset,
            custom_accent: [0xF2, 0x8B, 0x50],
            accent_controls: false,
            classic_titlebar: false,
            centered_search_bar: false,
            smooth_scroll: true,
            seek_knob_always: false,
            anim_bg: true,
            bg_speed: 1.0,
            bg_brightness: 1.0,
            flat_bg: false,
            flat_color: None,
            glass_on: true,
            dim_bright: true,
            font_choice: FontChoice::Preset,
            ui_zoom: 1.0,
            anim_speed: 1.0,
        }
    }
}

impl AppearanceConfig {
    pub fn sanitize(&mut self) {
        if !self.bg_speed.is_finite() {
            self.bg_speed = 1.0;
        }
        self.bg_speed = self.bg_speed.clamp(0.0, 2.0);

        if !self.bg_brightness.is_finite() {
            self.bg_brightness = 1.0;
        }
        self.bg_brightness = self.bg_brightness.clamp(0.2, 1.5);

        if !self.ui_zoom.is_finite() {
            self.ui_zoom = 1.0;
        }
        self.ui_zoom = self.ui_zoom.clamp(0.8, 1.5);

        if !self.anim_speed.is_finite() {
            self.anim_speed = 1.0;
        }
        self.anim_speed = self.anim_speed.clamp(0.0, 2.0);
    }

    pub fn resolved_font(&self) -> UiFontFamily {
        match self.font_choice {
            FontChoice::Preset => self.preset.spec().font,
            FontChoice::Inter => UiFontFamily::Inter,
            FontChoice::PlusJakartaSans => UiFontFamily::PlusJakartaSans,
        }
    }

    pub fn custom_accent_color(&self) -> Color32 {
        Color32::from_rgb(
            self.custom_accent[0],
            self.custom_accent[1],
            self.custom_accent[2],
        )
    }

    pub fn flat_color32(&self) -> Option<Color32> {
        self.flat_color
            .map(|rgb| Color32::from_rgb(rgb[0], rgb[1], rgb[2]))
    }

    pub fn load(path: &Path) -> Self {
        let Ok(raw) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        let mut cfg: Self = serde_json::from_str(&raw).unwrap_or_default();
        cfg.sanitize();
        cfg
    }

    pub fn save(&self, path: &Path) {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            let _ = std::fs::create_dir_all(parent);
        }
        let mut copy = self.clone();
        copy.sanitize();
        if let Ok(json) = serde_json::to_string_pretty(&copy) {
            let _ = std::fs::write(path, json);
        }
    }
}

pub fn resolve_config_path() -> PathBuf {
    if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
        let trimmed = local_app_data.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed).join("bong").join("config.json");
        }
    }
    PathBuf::from("bong_config.json")
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BgAnimGuardInput {
    pub anim_bg: bool,
    pub flat_bg: bool,
    pub ambient_cover_sync: bool,
    pub bg_speed: f32,
    pub is_playing: bool,
    pub has_track: bool,
    pub window_visible: bool,
    pub window_minimized: bool,
}

/// Power guard for ambient Mesh Drift background animation.
/// Must return `false` when paused, minimized, occluded, disabled, or flat.
pub fn should_animate_bg(input: BgAnimGuardInput) -> bool {
    input.anim_bg
        && !input.flat_bg
        && input.ambient_cover_sync
        && input.bg_speed > 0.0
        && input.is_playing
        && input.has_track
        && input.window_visible
        && !input.window_minimized
}

#[cfg(windows)]
fn read_hkcu_dword(subkey: &str, value_name: &str) -> Option<u32> {
    use core::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    use windows::core::PCWSTR;

    let subkey_w: Vec<u16> = std::ffi::OsStr::new(subkey)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let value_w: Vec<u16> = std::ffi::OsStr::new(value_name)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    let mut data: u32 = 0;
    let mut size: u32 = std::mem::size_of::<u32>() as u32;
    // SAFETY: Null-terminated UTF-16 registry paths and stack DWORD buffer with exact byte size.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey_w.as_ptr()),
            PCWSTR(value_w.as_ptr()),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut data).cast::<c_void>()),
            Some(&raw mut size),
        )
    };
    if status.is_ok() { Some(data) } else { None }
}

/// Reads Windows DWM accent color (`HKCU\Software\Microsoft\Windows\DWM\ColorizationColor`),
/// falling back safely to Fluent Sky `#4CC2FF`.
pub fn read_windows_accent_color() -> Color32 {
    #[cfg(windows)]
    if let Some(argb) = read_hkcu_dword(r"Software\Microsoft\Windows\DWM", "ColorizationColor") {
        let r = ((argb >> 16) & 0xFF) as u8;
        let g = ((argb >> 8) & 0xFF) as u8;
        let b = (argb & 0xFF) as u8;
        return Color32::from_rgb(r, g, b);
    }
    Color32::from_rgb(0x4C, 0xC2, 0xFF)
}

/// Reads Windows app light/dark preference (`AppsUseLightTheme`), defaulting to `false` (Dark).
pub fn read_windows_apps_use_light_theme() -> bool {
    #[cfg(windows)]
    if let Some(val) = read_hkcu_dword(
        r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
        "AppsUseLightTheme",
    ) {
        return val != 0;
    }
    false
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn classic_presets_are_ten_unique_and_exclude_m3e() {
        assert_eq!(PresetId::ALL.len(), 10);
        let mut ids = HashSet::new();
        for id in PresetId::ALL {
            assert!(ids.insert(id.id_str()), "duplicate preset id {}", id.id_str());
            let lower_id = id.id_str().to_ascii_lowercase();
            let lower_name = id.display_name().to_ascii_lowercase();
            assert!(!lower_id.contains("m3e") && !lower_id.contains("material"));
            assert!(!lower_name.contains("m3e") && !lower_name.contains("material"));
            assert_eq!(id.spec().id, id);
        }

        // Verify distinct signature tokens across presets.
        assert!(!PresetId::Classic.spec().ambient_cover_sync);
        assert_eq!(PresetId::AppleMusic.spec().bar_layout, BarLayout::SongMiddle);
        assert_eq!(PresetId::Fluent.spec().nav_indicator, NavIndicatorStyle::LeftBar);
        assert_eq!(
            PresetId::SpinningRecord.spec().cover_shape,
            CoverShape::SpinningRecord
        );
        assert_eq!(PresetId::GlassyBlur.spec().progress_px, 8.0);
        assert_eq!(PresetId::Minimal.spec().play_button, PlayButtonStyle::Ghost);
        assert_eq!(PresetId::Darky.spec().bar_height, 64.0);
        assert!(PresetId::Clarity.spec().player_bar_floating);
        assert_eq!(PresetId::ModernPlayer.spec().cover_radius, 24);
    }

    #[test]
    fn appearance_config_deserializes_empty_and_partial_json_to_defaults() {
        let empty: AppearanceConfig = serde_json::from_str("{}").expect("empty json");
        assert_eq!(empty, AppearanceConfig::default());

        let partial: AppearanceConfig =
            serde_json::from_str(r#"{"preset":"clarity","classic_titlebar":true}"#)
                .expect("partial json");
        assert_eq!(partial.preset, PresetId::Clarity);
        assert!(partial.classic_titlebar);
        assert!(partial.smooth_scroll);
        assert!(partial.anim_bg);
        assert_eq!(partial.ui_zoom, 1.0);
    }

    #[test]
    fn bg_anim_power_guard_blocks_all_idle_states() {
        let base = BgAnimGuardInput {
            anim_bg: true,
            flat_bg: false,
            ambient_cover_sync: true,
            bg_speed: 1.0,
            is_playing: true,
            has_track: true,
            window_visible: true,
            window_minimized: false,
        };
        assert!(should_animate_bg(base));
        assert!(!should_animate_bg(BgAnimGuardInput {
            is_playing: false,
            ..base
        }));
        assert!(!should_animate_bg(BgAnimGuardInput {
            window_minimized: true,
            ..base
        }));
        assert!(!should_animate_bg(BgAnimGuardInput {
            window_visible: false,
            ..base
        }));
        assert!(!should_animate_bg(BgAnimGuardInput {
            flat_bg: true,
            ..base
        }));
        assert!(!should_animate_bg(BgAnimGuardInput {
            ambient_cover_sync: false,
            ..base
        }));
        assert!(!should_animate_bg(BgAnimGuardInput {
            bg_speed: 0.0,
            ..base
        }));
        assert!(!should_animate_bg(BgAnimGuardInput {
            anim_bg: false,
            ..base
        }));
        assert!(!should_animate_bg(BgAnimGuardInput {
            has_track: false,
            ..base
        }));
    }
}
