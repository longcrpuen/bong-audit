use std::path::{Path, PathBuf};

use egui::Color32;
use serde::{Deserialize, Serialize};

use crate::ui::ThemeFamily;
use crate::ui::fonts::{FontChoice, UiFontFamily};

pub const YTM_IDLE_ACCENT: Color32 = Color32::from_rgb(0xFF, 0x30, 0x48);
pub const FLUENT_FALLBACK_ACCENT: Color32 = Color32::from_rgb(0x60, 0xCD, 0xFF);
pub const QUEUE_DRAWER_DEFAULT_W: f32 = 340.0;
pub const QUEUE_DRAWER_MIN_W: f32 = 260.0;
pub const QUEUE_DRAWER_MAX_W: f32 = 520.0;

const fn default_queue_drawer_width() -> f32 {
    QUEUE_DRAWER_DEFAULT_W
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RowLook {
    pub height: f32,
    pub radius: u8,
    pub hover_alpha: f32,
    pub current_alpha: f32,
    pub current_bar_px: f32,
    pub accent_playing_title: bool,
    pub hover_border_alpha: f32,
}

impl RowLook {
    pub const BASE: Self = Self {
        height: 56.0,
        radius: 14,
        hover_alpha: 0.07,
        current_alpha: 0.07,
        current_bar_px: 0.0,
        accent_playing_title: false,
        hover_border_alpha: 0.0,
    };
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct QueueLook {
    pub radius: u8,
    pub thumb_radius: u8,
    pub side_pad: f32,
    pub surface_alpha: f32,
}

impl QueueLook {
    pub const BASE: Self = Self {
        radius: 14,
        thumb_radius: 6,
        side_pad: 14.0,
        surface_alpha: 0.86,
    };
}

/// Exactly 8 layout-distinct Classic presets. Removed ids stay loadable through serde aliases.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PresetId {
    #[serde(alias = "appletify", alias = "apple-music", alias = "darky")]
    AppleMusicRefine,
    BetterYtm,
    #[serde(alias = "modern-player")]
    Clarity,
    #[default]
    #[serde(alias = "classic", alias = "lucid", alias = "glassy-blur")]
    YtmRs,
    Spicy,
    Fluent,
    SpinningRecord,
    Minimal,
}

impl PresetId {
    pub const ALL: [PresetId; 8] = [
        PresetId::YtmRs,
        PresetId::AppleMusicRefine,
        PresetId::BetterYtm,
        PresetId::Clarity,
        PresetId::Spicy,
        PresetId::Fluent,
        PresetId::SpinningRecord,
        PresetId::Minimal,
    ];

    #[cfg_attr(not(test), allow(dead_code))]
    pub const fn id_str(self) -> &'static str {
        match self {
            Self::AppleMusicRefine => "apple-music-refine",
            Self::BetterYtm => "better-ytm",
            Self::Clarity => "clarity",
            Self::YtmRs => "ytm-rs",
            Self::Spicy => "spicy",
            Self::Fluent => "fluent",
            Self::SpinningRecord => "spinning-record",
            Self::Minimal => "minimal",
        }
    }

    pub const fn display_name(self) -> &'static str {
        match self {
            Self::AppleMusicRefine => "Apple Music Refine",
            Self::BetterYtm => "Better-YTM",
            Self::Clarity => "Clarity",
            Self::YtmRs => "ytm-rs",
            Self::Spicy => "Spicy",
            Self::Fluent => "Fluent",
            Self::SpinningRecord => "Spinning Record",
            Self::Minimal => "Minimal",
        }
    }

    pub const fn blurb(self) -> &'static str {
        match self {
            Self::AppleMusicRefine => "Viên thuốc nổi 60px có bóng, bài hát ở giữa, Đang phát gọn với tiêu đề không viền.",
            Self::BetterYtm => "Thanh nổi 90px bo nhẹ, bìa trái 60px, tiến trình ngắn đặt giữa.",
            Self::Clarity => "Kính tối sâu sắc, nhấn xanh Spotify, đĩa than nhỏ xoay cạnh bìa.",
            Self::YtmRs => "Màu nhấn theo bìa nhạc, thanh phát kính mờ mặc định.",
            Self::Spicy => "Kính mờ 84px, nền bìa bão hòa, Đang phát tiêu đề lớn ở giữa.",
            Self::Fluent => "Lấy màu hệ thống Windows, chỉ báo thanh bên dạng vạch.",
            Self::SpinningRecord => "Đĩa than xoay tròn liên tục khi phát trong Đang phát.",
            Self::Minimal => "Nút phát viền mảnh, thanh dưới trong suốt thanh thoát.",
        }
    }

    pub const fn spec(self) -> ClassicPreset {
        match self {
            Self::AppleMusicRefine => ClassicPreset {
                id: Self::AppleMusicRefine,
                accent: AccentMode::Cover,
                solid_dark: Color32::BLACK,
                player_bar_floating: true,
                bar_height: 60.0,
                bar_radius: 50,
                bar_max_px: Some(1200.0),
                bar_margin: [14.0, 20.0],
                bar_shadow: Some([10.0, 40.0, 0.50]),
                bar_color: Some(Color32::from_rgb(0x1E, 0x1E, 0x1E)),
                bar_alpha: 0.85,
                bar_alpha_np: Some(0.85),
                menu_color: Some(Color32::from_rgb(0x0A, 0x0A, 0x0A)),
                bar_layout: BarLayout::SongMiddle,
                progress_placement: ProgressPlacement::BottomEdge,
                progress_px: 3.0,
                progress_inset: 60.0,
                progress_color: Some(Color32::WHITE),
                play_button: PlayButtonStyle::Bare,
                sidebar: SidebarStyle::Glass,
                nav_radius: 6,
                cover_radius: 20,
                page_bg: PageBg::Static,
                bg_saturation: 1.6,
                page_saturation: Some(0.5),
                page_cover_alpha: 0.14,
                page_drift_glows: false,
                page_dim: 0.55,
                np_dim: 0.60,
                under_top: true,
                page_top_inset: 72.0,
                search_capsule: Some([0.88, 27.0]),
                search_capsule_px: 1400.0,
                search_max_px: 720.0,
                search_alpha: Some(0.0),
                search_border_alpha: 0.0,
                search_radius: 100,
                title_px: 25.0,
                artist_alpha: Some(0.75),
                all_bold: true,
                row_look: RowLook {
                    height: 56.0,
                    radius: 10,
                    hover_alpha: 0.06,
                    current_alpha: 0.06,
                    current_bar_px: 0.0,
                    accent_playing_title: true,
                    hover_border_alpha: 0.0,
                },
                queue_look: QueueLook {
                    thumb_radius: 5,
                    ..QueueLook::BASE
                },
                crossfade_secs: 1.0,
                font: UiFontFamily::Inter,
                ..ClassicPreset::base(Self::AppleMusicRefine)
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
                bar_alpha_np: Some(0.25),
                bar_np_no_edge: true,
                menu_color: Some(Color32::from_rgb(0x10, 0x10, 0x10)),
                page_bg: PageBg::Solid,
                title_align: TitleAlign::Center,
                bar_layout: BarLayout::SongLeft,
                progress_placement: ProgressPlacement::AboveTransport,
                progress_px: 5.0,
                progress_color: Some(Color32::WHITE),
                inline_progress_frac: 0.20,
                sidebar: SidebarStyle::Solid,
                nav_style: NavStyle::Inverse,
                nav_radius: 6,
                cover_radius: 6,
                thumb_radius: 6,
                row_radius: 6,
                cover_controls: true,
                cover_buttons: [42.0, 0.5, 1.2],
                cover_play_bare: true,
                row_look: RowLook {
                    height: 64.0,
                    radius: 6,
                    hover_alpha: 0.08,
                    current_alpha: 0.09,
                    current_bar_px: 4.0,
                    accent_playing_title: false,
                    hover_border_alpha: 0.0,
                },
                queue_look: QueueLook {
                    radius: 6,
                    thumb_radius: 6,
                    side_pad: 12.0,
                    surface_alpha: 0.86,
                },
                crossfade_secs: 0.85,
                font: UiFontFamily::Inter,
                ..ClassicPreset::base(Self::BetterYtm)
            },
            Self::Clarity => ClassicPreset {
                id: Self::Clarity,
                accent: AccentMode::Fixed(Color32::from_rgb(0x1D, 0xB9, 0x54)),
                solid_dark: Color32::from_rgb(0x0C, 0x0A, 0x0E),
                player_bar_floating: true,
                bar_height: 92.0,
                bar_radius: 20,
                bar_margin: [16.0, 5.0],
                bar_shadow: Some([12.0, 40.0, 0.45]),
                page_bg: PageBg::Same,
                bg_saturation: 1.4,
                page_dim: 0.76,
                np_dim: 0.64,
                bar_color: Some(Color32::from_rgb(0x0E, 0x0E, 0x12)),
                bar_alpha: 0.86,
                menu_color: Some(Color32::from_rgb(0x0E, 0x0E, 0x12)),
                bar_layout: BarLayout::Standard,
                progress_placement: ProgressPlacement::BottomEdge,
                progress_px: 4.0,
                progress_color: Some(Color32::WHITE),
                play_button: PlayButtonStyle::Bare,
                disc_secs: Some(10.0),
                sidebar: SidebarStyle::Glass,
                cover_radius: 20,
                crossfade_secs: 0.95,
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
                title_px: 28.0,
                artist_px: 17.0,
                crossfade_secs: 0.95,
                font: UiFontFamily::Inter,
                ..ClassicPreset::base(Self::YtmRs)
            },
            Self::Spicy => ClassicPreset {
                id: Self::Spicy,
                accent: AccentMode::Fixed(Color32::WHITE),
                solid_dark: Color32::from_rgb(0x0C, 0x0A, 0x0E),
                bar_height: 84.0,
                bar_alpha: 0.35,
                bar_border: true,
                top_bar_band: Some([0.35, 64.0]),
                cover_controls: true,
                cover_progress: true,
                cover_buttons: [46.0, 0.0, 1.1],
                cover_play_px: 90.0,
                cover_play_bare: true,
                progress_color: Some(Color32::WHITE),
                sidebar: SidebarStyle::Glass,
                sidebar_alpha: Some(0.35),
                bg_saturation: 2.6,
                page_dim: 0.65,
                np_dim: 0.65,
                title_align: TitleAlign::Center,
                title_px: 33.0,
                title_bold: true,
                artist_px: 23.0,
                card_radius: 10,
                cover_radius: 12,
                queue_look: QueueLook {
                    radius: 12,
                    thumb_radius: 7,
                    ..QueueLook::BASE
                },
                crossfade_secs: 1.1,
                font: UiFontFamily::Inter,
                ..ClassicPreset::base(Self::Spicy)
            },
            Self::Fluent => ClassicPreset {
                id: Self::Fluent,
                accent: AccentMode::System,
                solid_dark: Color32::from_rgb(0x20, 0x20, 0x20),
                solid_light: Color32::from_rgb(0xF3, 0xF3, 0xF3),
                menu_color: Some(Color32::from_rgb(0x2C, 0x2C, 0x2C)),
                page_bg: PageBg::Solid,
                title_px: 28.0,
                artist_px: 14.0,
                bar_height: 80.0,
                bar_border: true,
                sidebar: SidebarStyle::Transparent,
                nav_style: NavStyle::LeftBar,
                nav_radius: 4,
                accent_controls_default: true,
                card_radius: 8,
                chip_radius: 4,
                thumb_radius: 4,
                cover_radius: 8,
                row_radius: 4,
                row_look: RowLook {
                    height: 56.0,
                    radius: 4,
                    hover_alpha: 0.06,
                    current_alpha: 0.06,
                    current_bar_px: 3.0,
                    accent_playing_title: false,
                    hover_border_alpha: 0.0,
                },
                crossfade_secs: 0.85,
                font: UiFontFamily::Inter,
                ..ClassicPreset::base(Self::Fluent)
            },
            Self::SpinningRecord => ClassicPreset {
                id: Self::SpinningRecord,
                accent: AccentMode::Cover,
                solid_dark: Color32::from_rgb(0x0C, 0x0A, 0x0E),
                bar_height: 86.0,
                sidebar: SidebarStyle::Glass,
                cover_shape: CoverShape::SpinningRecord,
                cover_brightness: 0.72,
                show_title: false,
                progress_color: Some(Color32::from_rgb(0xC4, 0xC4, 0xC4)),
                crossfade_secs: 1.0,
                font: UiFontFamily::Inter,
                ..ClassicPreset::base(Self::SpinningRecord)
            },
            Self::Minimal => ClassicPreset {
                id: Self::Minimal,
                accent: AccentMode::Fixed(Color32::WHITE),
                solid_dark: Color32::from_rgb(0x0C, 0x0A, 0x0E),
                menu_color: Some(Color32::from_rgb(0x21, 0x21, 0x21)),
                page_bg: PageBg::Solid,
                bar_height: 78.0,
                play_button: PlayButtonStyle::Ghost,
                chip_style: ChipStyle::Ghost,
                progress_color: Some(Color32::WHITE),
                progress_thumb: false,
                progress_alpha: 0.60,
                bar_alpha: 0.0,
                sidebar: SidebarStyle::Transparent,
                search_radius: 20,
                search_border_alpha: 0.12,
                row_radius: 14,
                row_look: RowLook {
                    height: 56.0,
                    radius: 14,
                    hover_alpha: 0.08,
                    current_alpha: 0.07,
                    current_bar_px: 0.0,
                    accent_playing_title: false,
                    hover_border_alpha: 0.08,
                },
                crossfade_secs: 0.9,
                font: UiFontFamily::PlusJakartaSans,
                ..ClassicPreset::base(Self::Minimal)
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

/// Main-page backdrop policy (`ytm-rs` `page_bg`): `Same`/`Static` paint the blurred cover, `Solid` a flat surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PageBg {
    #[default]
    Same,
    Static,
    Solid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TitleAlign {
    #[default]
    Left,
    Center,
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
pub enum NavStyle {
    #[default]
    Pill,
    Inverse,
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
    pub bar_alpha_np: Option<f32>,
    pub menu_color: Option<Color32>,
    pub bar_layout: BarLayout,
    pub bar_border: bool,
    pub player_bar_floating: bool,
    pub bar_max_px: Option<f32>,
    pub bar_margin: [f32; 2],
    pub bar_shadow: Option<[f32; 3]>,
    pub bar_np_no_edge: bool,
    pub sidebar_alpha: Option<f32>,
    pub page_bg: PageBg,
    pub bg_saturation: f32,
    pub page_saturation: Option<f32>,
    pub page_cover_alpha: f32,
    pub page_drift_glows: bool,
    pub page_dim: f32,
    pub np_dim: f32,
    pub under_top: bool,
    pub page_top_inset: f32,
    pub top_bar_band: Option<[f32; 2]>,
    pub search_capsule: Option<[f32; 2]>,
    pub search_capsule_px: f32,
    pub search_max_px: f32,
    pub search_alpha: Option<f32>,
    pub cover_controls: bool,
    pub cover_progress: bool,
    pub cover_buttons: [f32; 3],
    pub cover_play_px: f32,
    pub cover_play_bare: bool,
    pub cover_hover_dim: f32,
    pub crossfade_secs: f32,
    pub show_title: bool,
    pub title_align: TitleAlign,
    pub title_px: f32,
    pub title_bold: bool,
    pub all_bold: bool,
    pub artist_px: f32,
    pub artist_alpha: Option<f32>,
    pub progress_placement: ProgressPlacement,
    pub progress_px: f32,
    pub progress_inset: f32,
    pub inline_progress_frac: f32,
    pub progress_color: Option<Color32>,
    pub progress_thumb: bool,
    pub progress_alpha: f32,
    pub play_button: PlayButtonStyle,
    pub sidebar: SidebarStyle,
    pub nav_style: NavStyle,
    pub nav_radius: u8,
    pub accent_controls_default: bool,
    pub cover_shape: CoverShape,
    pub cover_brightness: f32,
    pub disc_secs: Option<f32>,
    pub cover_radius: u8,
    pub card_radius: u8,
    pub thumb_radius: u8,
    pub chrome_radius: u8,
    pub search_radius: u8,
    pub search_border_alpha: f32,
    pub row_radius: u8,
    pub row_look: RowLook,
    pub queue_look: QueueLook,
    pub chip_style: ChipStyle,
    pub chip_radius: u8,
    pub chip_height: f32,
    pub scrollbar_width: f32,
    pub font: UiFontFamily,
}

impl ClassicPreset {
    pub const fn cover_on_pages(&self, flat_bg: bool) -> bool {
        !flat_bg && !matches!(self.page_bg, PageBg::Solid)
    }

    pub const fn resolved_page_saturation(&self) -> f32 {
        match self.page_saturation {
            Some(s) => s,
            None => self.bg_saturation,
        }
    }

    pub const fn preset_idle_accent(&self, sys_accent: Color32) -> Color32 {
        match self.accent {
            AccentMode::Cover => YTM_IDLE_ACCENT,
            AccentMode::Fixed(c) => c,
            AccentMode::System => sys_accent,
        }
    }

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
            bar_alpha_np: None,
            menu_color: None,
            bar_layout: BarLayout::Standard,
            bar_border: false,
            player_bar_floating: false,
            bar_max_px: None,
            bar_margin: [0.0, 0.0],
            bar_shadow: None,
            bar_np_no_edge: false,
            sidebar_alpha: None,
            page_bg: PageBg::Same,
            bg_saturation: 1.5,
            page_saturation: None,
            page_cover_alpha: 1.0,
            page_drift_glows: true,
            page_dim: 0.72,
            np_dim: 0.62,
            under_top: false,
            page_top_inset: 68.0,
            top_bar_band: None,
            search_capsule: None,
            search_capsule_px: 0.0,
            search_max_px: 520.0,
            search_alpha: None,
            cover_controls: false,
            cover_progress: false,
            cover_buttons: [42.0, 0.5, 1.2],
            cover_play_px: 84.0,
            cover_play_bare: false,
            cover_hover_dim: 0.42,
            crossfade_secs: 0.95,
            show_title: true,
            title_align: TitleAlign::Left,
            title_px: 26.0,
            title_bold: false,
            all_bold: false,
            artist_px: 16.0,
            artist_alpha: None,
            progress_placement: ProgressPlacement::TopEdge,
            progress_px: 3.0,
            progress_inset: 0.0,
            inline_progress_frac: 0.44,
            progress_color: None,
            progress_thumb: true,
            progress_alpha: 1.0,
            play_button: PlayButtonStyle::Filled,
            sidebar: SidebarStyle::Glass,
            nav_style: NavStyle::Pill,
            nav_radius: 10,
            accent_controls_default: false,
            cover_shape: CoverShape::Rounded,
            cover_brightness: 1.0,
            disc_secs: None,
            cover_radius: 12,
            card_radius: 8,
            thumb_radius: 5,
            chrome_radius: 12,
            search_radius: 21,
            search_border_alpha: 0.0,
            row_radius: 14,
            row_look: RowLook::BASE,
            queue_look: QueueLook::BASE,
            chip_style: ChipStyle::Filled,
            chip_radius: 16,
            chip_height: 32.0,
            scrollbar_width: 6.0,
            font: UiFontFamily::Inter,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppearanceConfig {
    pub theme_family: ThemeFamily,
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
    #[serde(default = "default_queue_drawer_width")]
    pub queue_drawer_width: f32,
}

impl Default for AppearanceConfig {
    fn default() -> Self {
        Self {
            theme_family: ThemeFamily::Classic,
            preset: PresetId::YtmRs,
            theme_mode: ThemeMode::Dark,
            accent_source: AccentSource::Preset,
            custom_accent: [0xFF, 0x30, 0x48],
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
            queue_drawer_width: QUEUE_DRAWER_DEFAULT_W,
        }
    }
}

impl AppearanceConfig {
    pub fn sanitize(&mut self) {
        // Wave 4B-4 only ships Classic; future families fall back safely until implemented.
        if !self.theme_family.is_available() {
            self.theme_family = ThemeFamily::Classic;
        }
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

        if !self.queue_drawer_width.is_finite() {
            self.queue_drawer_width = QUEUE_DRAWER_DEFAULT_W;
        }
        self.queue_drawer_width = self
            .queue_drawer_width
            .clamp(QUEUE_DRAWER_MIN_W, QUEUE_DRAWER_MAX_W);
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

/// Power guard for the Clarity mini vinyl disc: spins only while playing and the window is shown.
pub fn should_spin_disc(
    disc_secs: Option<f32>,
    is_playing: bool,
    has_track: bool,
    window_visible: bool,
    window_minimized: bool,
) -> bool {
    disc_secs.is_some() && is_playing && has_track && window_visible && !window_minimized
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
/// falling back safely to Fluent Sky `#60CDFF`.
pub fn read_windows_accent_color() -> Color32 {
    #[cfg(windows)]
    if let Some(argb) = read_hkcu_dword(r"Software\Microsoft\Windows\DWM", "ColorizationColor") {
        let r = ((argb >> 16) & 0xFF) as u8;
        let g = ((argb >> 8) & 0xFF) as u8;
        let b = (argb & 0xFF) as u8;
        return Color32::from_rgb(r, g, b);
    }
    FLUENT_FALLBACK_ACCENT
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
    fn classic_presets_are_exactly_eight_unique_and_match_ytm_rs_defaults() {
        assert_eq!(PresetId::ALL.len(), 8);
        let want = [
            "ytm-rs",
            "apple-music-refine",
            "better-ytm",
            "clarity",
            "spicy",
            "fluent",
            "spinning-record",
            "minimal",
        ];
        let got: Vec<&str> = PresetId::ALL.iter().map(|p| p.id_str()).collect();
        assert_eq!(got, want);
        let mut ids = HashSet::new();
        for id in PresetId::ALL {
            assert!(ids.insert(id.id_str()), "duplicate preset id {}", id.id_str());
            let lower = format!("{} {}", id.id_str(), id.display_name()).to_ascii_lowercase();
            assert!(!lower.contains("m3e") && !lower.contains("material"));
            let spec = id.spec();
            assert_eq!(spec.id, id);
            assert!(spec.nav_radius <= 10);
            assert!((0.8..=1.2).contains(&spec.crossfade_secs));
        }

        let legacy_orange = Color32::from_rgb(0xF2, 0x8B, 0x50);
        let legacy_brown = Color32::from_rgb(0x88, 0x6A, 0x58);
        assert_ne!(AppearanceConfig::default().custom_accent, [0xF2, 0x8B, 0x50]);
        for id in PresetId::ALL {
            let spec = id.spec();
            let idle = spec.preset_idle_accent(FLUENT_FALLBACK_ACCENT);
            assert_ne!(idle, legacy_orange);
            assert_ne!(idle, legacy_brown);
        }

        let amr = PresetId::AppleMusicRefine.spec();
        assert!(amr.player_bar_floating);
        assert!(amr.under_top);
        assert_eq!(amr.page_top_inset, 72.0);
        assert_eq!(amr.search_capsule, Some([0.88, 27.0]));
        assert_eq!(amr.search_capsule_px, 1400.0);
        assert_eq!(amr.search_max_px, 720.0);
        assert_eq!(amr.search_alpha, Some(0.0));
        assert_eq!(amr.search_border_alpha, 0.0);
        assert_eq!(amr.search_radius, 100);
        assert_eq!(amr.bar_height, 60.0);
        assert_eq!(amr.bar_layout, BarLayout::SongMiddle);
        assert_eq!(amr.progress_placement, ProgressPlacement::BottomEdge);
        assert!(amr.bar_alpha >= 0.85);
        assert_eq!(amr.progress_color, Some(Color32::WHITE));
        assert_eq!(amr.page_saturation, Some(0.5));
        assert!(amr.page_cover_alpha <= 0.14);
        assert!(!amr.page_drift_glows);
        assert!(amr.all_bold);
        assert!(amr.row_look.accent_playing_title);
        assert_eq!(amr.queue_look.thumb_radius, 5);
        assert_eq!(amr.preset_idle_accent(FLUENT_FALLBACK_ACCENT), YTM_IDLE_ACCENT);

        let bytm = PresetId::BetterYtm.spec();
        assert!(bytm.player_bar_floating);
        assert_eq!(bytm.bar_height, 90.0);
        assert_eq!(bytm.bar_margin, [16.0, 8.0]);
        assert_eq!(bytm.bar_layout, BarLayout::SongLeft);
        assert_eq!(bytm.progress_placement, ProgressPlacement::AboveTransport);
        assert_eq!(bytm.nav_style, NavStyle::Inverse);
        assert_eq!(bytm.bar_alpha, 0.94);
        assert_eq!(bytm.bar_alpha_np, Some(0.25));
        assert!(bytm.cover_controls);
        assert_eq!(bytm.cover_buttons, [42.0, 0.5, 1.2]);
        assert!(bytm.cover_play_bare);
        assert_eq!(bytm.row_look.height, 64.0);
        assert_eq!(bytm.row_look.current_bar_px, 4.0);
        assert_eq!(bytm.queue_look.side_pad, 12.0);
        assert_eq!(bytm.accent, AccentMode::Fixed(Color32::WHITE));

        let clarity = PresetId::Clarity.spec();
        assert!(clarity.player_bar_floating);
        assert_eq!(clarity.play_button, PlayButtonStyle::Bare);
        assert_eq!(clarity.bar_height, 92.0);
        assert_eq!(clarity.bar_margin, [16.0, 5.0]);
        assert_eq!(clarity.progress_color, Some(Color32::WHITE));
        assert_eq!(
            clarity.accent,
            AccentMode::Fixed(Color32::from_rgb(0x1D, 0xB9, 0x54))
        );
        assert_eq!(clarity.disc_secs, Some(10.0));

        let spicy = PresetId::Spicy.spec();
        assert!(spicy.bar_border);
        assert_eq!(spicy.top_bar_band, Some([0.35, 64.0]));
        assert!(spicy.cover_controls);
        assert!(spicy.cover_progress);
        assert_eq!(spicy.cover_buttons, [46.0, 0.0, 1.1]);
        assert_eq!(spicy.cover_play_px, 90.0);
        assert!(spicy.cover_play_bare);
        assert_eq!(spicy.bar_alpha, 0.35);
        assert_eq!(spicy.sidebar_alpha, Some(0.35));
        assert_eq!(spicy.page_dim, 0.65);
        assert_eq!(spicy.np_dim, 0.65);
        assert_eq!(spicy.queue_look.radius, 12);
        assert_eq!(spicy.queue_look.thumb_radius, 7);

        let fluent = PresetId::Fluent.spec();
        assert_eq!(fluent.nav_style, NavStyle::LeftBar);
        assert_eq!(fluent.row_look.current_bar_px, 3.0);
        assert_eq!(fluent.solid_dark, Color32::from_rgb(0x20, 0x20, 0x20));
        assert_eq!(fluent.solid_light, Color32::from_rgb(0xF3, 0xF3, 0xF3));

        let minimal = PresetId::Minimal.spec();
        assert_eq!(minimal.play_button, PlayButtonStyle::Ghost);
        assert_eq!(minimal.row_look.hover_border_alpha, 0.08);
    }

    #[test]
    fn removed_preset_ids_deserialize_via_aliases() {
        let parse = |s: &str| -> PresetId {
            serde_json::from_str::<AppearanceConfig>(&format!(r#"{{"preset":"{s}"}}"#))
                .expect("legacy preset")
                .preset
        };
        for s in ["appletify", "apple-music", "darky"] {
            assert_eq!(parse(s), PresetId::AppleMusicRefine, "{s}");
        }
        for s in ["classic", "lucid", "glassy-blur"] {
            assert_eq!(parse(s), PresetId::YtmRs);
        }
        assert_eq!(parse("modern-player"), PresetId::Clarity);
    }

    #[test]
    fn queue_drawer_width_clamps_and_persists_with_default() {
        let legacy: AppearanceConfig = serde_json::from_str("{}").expect("legacy json");
        assert_eq!(legacy.queue_drawer_width, 340.0);
        assert_eq!(legacy.theme_family, ThemeFamily::Classic);

        let mut cfg = AppearanceConfig {
            queue_drawer_width: 900.0,
            ..Default::default()
        };
        cfg.sanitize();
        assert_eq!(cfg.queue_drawer_width, 520.0);
        cfg.queue_drawer_width = 120.0;
        cfg.sanitize();
        assert_eq!(cfg.queue_drawer_width, 260.0);

        let dir = std::env::temp_dir().join("bong_queue_width_test");
        let path = dir.join("config.json");
        cfg.queue_drawer_width = 412.0;
        cfg.save(&path);
        let reloaded = AppearanceConfig::load(&path);
        assert_eq!(reloaded.queue_drawer_width, 412.0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bg_anim_and_disc_spin_power_guards_block_idle_and_hidden_states() {
        let active = BgAnimGuardInput {
            anim_bg: true,
            flat_bg: false,
            ambient_cover_sync: true,
            bg_speed: 1.0,
            is_playing: true,
            has_track: true,
            window_visible: true,
            window_minimized: false,
        };
        assert!(should_animate_bg(active));
        assert!(!should_animate_bg(BgAnimGuardInput { is_playing: false, ..active }));
        assert!(!should_animate_bg(BgAnimGuardInput { flat_bg: true, ..active }));
        assert!(!should_animate_bg(BgAnimGuardInput { window_visible: false, ..active }));
        assert!(!should_animate_bg(BgAnimGuardInput { window_minimized: true, ..active }));
        assert!(should_spin_disc(Some(10.0), true, true, true, false));
        assert!(!should_spin_disc(Some(10.0), false, true, true, false));
        assert!(!should_spin_disc(None, true, true, true, false));
    }

    #[test]
    fn appearance_config_deserializes_empty_and_partial_json_to_defaults() {
        let empty: AppearanceConfig = serde_json::from_str("{}").expect("empty");
        assert_eq!(empty.preset, PresetId::YtmRs);
        let partial: AppearanceConfig =
            serde_json::from_str(r#"{"ui_zoom": 9.0, "bg_speed": -3.0}"#).expect("partial");
        let mut s = partial;
        s.sanitize();
        assert_eq!(s.ui_zoom, 1.5);
        assert_eq!(s.bg_speed, 0.0);
    }
}
