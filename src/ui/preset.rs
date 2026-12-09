use std::path::{Path, PathBuf};

use egui::Color32;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PresetId {
    AppleMusicRefine,
    #[serde(rename = "appletify")]
    AppleTify,
    BetterYtm,
    #[serde(alias = "modern-player")]
    Clarity,
    #[default]
    YtmRs,
    Classic,
    AppleMusic,
    Fluent,
    SpinningRecord,
    Minimal,
    Darky,
    #[serde(alias = "glassy-blur")]
    Lucid,
}

impl PresetId {
    pub const ALL: [PresetId; 12] = [
        PresetId::AppleMusicRefine,
        PresetId::AppleTify,
        PresetId::BetterYtm,
        PresetId::Clarity,
        PresetId::YtmRs,
        PresetId::Classic,
        PresetId::AppleMusic,
        PresetId::Fluent,
        PresetId::SpinningRecord,
        PresetId::Minimal,
        PresetId::Darky,
        PresetId::Lucid,
    ];

    #[cfg_attr(not(test), allow(dead_code))]
    pub const fn id_str(self) -> &'static str {
        match self {
            Self::AppleMusicRefine => "apple-music-refine",
            Self::AppleTify => "appletify",
            Self::BetterYtm => "better-ytm",
            Self::Clarity => "clarity",
            Self::YtmRs => "ytm-rs",
            Self::Classic => "classic",
            Self::AppleMusic => "apple-music",
            Self::Fluent => "fluent",
            Self::SpinningRecord => "spinning-record",
            Self::Minimal => "minimal",
            Self::Darky => "darky",
            Self::Lucid => "lucid",
        }
    }

    pub const fn display_name(self) -> &'static str {
        match self {
            Self::AppleMusicRefine => "Apple Music Refine",
            Self::AppleTify => "AppleTify",
            Self::BetterYtm => "Better-YTM",
            Self::Clarity => "Clarity",
            Self::YtmRs => "ytm-rs",
            Self::Classic => "Classic",
            Self::AppleMusic => "Apple Music",
            Self::Fluent => "Fluent",
            Self::SpinningRecord => "Spinning Record",
            Self::Minimal => "Minimal",
            Self::Darky => "Darky",
            Self::Lucid => "Lucid",
        }
    }

    pub const fn blurb(self) -> &'static str {
        match self {
            Self::AppleMusicRefine => "Viên thuốc nổi 60px, thông tin ở giữa, thẻ kính Đang phát.",
            Self::AppleTify => "Viên thuốc nổi tối đa 1200px, nút phát tối giản, thanh bên trong suốt.",
            Self::BetterYtm => "Thanh nổi 90px bo nhẹ, bìa trái 60px, tiến trình đặt trên nút phát.",
            Self::Clarity => "Thanh nổi bo góc 20px, tiến trình cạnh dưới, nhấn xanh nổi bật.",
            Self::YtmRs => "Màu nhấn theo bìa nhạc, thanh phát kính mờ mặc định.",
            Self::Classic => "Nền tối thuần với điểm nhấn đỏ cổ điển.",
            Self::AppleMusic => "Thanh phát gọn 64px, thông tin bài đặt ở giữa.",
            Self::Fluent => "Lấy màu hệ thống Windows, chỉ báo thanh bên dạng vạch.",
            Self::SpinningRecord => "Đĩa than xoay tròn liên tục khi phát trong Đang phát.",
            Self::Minimal => "Nút phát viền mảnh, thanh dưới trong suốt thanh thoát.",
            Self::Darky => "Nền đen sâu, thông tin ở giữa và tiến trình dày 8px.",
            Self::Lucid => "Thanh 76px kính mờ, thông tin ở giữa, bo góc 16px đồng bộ.",
        }
    }

    pub const fn spec(self) -> ClassicPreset {
        match self {
            Self::AppleMusicRefine => ClassicPreset {
                id: Self::AppleMusicRefine,
                accent: AccentMode::Cover,
                player_bar_floating: true,
                bar_height: 60.0,
                bar_radius: 50,
                bar_margin: [20.0, 14.0],
                bar_color: Some(Color32::from_rgb(0x1E, 0x1E, 0x1E)),
                bar_alpha: 0.90,
                bar_layout: BarLayout::SongMiddle,
                progress_placement: ProgressPlacement::BottomEdge,
                progress_px: 3.0,
                sidebar: SidebarStyle::Glass,
                cover_radius: 20,
                np_title_glass_card: true,
                font: UiFontFamily::Inter,
                ..ClassicPreset::base(Self::AppleMusicRefine)
            },
            Self::AppleTify => ClassicPreset {
                id: Self::AppleTify,
                accent: AccentMode::Fixed(Color32::from_rgb(0xFA, 0x24, 0x3C)),
                solid_dark: Color32::BLACK,
                player_bar_floating: true,
                bar_height: 58.0,
                bar_radius: 50,
                bar_max_px: Some(1200.0),
                bar_margin: [20.0, 14.0],
                bar_color: Some(Color32::from_rgb(0x1E, 0x1E, 0x1E)),
                bar_alpha: 0.90,
                bar_layout: BarLayout::SongMiddle,
                progress_placement: ProgressPlacement::BottomEdge,
                progress_px: 2.0,
                progress_inset: 60.0,
                play_button: PlayButtonStyle::Bare,
                sidebar: SidebarStyle::Transparent,
                cover_radius: 20,
                font: UiFontFamily::Inter,
                ..ClassicPreset::base(Self::AppleTify)
            },
            Self::BetterYtm => ClassicPreset {
                id: Self::BetterYtm,
                accent: AccentMode::Fixed(Color32::WHITE),
                solid_dark: Color32::from_rgb(0x03, 0x03, 0x03),
                player_bar_floating: true,
                bar_height: 90.0,
                bar_radius: 6,
                bar_margin: [16.0, 8.0],
                bar_color: Some(Color32::from_rgb(0x05, 0x05, 0x05)),
                bar_alpha: 0.94,
                bar_layout: BarLayout::SongLeft,
                progress_placement: ProgressPlacement::AboveTransport,
                progress_px: 5.0,
                sidebar: SidebarStyle::Solid,
                cover_radius: 6,
                thumb_radius: 6,
                font: UiFontFamily::Inter,
                ..ClassicPreset::base(Self::BetterYtm)
            },
            Self::Clarity => ClassicPreset {
                id: Self::Clarity,
                accent: AccentMode::Fixed(Color32::from_rgb(0x1D, 0xB9, 0x54)),
                player_bar_floating: true,
                bar_height: 92.0,
                bar_radius: 20,
                bar_margin: [16.0, 8.0],
                bar_color: Some(Color32::from_rgb(0x0E, 0x0E, 0x12)),
                bar_alpha: 0.90,
                bar_layout: BarLayout::Standard,
                progress_placement: ProgressPlacement::BottomEdge,
                progress_px: 4.0,
                sidebar: SidebarStyle::Glass,
                cover_radius: 20,
                font: UiFontFamily::PlusJakartaSans,
                ..ClassicPreset::base(Self::Clarity)
            },
            Self::YtmRs => ClassicPreset {
                id: Self::YtmRs,
                accent: AccentMode::Cover,
                solid_dark: Color32::from_rgb(0x0C, 0x0A, 0x0E),
                bar_height: 86.0,
                bar_layout: BarLayout::Standard,
                progress_placement: ProgressPlacement::TopEdge,
                progress_px: 3.0,
                sidebar: SidebarStyle::Glass,
                cover_radius: 12,
                font: UiFontFamily::Inter,
                ..ClassicPreset::base(Self::YtmRs)
            },
            Self::Classic => ClassicPreset {
                id: Self::Classic,
                accent: AccentMode::Fixed(Color32::from_rgb(0xFF, 0x30, 0x48)),
                solid_dark: Color32::from_rgb(0x0C, 0x0A, 0x0E),
                ambient_cover_sync: false,
                bar_height: 86.0,
                sidebar: SidebarStyle::Glass,
                cover_radius: 12,
                font: UiFontFamily::Inter,
                ..ClassicPreset::base(Self::Classic)
            },
            Self::AppleMusic => ClassicPreset {
                id: Self::AppleMusic,
                accent: AccentMode::Fixed(Color32::from_rgb(0xFA, 0x58, 0x6A)),
                solid_dark: Color32::BLACK,
                bar_height: 64.0,
                bar_color: Some(Color32::BLACK),
                bar_alpha: 0.92,
                bar_layout: BarLayout::SongMiddle,
                progress_placement: ProgressPlacement::TopEdge,
                progress_px: 3.0,
                progress_color: Some(Color32::WHITE),
                sidebar: SidebarStyle::Solid,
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
                bar_height: 80.0,
                bar_border: true,
                sidebar: SidebarStyle::Transparent,
                nav_indicator: NavIndicatorStyle::LeftBar,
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
                bar_height: 86.0,
                sidebar: SidebarStyle::Glass,
                cover_shape: CoverShape::SpinningRecord,
                cover_brightness: 0.72,
                progress_color: Some(Color32::from_rgb(0xC4, 0xC4, 0xC4)),
                font: UiFontFamily::Inter,
                ..ClassicPreset::base(Self::SpinningRecord)
            },
            Self::Minimal => ClassicPreset {
                id: Self::Minimal,
                accent: AccentMode::Fixed(Color32::WHITE),
                bar_height: 78.0,
                play_button: PlayButtonStyle::Ghost,
                chip_style: ChipStyle::Ghost,
                progress_thumb: false,
                progress_alpha: 0.60,
                bar_alpha: 0.0,
                sidebar: SidebarStyle::Transparent,
                search_radius: 20,
                search_border_alpha: 0.10,
                row_radius: 14,
                font: UiFontFamily::PlusJakartaSans,
                ..ClassicPreset::base(Self::Minimal)
            },
            Self::Darky => ClassicPreset {
                id: Self::Darky,
                accent: AccentMode::Fixed(Color32::from_rgb(0xFA, 0x58, 0x6A)),
                solid_dark: Color32::BLACK,
                bar_height: 64.0,
                bar_layout: BarLayout::SongMiddle,
                bar_color: Some(Color32::from_rgb(0x14, 0x14, 0x14)),
                bar_alpha: 0.92,
                progress_placement: ProgressPlacement::TopEdge,
                progress_px: 8.0,
                progress_thumb: false,
                sidebar: SidebarStyle::Glass,
                cover_radius: 12,
                font: UiFontFamily::Inter,
                ..ClassicPreset::base(Self::Darky)
            },
            Self::Lucid => ClassicPreset {
                id: Self::Lucid,
                accent: AccentMode::Fixed(Color32::WHITE),
                bar_height: 76.0,
                bar_layout: BarLayout::SongMiddle,
                sidebar: SidebarStyle::Glass,
                cover_radius: 16,
                card_radius: 16,
                font: UiFontFamily::PlusJakartaSans,
                ..ClassicPreset::base(Self::Lucid)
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
    SongLeft,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ProgressPlacement {
    #[default]
    TopEdge,
    BottomEdge,
    AboveTransport,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlayButtonStyle {
    #[default]
    Filled,
    Ghost,
    Bare,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SidebarStyle {
    #[default]
    Glass,
    Transparent,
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
    pub bar_max_px: Option<f32>,
    pub bar_margin: [f32; 2],
    pub progress_placement: ProgressPlacement,
    pub progress_px: f32,
    pub progress_inset: f32,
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
    pub np_title_glass_card: bool,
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
            bar_max_px: None,
            bar_margin: [0.0, 0.0],
            progress_placement: ProgressPlacement::TopEdge,
            progress_px: 3.0,
            progress_inset: 0.0,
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
            np_title_glass_card: false,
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
    pub sync_page_bg: bool,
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
            sync_page_bg: false,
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
    fn classic_presets_are_twelve_unique_and_exclude_m3e() {
        assert_eq!(PresetId::ALL.len(), 12);
        let mut ids = HashSet::new();
        let mut floating_count = 0usize;
        let mut docked_count = 0usize;
        for id in PresetId::ALL {
            assert!(ids.insert(id.id_str()), "duplicate preset id {}", id.id_str());
            let lower_id = id.id_str().to_ascii_lowercase();
            let lower_name = id.display_name().to_ascii_lowercase();
            assert!(!lower_id.contains("m3e") && !lower_id.contains("material"));
            assert!(!lower_name.contains("m3e") && !lower_name.contains("material"));
            let spec = id.spec();
            assert_eq!(spec.id, id);
            if spec.player_bar_floating {
                floating_count += 1;
            } else {
                docked_count += 1;
            }
        }
        assert_eq!(floating_count, 4);
        assert_eq!(docked_count, 8);

        // Verify distinct signature chrome/layout tokens across all 12 presets.
        let amr = PresetId::AppleMusicRefine.spec();
        assert!(amr.player_bar_floating);
        assert_eq!(amr.bar_layout, BarLayout::SongMiddle);
        assert_eq!(amr.progress_placement, ProgressPlacement::BottomEdge);
        assert!(amr.np_title_glass_card);

        let at = PresetId::AppleTify.spec();
        assert!(at.player_bar_floating);
        assert_eq!(at.bar_max_px, Some(1200.0));
        assert_eq!(at.progress_inset, 60.0);
        assert_eq!(at.play_button, PlayButtonStyle::Bare);
        assert_eq!(at.sidebar, SidebarStyle::Transparent);

        let bytm = PresetId::BetterYtm.spec();
        assert!(bytm.player_bar_floating);
        assert_eq!(bytm.bar_layout, BarLayout::SongLeft);
        assert_eq!(bytm.progress_placement, ProgressPlacement::AboveTransport);
        assert_eq!(bytm.sidebar, SidebarStyle::Solid);

        let clarity = PresetId::Clarity.spec();
        assert!(clarity.player_bar_floating);
        assert_eq!(clarity.bar_layout, BarLayout::Standard);
        assert_eq!(clarity.progress_placement, ProgressPlacement::BottomEdge);

        assert!(!PresetId::Classic.spec().ambient_cover_sync);
        assert_eq!(PresetId::AppleMusic.spec().bar_layout, BarLayout::SongMiddle);
        assert_eq!(PresetId::Fluent.spec().nav_indicator, NavIndicatorStyle::LeftBar);
        assert_eq!(
            PresetId::SpinningRecord.spec().cover_shape,
            CoverShape::SpinningRecord
        );
        assert_eq!(PresetId::Minimal.spec().play_button, PlayButtonStyle::Ghost);
        assert_eq!(PresetId::Darky.spec().progress_px, 8.0);
        assert_eq!(PresetId::Lucid.spec().bar_height, 76.0);
        assert_eq!(PresetId::Lucid.spec().cover_radius, 16);
    }

    #[test]
    fn appearance_config_deserializes_empty_and_partial_and_legacy_json_to_defaults() {
        let empty: AppearanceConfig = serde_json::from_str("{}").expect("empty json");
        assert_eq!(empty, AppearanceConfig::default());
        assert!(!empty.sync_page_bg);

        let partial: AppearanceConfig =
            serde_json::from_str(r#"{"preset":"clarity","classic_titlebar":true}"#)
                .expect("partial json");
        assert_eq!(partial.preset, PresetId::Clarity);
        assert!(partial.classic_titlebar);
        assert!(partial.smooth_scroll);
        assert!(partial.anim_bg);
        assert!(!partial.sync_page_bg);
        assert_eq!(partial.ui_zoom, 1.0);

        let legacy_glass: AppearanceConfig =
            serde_json::from_str(r#"{"preset":"glassy-blur"}"#).expect("legacy glassy-blur");
        assert_eq!(legacy_glass.preset, PresetId::Lucid);

        let legacy_modern: AppearanceConfig =
            serde_json::from_str(r#"{"preset":"modern-player"}"#).expect("legacy modern-player");
        assert_eq!(legacy_modern.preset, PresetId::Clarity);

        let appletify: AppearanceConfig =
            serde_json::from_str(r#"{"preset":"appletify"}"#).expect("appletify");
        assert_eq!(appletify.preset, PresetId::AppleTify);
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
