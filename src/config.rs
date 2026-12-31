use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::audio::eq::{Gains, MAX_DB};

/// Global application display language (`Vi` default, `En`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AppLanguage {
    #[default]
    Vi,
    En,
}

/// Backward-compatible alias for code that previously referenced `ShelfTitleLanguage`.
pub type ShelfTitleLanguage = AppLanguage;

/// Localizes standard SoundCloud `/mixed-selections` shelf titles when `Vi` is active.
/// Unknown/custom titles stay intact; `En` returns the original SoundCloud title.
pub fn localize_soundcloud_shelf_title(title: &str, lang: AppLanguage) -> String {
    if lang == AppLanguage::En {
        return title.to_string();
    }
    let trimmed = title.trim();
    let lower = trimmed.to_ascii_lowercase();
    match lower.as_str() {
        "more of what you like" => return "Có thể bạn sẽ thích".to_string(),
        "recently played" => return "Nghe gần đây".to_string(),
        "albums for you" => return "Album dành cho bạn".to_string(),
        "discover with stations" => return "Khám phá qua Đài phát".to_string(),
        "made for you" => return "Dành riêng cho bạn".to_string(),
        "liked by" => return "Được yêu thích".to_string(),
        "play it back" => return "Nghe lại".to_string(),
        "trending by genre" => return "Thịnh hành theo thể loại".to_string(),
        "curated by soundcloud" => return "SoundCloud tuyển chọn".to_string(),
        "exclusive voice notes" => return "Ghi âm độc quyền".to_string(),
        "charts" => return "Bảng xếp hạng".to_string(),
        _ => {}
    }
    if lower.starts_with("mixed for ") {
        if let Some(rest) = trimmed.get("mixed for ".len()..).map(str::trim) {
            if !rest.is_empty() {
                return format!("Mix dành cho {rest}");
            }
        }
    }
    if lower.starts_with("liked by ") {
        if let Some(rest) = trimmed.get("liked by ".len()..).map(str::trim) {
            if !rest.is_empty() {
                return format!("Được thích bởi {rest}");
            }
        }
    }
    title.to_string()
}

/// Persisted audio DSP and Windows Taskbar ThumbBar preferences stored in `config.json`.
/// Uses `#[serde(default)]` for full backward compatibility with legacy configs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioDspConfig {
    pub eq_enabled: bool,
    pub eq_gains: Gains,
    pub eq_no_clip: bool,
    pub dynamic_loudness: bool,
    pub late_night: bool,
    pub peak_limiter: bool,
    pub taskbar_thumbbar: bool,
}

/// Action taken when closing the main window (`×` / `CloseRequested`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloseAction {
    #[default]
    MinimizeToTray,
    SwitchToMiniPlayer,
    Exit,
}

impl CloseAction {
    pub const ALL: [Self; 3] = [Self::MinimizeToTray, Self::SwitchToMiniPlayer, Self::Exit];
}

/// Persisted system tray and Mini Player preferences stored in `config.json`.
/// Supports backward-compatible deserialization from legacy `close_to_tray: bool`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct SystemConfig {
    pub close_action: CloseAction,
    pub mini_player_pos: Option<(i32, i32)>,
}

impl<'de> Deserialize<'de> for SystemConfig {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        struct RawSystemConfig {
            #[serde(default)]
            close_action: Option<CloseAction>,
            #[serde(default)]
            close_to_tray: Option<bool>,
            #[serde(default)]
            mini_player_pos: Option<(i32, i32)>,
        }

        let raw = RawSystemConfig::deserialize(deserializer)?;
        let close_action = match (raw.close_action, raw.close_to_tray) {
            (Some(action), _) => action,
            (None, Some(true)) => CloseAction::MinimizeToTray,
            (None, Some(false)) => CloseAction::Exit,
            (None, None) => CloseAction::default(),
        };
        Ok(Self {
            close_action,
            mini_player_pos: raw.mini_player_pos,
        })
    }
}

impl Default for AudioDspConfig {
    fn default() -> Self {
        Self {
            eq_enabled: false,
            eq_gains: [0.0; 10],
            eq_no_clip: true,
            dynamic_loudness: false,
            late_night: false,
            peak_limiter: true,
            taskbar_thumbbar: true,
        }
    }
}

impl AudioDspConfig {
    pub fn sanitize(&mut self) {
        for g in &mut self.eq_gains {
            if !g.is_finite() {
                *g = 0.0;
            } else {
                *g = g.clamp(-MAX_DB, MAX_DB);
            }
        }
    }
}

/// Top-level UI shell family (`Classic` default for backwards compatibility).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UiFamily {
    #[default]
    Classic,
    #[serde(alias = "m3e")]
    M3eExpressive,
}

impl UiFamily {
    pub const ALL: [Self; 2] = [Self::Classic, Self::M3eExpressive];

    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Classic => "Classic",
            Self::M3eExpressive => "M3E Expressive",
        }
    }
}

/// Default M3E dynamic seed RGB (`#B9D89C`, soft sage green).
pub const DEFAULT_M3E_SEED: [u8; 3] = [0xB9, 0xD8, 0x9C];
pub const DEFAULT_M3E_SEED_HEX: &str = "#B9D89C";
pub const M3E_SCRIM_MIN: f32 = 0.20;
pub const M3E_SCRIM_MAX: f32 = 0.85;
pub const M3E_SCRIM_DEFAULT: f32 = 0.55;
pub const M3E_GRID_COLS: u8 = 12;
pub const M3E_GRID_ROWS: u8 = 8;
pub const M3E_GRID_MAX_H: u8 = 12;
pub const DEFAULT_M3E_BENTO_PRESET: &str = "center_stage";
pub const M3E_CARD_RADIUS_DEFAULT: f32 = 28.0;
pub const M3E_CARD_RADIUS_MIN: f32 = 20.0;
pub const M3E_CARD_RADIUS_MAX: f32 = 32.0;

/// Material 3 Expressive dynamic color schemes (9 variants).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum M3eColorScheme {
    #[default]
    Expressive,
    Vibrant,
    TonalSpot,
    Fidelity,
    Content,
    Rainbow,
    FruitSalad,
    Neutral,
    Monochrome,
}

impl M3eColorScheme {
    pub const ALL: [Self; 9] = [
        Self::Expressive,
        Self::Vibrant,
        Self::TonalSpot,
        Self::Fidelity,
        Self::Content,
        Self::Rainbow,
        Self::FruitSalad,
        Self::Neutral,
        Self::Monochrome,
    ];
}

/// Material 3 contrast level for tonal separation and WCAG contrast floors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum M3eContrast {
    #[default]
    Standard,
    Medium,
    High,
}

impl M3eContrast {
    pub const ALL: [Self; 3] = [Self::Standard, Self::Medium, Self::High];
}

/// Dynamic palette seed source for the M3E shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum M3eSeedSource {
    #[default]
    AlbumArt,
    Preset,
    Wallpaper,
    Custom,
}

impl M3eSeedSource {
    pub const ALL: [Self; 4] = [Self::AlbumArt, Self::Preset, Self::Wallpaper, Self::Custom];
}

/// Curated Material 3 Expressive color presets (11 distinct palettes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum M3eColorPreset {
    #[default]
    Indigo,
    OceanBlue,
    Emerald,
    Coral,
    Sage,
    Teal,
    Rose,
    Terracotta,
    Honey,
    Lavender,
    Monochrome,
}

impl M3eColorPreset {
    pub const ALL: [Self; 11] = [
        Self::Indigo,
        Self::OceanBlue,
        Self::Emerald,
        Self::Coral,
        Self::Sage,
        Self::Teal,
        Self::Rose,
        Self::Terracotta,
        Self::Honey,
        Self::Lavender,
        Self::Monochrome,
    ];

    #[inline]
    pub const fn seed_rgb(self) -> [u8; 3] {
        match self {
            Self::Indigo => [0x7B, 0x68, 0xEE],
            Self::OceanBlue => [0x4A, 0x8C, 0xFF],
            Self::Emerald => [0x26, 0xB8, 0x8A],
            Self::Coral => [0xF2, 0x64, 0x70],
            Self::Sage => [0x8E, 0xB8, 0x42],
            Self::Teal => [0x00, 0xB4, 0xD8],
            Self::Rose => [0xE8, 0x45, 0xB5],
            Self::Terracotta => [0xE8, 0x6A, 0x2C],
            Self::Honey => [0xF5, 0xB7, 0x00],
            Self::Lavender => [0xB5, 0x5C, 0xF2],
            Self::Monochrome => [0x8E, 0x91, 0x99],
        }
    }

    #[inline]
    pub const fn hex(self) -> &'static str {
        match self {
            Self::Indigo => "#7B68EE",
            Self::OceanBlue => "#4A8CFF",
            Self::Emerald => "#26B88A",
            Self::Coral => "#F26470",
            Self::Sage => "#8EB842",
            Self::Teal => "#00B4D8",
            Self::Rose => "#E845B5",
            Self::Terracotta => "#E86A2C",
            Self::Honey => "#F5B700",
            Self::Lavender => "#B55CF2",
            Self::Monochrome => "#8E9199",
        }
    }
}

/// Motion physics preset for M3E transitions and spring animations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum M3eMotionPreset {
    #[default]
    Expressive,
    Standard,
    Fluid,
}

impl M3eMotionPreset {
    pub const ALL: [Self; 3] = [Self::Expressive, Self::Standard, Self::Fluid];
}

/// Curated Zero-Overlap M3E backdrop composition preset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum M3eBackdropPreset {
    #[default]
    Editorial,
    Tension,
    Gallery,
    #[serde(alias = "clean")]
    Minimal,
    Flow,
}

impl M3eBackdropPreset {
    pub const ALL: [Self; 5] = [
        Self::Editorial,
        Self::Tension,
        Self::Gallery,
        Self::Minimal,
        Self::Flow,
    ];
}

/// Curated Vietnamese-safe M3E font pairing presets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum M3eFontPairing {
    #[default]
    Rounded,
    Geometric,
    Editorial,
    Mono,
}

impl M3eFontPairing {
    pub const ALL: [Self; 4] = [Self::Rounded, Self::Geometric, Self::Editorial, Self::Mono];
}

/// Bento surface color assignment strategy for the 60-30-10 + adjacent graph solver.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum M3eBentoColorStrategy {
    #[default]
    Balanced,
    Expressive,
    CalmTonal,
}

impl M3eBentoColorStrategy {
    pub const ALL: [Self; 3] = [Self::Balanced, Self::Expressive, Self::CalmTonal];
}

/// Decorative rounded-clipped MaterialShape density inside Bento cards.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum M3eBlockDecorLevel {
    Off,
    Subtle,
    #[default]
    Expressive,
}

impl M3eBlockDecorLevel {
    pub const ALL: [Self; 3] = [Self::Off, Self::Subtle, Self::Expressive];
}

/// Persistent bottom player bar silhouette style.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum M3ePlayerBarStyle {
    #[default]
    ExpressiveDock,
    FloatingPill,
    CleanDocked,
    SculptedWave,
}

impl M3ePlayerBarStyle {
    pub const ALL: [Self; 4] = [
        Self::ExpressiveDock,
        Self::FloatingPill,
        Self::CleanDocked,
        Self::SculptedWave,
    ];
}

/// 3-mode background rendering strategy for Focus View & Mini Player surfaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PlayerSurfaceBgMode {
    AppBackdrop,
    AlbumArtTonal,
    #[default]
    Theme,
}

impl PlayerSurfaceBgMode {
    pub const ALL: [Self; 3] = [Self::AppBackdrop, Self::AlbumArtTonal, Self::Theme];

    pub const fn next(self) -> Self {
        match self {
            Self::Theme => Self::AppBackdrop,
            Self::AppBackdrop => Self::AlbumArtTonal,
            Self::AlbumArtTonal => Self::Theme,
        }
    }
}

/// App-wide block decor selection mode (`Default` semantic/canonical vs `Random` seeded shape+anchor).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BlockDecorMode {
    #[default]
    Default,
    Random,
}

impl BlockDecorMode {
    pub const ALL: [Self; 2] = [Self::Default, Self::Random];
}

/// Persisted clock font preference ready for wiring into `clock.rs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockFontPreference {
    #[default]
    Rounded,
    Condensed,
    Editorial,
    Geometric,
}

impl ClockFontPreference {
    pub const ALL: [Self; 4] = [
        Self::Rounded,
        Self::Condensed,
        Self::Editorial,
        Self::Geometric,
    ];
}

/// Grid placement of a single widget in the 12x8 M3E Bento layout.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct M3eWidgetPlacement {
    pub id: String,
    pub col: u8,
    pub row: u8,
    pub w: u8,
    pub h: u8,
    #[serde(default = "default_true")]
    pub visible: bool,
}

impl Default for M3eWidgetPlacement {
    fn default() -> Self {
        Self {
            id: String::new(),
            col: 0,
            row: 0,
            w: 1,
            h: 1,
            visible: true,
        }
    }
}

const fn default_m3e_card_radius() -> f32 {
    M3E_CARD_RADIUS_DEFAULT
}

const fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockStyle {
    #[default]
    Pixel2x2,
    TiltedPill,
    CondensedSplit,
    LeafCookie12,
    KineticWedge,
    OrbitalBead,
    ChronoEq,
    DualChamber,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HotkeyAction {
    JumpToVibe,
    JumpToHome,
    NextTab,
    PrevTab,
    JumpToTab1,
    JumpToTab2,
    JumpToTab3,
    JumpToTab4,
    FocusSearch,
    ToggleFocusView,
    ToggleFullscreen,
    ToggleMiniPlayer,
    TogglePause,
    SeekBackward,
    SeekForward,
    PreviousTrack,
    NextTrack,
    VolumeUp,
    VolumeDown,
    ToggleMute,
    ToggleM3eStudio,
    OpenFullSettings,
    ToggleQueue,
}

impl HotkeyAction {
    pub const ALL: [Self; 23] = [
        Self::JumpToVibe,
        Self::JumpToHome,
        Self::NextTab,
        Self::PrevTab,
        Self::JumpToTab1,
        Self::JumpToTab2,
        Self::JumpToTab3,
        Self::JumpToTab4,
        Self::FocusSearch,
        Self::ToggleFocusView,
        Self::ToggleFullscreen,
        Self::ToggleMiniPlayer,
        Self::TogglePause,
        Self::SeekBackward,
        Self::SeekForward,
        Self::PreviousTrack,
        Self::NextTrack,
        Self::VolumeUp,
        Self::VolumeDown,
        Self::ToggleMute,
        Self::ToggleM3eStudio,
        Self::OpenFullSettings,
        Self::ToggleQueue,
    ];

    pub fn default_binding(self) -> HotkeyBinding {
        match self {
            Self::JumpToVibe => HotkeyBinding::plain("V"),
            Self::JumpToHome => HotkeyBinding::plain("H"),
            Self::NextTab => HotkeyBinding::ctrl("Tab"),
            Self::PrevTab => HotkeyBinding::ctrl_shift("Tab"),
            Self::JumpToTab1 => HotkeyBinding::ctrl("Num1"),
            Self::JumpToTab2 => HotkeyBinding::ctrl("Num2"),
            Self::JumpToTab3 => HotkeyBinding::ctrl("Num3"),
            Self::JumpToTab4 => HotkeyBinding::ctrl("Num4"),
            Self::FocusSearch => HotkeyBinding::ctrl("K"),
            Self::ToggleFocusView => HotkeyBinding::plain("F"),
            Self::ToggleFullscreen => HotkeyBinding::plain("F11"),
            Self::ToggleMiniPlayer => HotkeyBinding::ctrl("M"),
            Self::TogglePause => HotkeyBinding::plain("Space"),
            Self::SeekBackward => HotkeyBinding::plain("ArrowLeft"),
            Self::SeekForward => HotkeyBinding::plain("ArrowRight"),
            Self::PreviousTrack => HotkeyBinding::ctrl("ArrowLeft"),
            Self::NextTrack => HotkeyBinding::ctrl("ArrowRight"),
            Self::VolumeUp => HotkeyBinding::plain("ArrowUp"),
            Self::VolumeDown => HotkeyBinding::plain("ArrowDown"),
            Self::ToggleMute => HotkeyBinding::plain("M"),
            Self::ToggleM3eStudio => HotkeyBinding::plain("E"),
            Self::OpenFullSettings => HotkeyBinding::ctrl("Backtick"),
            Self::ToggleQueue => HotkeyBinding::plain("Q"),
        }
    }
}

/// Customizable keyboard shortcut binding persisted in `config.json`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct HotkeyBinding {
    #[serde(default)]
    pub ctrl: bool,
    #[serde(default)]
    pub shift: bool,
    #[serde(default)]
    pub alt: bool,
    pub key: String,
}

impl HotkeyBinding {
    pub fn plain(key: impl Into<String>) -> Self {
        Self {
            ctrl: false,
            shift: false,
            alt: false,
            key: key.into(),
        }
    }

    pub fn ctrl(key: impl Into<String>) -> Self {
        Self {
            ctrl: true,
            shift: false,
            alt: false,
            key: key.into(),
        }
    }

    pub fn ctrl_shift(key: impl Into<String>) -> Self {
        Self {
            ctrl: true,
            shift: true,
            alt: false,
            key: key.into(),
        }
    }

    pub fn normalized_key(&self) -> String {
        self.key.trim().to_string()
    }
}

/// Persisted hotkey map with left-hand ergonomic defaults.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HotkeyConfig {
    pub bindings: BTreeMap<HotkeyAction, HotkeyBinding>,
}

impl Default for HotkeyConfig {
    fn default() -> Self {
        let mut bindings = BTreeMap::new();
        for action in HotkeyAction::ALL {
            bindings.insert(action, action.default_binding());
        }
        Self { bindings }
    }
}

impl HotkeyConfig {
    pub fn binding_for(&self, action: HotkeyAction) -> HotkeyBinding {
        self.bindings
            .get(&action)
            .cloned()
            .filter(|b| !b.key.trim().is_empty())
            .unwrap_or_else(|| action.default_binding())
    }

    pub fn sanitize(&mut self) {
        for action in HotkeyAction::ALL {
            let valid = self
                .bindings
                .get(&action)
                .is_some_and(|b| !b.key.trim().is_empty());
            if !valid {
                self.bindings.insert(action, action.default_binding());
            } else if let Some(b) = self.bindings.get_mut(&action) {
                b.key = b.normalized_key();
            }
        }
    }
}

/// Number of calendar-week columns in the Bento activity heatmap.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HeatmapRange {
    W4,
    W8,
    #[default]
    W16,
}

/// Persisted Material 3 Expressive shell preferences stored under `"m3e"` in `config.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct M3eConfig {
    pub color_scheme: M3eColorScheme,
    pub contrast: M3eContrast,
    pub seed_source: M3eSeedSource,
    #[serde(default)]
    pub color_preset: M3eColorPreset,
    pub custom_seed_hex: String,
    pub wallpaper_enabled: bool,
    pub wallpaper_path: Option<String>,
    pub wallpaper_scrim: f32,
    pub cached_wallpaper_seed: Option<[u8; 3]>,
    pub motion_preset: M3eMotionPreset,
    pub bento_preset: String,
    pub bento_widgets: Vec<M3eWidgetPlacement>,
    #[serde(default = "default_m3e_card_radius")]
    pub card_radius_px: f32,
    #[serde(default = "default_true")]
    pub show_recent_widget: bool,
    #[serde(default = "default_true")]
    pub show_queue_widget: bool,
    #[serde(default)]
    pub backdrop_preset: M3eBackdropPreset,
    #[serde(default)]
    pub backdrop_seed: u64,
    #[serde(default)]
    pub font_pairing: M3eFontPairing,
    #[serde(default)]
    pub guest_display_name: String,
    #[serde(default)]
    pub custom_note_text: String,
    #[serde(default)]
    pub show_heatmap_widget: bool,
    #[serde(default)]
    pub heatmap_range: HeatmapRange,
    #[serde(default)]
    pub show_stats_widget: bool,
    #[serde(default)]
    pub show_clock_widget: bool,
    #[serde(default)]
    pub clock_style: ClockStyle,
    #[serde(default)]
    pub show_note_widget: bool,
    #[serde(default)]
    pub bento_color_strategy: M3eBentoColorStrategy,
    #[serde(default)]
    pub block_decor_level: M3eBlockDecorLevel,
    #[serde(default)]
    pub player_bar_style: M3ePlayerBarStyle,
    #[serde(default)]
    pub focus_bg_mode: PlayerSurfaceBgMode,
    #[serde(default)]
    pub mini_player_bg_mode: PlayerSurfaceBgMode,
    #[serde(default)]
    pub block_decor_mode: BlockDecorMode,
    #[serde(default)]
    pub block_decor_seed: u64,
    #[serde(default)]
    pub sync_decor_random: bool,
    #[serde(default)]
    pub clock_font_preference: ClockFontPreference,
    #[serde(default)]
    pub hotkeys: HotkeyConfig,
}

impl Default for M3eConfig {
    fn default() -> Self {
        Self {
            color_scheme: M3eColorScheme::Expressive,
            contrast: M3eContrast::Standard,
            seed_source: M3eSeedSource::AlbumArt,
            color_preset: M3eColorPreset::Indigo,
            custom_seed_hex: DEFAULT_M3E_SEED_HEX.to_string(),
            wallpaper_enabled: false,
            wallpaper_path: None,
            wallpaper_scrim: M3E_SCRIM_DEFAULT,
            cached_wallpaper_seed: None,
            motion_preset: M3eMotionPreset::Expressive,
            bento_preset: DEFAULT_M3E_BENTO_PRESET.to_string(),
            bento_widgets: Vec::new(),
            card_radius_px: M3E_CARD_RADIUS_DEFAULT,
            show_recent_widget: true,
            show_queue_widget: true,
            backdrop_preset: M3eBackdropPreset::Editorial,
            backdrop_seed: 0,
            font_pairing: M3eFontPairing::Rounded,
            guest_display_name: String::new(),
            custom_note_text: String::new(),
            show_heatmap_widget: false,
            heatmap_range: HeatmapRange::default(),
            show_stats_widget: false,
            show_clock_widget: false,
            clock_style: ClockStyle::Pixel2x2,
            show_note_widget: false,
            bento_color_strategy: M3eBentoColorStrategy::Balanced,
            block_decor_level: M3eBlockDecorLevel::Expressive,
            player_bar_style: M3ePlayerBarStyle::ExpressiveDock,
            focus_bg_mode: PlayerSurfaceBgMode::Theme,
            mini_player_bg_mode: PlayerSurfaceBgMode::Theme,
            block_decor_mode: BlockDecorMode::Default,
            block_decor_seed: 0,
            sync_decor_random: false,
            clock_font_preference: ClockFontPreference::Rounded,
            hotkeys: HotkeyConfig::default(),
        }
    }
}

/// Parses a `#RRGGBB` or `RRGGBB` hex string into sRGB `[r, g, b]`.
pub fn parse_hex_rgb(input: &str) -> Option<[u8; 3]> {
    let trimmed = input.trim();
    let s = trimmed.strip_prefix('#').unwrap_or(trimmed);
    if s.len() != 6 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let r = u8::from_str_radix(&s[0..2], 16).ok()?;
    let g = u8::from_str_radix(&s[2..4], 16).ok()?;
    let b = u8::from_str_radix(&s[4..6], 16).ok()?;
    Some([r, g, b])
}

/// Formats an sRGB `[r, g, b]` triple as uppercase `#RRGGBB`.
pub fn format_hex_rgb(rgb: [u8; 3]) -> String {
    format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2])
}

/// Returns `true` when `raw` looks like a UNC, network, device, URI, or NUL-containing path.
pub fn is_unsafe_wallpaper_path(raw: &str) -> bool {
    let trimmed = raw.trim();
    trimmed.is_empty()
        || trimmed.contains('\0')
        || trimmed.starts_with(r"\\")
        || trimmed.starts_with("//")
        || trimmed.starts_with(r"\??\")
        || trimmed.contains("://")
}

/// Returns `true` if `path` has an allowed static wallpaper image extension (`png`, `jpg`, `jpeg`).
pub fn has_allowed_wallpaper_ext(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|ext| matches!(ext.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg"))
        .unwrap_or(false)
}

impl M3eConfig {
    /// Clamps numeric ranges, normalizes custom hex seed, clears unsafe wallpaper paths,
    /// and bounds Bento widget placements to the 12-column grid.
    pub fn sanitize(&mut self) {
        if !self.wallpaper_scrim.is_finite() {
            self.wallpaper_scrim = M3E_SCRIM_DEFAULT;
        }
        self.wallpaper_scrim = self.wallpaper_scrim.clamp(M3E_SCRIM_MIN, M3E_SCRIM_MAX);

        if !self.card_radius_px.is_finite() {
            self.card_radius_px = M3E_CARD_RADIUS_DEFAULT;
        }
        self.card_radius_px = self
            .card_radius_px
            .clamp(M3E_CARD_RADIUS_MIN, M3E_CARD_RADIUS_MAX);

        self.custom_seed_hex = parse_hex_rgb(&self.custom_seed_hex)
            .map(format_hex_rgb)
            .unwrap_or_else(|| DEFAULT_M3E_SEED_HEX.to_string());

        self.wallpaper_path = self.wallpaper_path.take().and_then(|raw| {
            let trimmed = raw.trim();
            if is_unsafe_wallpaper_path(trimmed) || !has_allowed_wallpaper_ext(Path::new(trimmed)) {
                None
            } else {
                Some(trimmed.to_string())
            }
        });

        if self.bento_preset.trim().is_empty() {
            self.bento_preset = DEFAULT_M3E_BENTO_PRESET.to_string();
        }
        self.hotkeys.sanitize();

        for widget in &mut self.bento_widgets {
            widget.col = widget.col.min(M3E_GRID_COLS - 1);
            let max_w = M3E_GRID_COLS - widget.col;
            widget.w = widget.w.clamp(1, max_w);
            widget.h = widget.h.clamp(1, M3E_GRID_MAX_H);
        }

        let cleaned_name: String = self
            .guest_display_name
            .chars()
            .filter(|c| !c.is_control())
            .collect();
        self.guest_display_name = cleaned_name
            .trim()
            .chars()
            .take(40)
            .collect::<String>()
            .trim_end()
            .to_string();

        self.custom_note_text = self
            .custom_note_text
            .chars()
            .filter(|c| !c.is_control() || *c == '\n')
            .take(280)
            .collect();
    }

    pub fn resolved_guest_display_name(&self, lang: AppLanguage) -> &str {
        let trimmed = self.guest_display_name.trim();
        if trimmed.is_empty() {
            match lang {
                AppLanguage::Vi => "Bạn",
                AppLanguage::En => "Friend",
            }
        } else {
            trimmed
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_json_missing_dsp_fields_loads_safe_defaults() {
        let cfg: AudioDspConfig = serde_json::from_str("{}").expect("empty json");
        assert!(!cfg.eq_enabled);
        assert_eq!(cfg.eq_gains, [0.0; 10]);
        assert!(cfg.eq_no_clip);
        assert!(!cfg.dynamic_loudness);
        assert!(!cfg.late_night);
        assert!(cfg.peak_limiter);
        assert!(cfg.taskbar_thumbbar);
    }

    #[test]
    fn partial_json_and_out_of_range_gains_sanitize_cleanly() {
        let raw = r#"{"eq_enabled": true, "dynamic_loudness": true, "eq_gains": [99.0, -50.0, 3.5, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 12.0]}"#;
        let mut cfg: AudioDspConfig = serde_json::from_str(raw).expect("partial json");
        cfg.eq_gains[3] = f32::NAN;
        cfg.eq_gains[4] = f32::INFINITY;
        cfg.sanitize();

        assert!(cfg.eq_enabled);
        assert!(cfg.dynamic_loudness);
        assert!(cfg.eq_no_clip);
        assert!(!cfg.late_night);
        assert!(cfg.peak_limiter);
        assert!(cfg.taskbar_thumbbar);
        assert_eq!(cfg.eq_gains[0], MAX_DB);
        assert_eq!(cfg.eq_gains[1], -MAX_DB);
        assert_eq!(cfg.eq_gains[2], 3.5);
        assert_eq!(cfg.eq_gains[3], 0.0);
        assert_eq!(cfg.eq_gains[4], 0.0);
        assert_eq!(cfg.eq_gains[9], MAX_DB);
    }

    #[test]
    fn shelf_title_localization_covers_vi_en_dynamic_prefixes_and_custom_titles() {
        assert_eq!(ShelfTitleLanguage::default(), ShelfTitleLanguage::Vi);

        let cases = [
            ("More of what you like", "Có thể bạn sẽ thích"),
            ("MORE OF WHAT YOU LIKE", "Có thể bạn sẽ thích"),
            ("Recently Played", "Nghe gần đây"),
            ("Albums for you", "Album dành cho bạn"),
            ("Discover with Stations", "Khám phá qua Đài phát"),
            ("Made for you", "Dành riêng cho bạn"),
            ("Mixed for Long", "Mix dành cho Long"),
            ("mixed for  Bông User ", "Mix dành cho Bông User"),
            ("Liked By", "Được yêu thích"),
            ("Liked by Lofi Girl", "Được thích bởi Lofi Girl"),
            ("Play it back", "Nghe lại"),
            ("Trending by genre", "Thịnh hành theo thể loại"),
            ("Curated by SoundCloud", "SoundCloud tuyển chọn"),
            ("Exclusive Voice Notes", "Ghi âm độc quyền"),
            ("Charts", "Bảng xếp hạng"),
            ("Custom Underground Picks", "Custom Underground Picks"),
        ];

        for (raw, expected_vi) in cases {
            assert_eq!(
                localize_soundcloud_shelf_title(raw, ShelfTitleLanguage::Vi),
                expected_vi,
                "Vi mismatch for {raw:?}"
            );
            assert_eq!(
                localize_soundcloud_shelf_title(raw, ShelfTitleLanguage::En),
                raw,
                "En must keep original title for {raw:?}"
            );
        }
    }

    #[test]
    fn system_config_defaults_and_migrates_legacy_close_to_tray() {
        let empty: SystemConfig = serde_json::from_str("{}").expect("empty json");
        assert_eq!(empty.close_action, CloseAction::MinimizeToTray);
        assert_eq!(empty.mini_player_pos, None);

        let legacy_true: SystemConfig =
            serde_json::from_str(r#"{"close_to_tray": true}"#).expect("legacy true");
        assert_eq!(legacy_true.close_action, CloseAction::MinimizeToTray);

        let legacy_false: SystemConfig =
            serde_json::from_str(r#"{"close_to_tray": false, "mini_player_pos": [100, 200]}"#)
                .expect("legacy false");
        assert_eq!(legacy_false.close_action, CloseAction::Exit);
        assert_eq!(legacy_false.mini_player_pos, Some((100, 200)));

        // Explicit close_action takes precedence over legacy close_to_tray if both are present.
        let both: SystemConfig =
            serde_json::from_str(r#"{"close_action": "switch_to_mini_player", "close_to_tray": false}"#)
                .expect("both fields");
        assert_eq!(both.close_action, CloseAction::SwitchToMiniPlayer);
    }

    #[test]
    fn system_config_serde_roundtrip_preserves_all_close_actions_and_mini_pos() {
        for action in CloseAction::ALL {
            let cfg = SystemConfig {
                close_action: action,
                mini_player_pos: Some((1480, 920)),
            };
            let raw = serde_json::to_string(&cfg).expect("serialize");
            assert!(!raw.contains("close_to_tray"));
            let parsed: SystemConfig = serde_json::from_str(&raw).expect("deserialize");
            assert_eq!(parsed, cfg);
        }
    }

    #[test]
    fn m3e_config_legacy_json_deserializes_with_defaults() {
        let cfg: M3eConfig = serde_json::from_str("{}").expect("empty m3e json");
        assert_eq!(cfg.color_scheme, M3eColorScheme::Expressive);
        assert_eq!(cfg.contrast, M3eContrast::Standard);
        assert_eq!(cfg.seed_source, M3eSeedSource::AlbumArt);
        assert_eq!(cfg.color_preset, M3eColorPreset::Indigo);
        assert_eq!(cfg.custom_seed_hex, "#B9D89C");
        assert!(!cfg.wallpaper_enabled);
        assert_eq!(cfg.wallpaper_path, None);
        assert_eq!(cfg.wallpaper_scrim, 0.55);
        assert_eq!(cfg.cached_wallpaper_seed, None);
        assert_eq!(cfg.motion_preset, M3eMotionPreset::Expressive);
        assert_eq!(cfg.bento_preset, "center_stage");
        assert!(cfg.bento_widgets.is_empty());
        assert_eq!(cfg.card_radius_px, 28.0);
        assert!(cfg.show_recent_widget);
        assert!(cfg.show_queue_widget);
        assert_eq!(cfg.backdrop_preset, M3eBackdropPreset::Editorial);
        assert_eq!(cfg.backdrop_seed, 0);
        assert_eq!(cfg.font_pairing, M3eFontPairing::Rounded);

        let wave1e_json = r#"{
            "color_scheme": "vibrant",
            "bento_widgets": [{"id": "hero_art", "col": 0, "row": 0, "w": 6, "h": 4}]
        }"#;
        let parsed_1e: M3eConfig = serde_json::from_str(wave1e_json).expect("wave1e json");
        assert_eq!(parsed_1e.color_scheme, M3eColorScheme::Vibrant);
        assert_eq!(parsed_1e.backdrop_preset, M3eBackdropPreset::Editorial);
        assert_eq!(parsed_1e.backdrop_seed, 0);
        assert_eq!(parsed_1e.font_pairing, M3eFontPairing::Rounded);
        assert!(parsed_1e.bento_widgets[0].visible);
    }

    #[test]
    fn m3e_config_legacy_json_with_zombie_fields_deserializes_cleanly() {
        let legacy_json = r#"{
            "album_shape": "clover_4",
            "swap_columns": true,
            "right_column_reversed": true,
            "backdrop_dash_mode": "exact-contour",
            "expressive_decor_type": false,
            "playbar_decor_shapes": false,
            "backdrop_preset": "editorial"
        }"#;
        let mut parsed: M3eConfig =
            serde_json::from_str(legacy_json).expect("legacy json with removed fields must load");
        parsed.sanitize();
        assert_eq!(parsed.backdrop_preset, M3eBackdropPreset::Editorial);
        assert_eq!(parsed.hotkeys.binding_for(HotkeyAction::ToggleM3eStudio), HotkeyBinding::plain("E"));
    }

    #[test]
    fn hotkey_config_defaults_and_roundtrip_persistence() {
        let cfg = HotkeyConfig::default();
        assert_eq!(cfg.bindings.len(), HotkeyAction::ALL.len());
        assert_eq!(cfg.binding_for(HotkeyAction::ToggleM3eStudio), HotkeyBinding::plain("E"));
        assert_eq!(cfg.binding_for(HotkeyAction::OpenFullSettings), HotkeyBinding::ctrl("Backtick"));
        assert_eq!(cfg.binding_for(HotkeyAction::JumpToVibe), HotkeyBinding::plain("V"));

        let mut custom = cfg;
        custom.bindings.insert(HotkeyAction::ToggleM3eStudio, HotkeyBinding::ctrl("S"));
        custom.bindings.insert(HotkeyAction::JumpToVibe, HotkeyBinding::plain("   "));
        let json = serde_json::to_string(&custom).expect("serialize hotkeys");
        let mut parsed: HotkeyConfig = serde_json::from_str(&json).expect("deserialize hotkeys");
        parsed.sanitize();
        assert_eq!(parsed.binding_for(HotkeyAction::ToggleM3eStudio), HotkeyBinding::ctrl("S"));
        assert_eq!(parsed.binding_for(HotkeyAction::JumpToVibe), HotkeyBinding::plain("V"));
        assert_eq!(parsed.binding_for(HotkeyAction::JumpToHome), HotkeyBinding::plain("H"));
        assert_eq!(parsed.binding_for(HotkeyAction::NextTab), HotkeyBinding::ctrl("Tab"));
        assert_eq!(parsed.binding_for(HotkeyAction::PrevTab), HotkeyBinding::ctrl_shift("Tab"));
        assert_eq!(parsed.binding_for(HotkeyAction::JumpToTab1), HotkeyBinding::ctrl("Num1"));
        assert_eq!(parsed.binding_for(HotkeyAction::JumpToTab2), HotkeyBinding::ctrl("Num2"));
        assert_eq!(parsed.binding_for(HotkeyAction::JumpToTab3), HotkeyBinding::ctrl("Num3"));
        assert_eq!(parsed.binding_for(HotkeyAction::JumpToTab4), HotkeyBinding::ctrl("Num4"));

        // Legacy partial hotkey JSON must load cleanly and backfill all new defaults.
        let legacy_hk = r#"{"bindings":{"jump_to_vibe":{"key":"V"}}}"#;
        let mut legacy_parsed: HotkeyConfig =
            serde_json::from_str(legacy_hk).expect("legacy hotkeys must deserialize");
        legacy_parsed.sanitize();
        assert_eq!(legacy_parsed.bindings.len(), HotkeyAction::ALL.len());
        assert_eq!(legacy_parsed.binding_for(HotkeyAction::NextTab), HotkeyBinding::ctrl("Tab"));
    }

    #[test]
    fn m3e_config_sanitize_clamps_scrim_hex_unc_paths_and_bento_grid() {
        let mut cfg = M3eConfig {
            wallpaper_scrim: 2.5,
            custom_seed_hex: "not-a-hex".to_string(),
            wallpaper_path: Some(r"\\server\share\wall.png".to_string()),
            bento_preset: String::new(),
            bento_widgets: vec![
                M3eWidgetPlacement {
                    id: "hero".to_string(),
                    col: 20,
                    row: 1,
                    w: 0,
                    h: 50,
                    visible: true,
                },
                M3eWidgetPlacement {
                    id: "queue".to_string(),
                    col: 8,
                    row: 2,
                    w: 9,
                    h: 0,
                    visible: true,
                },
            ],
            ..M3eConfig::default()
        };
        cfg.sanitize();

        assert_eq!(cfg.wallpaper_scrim, M3E_SCRIM_MAX);
        assert_eq!(cfg.custom_seed_hex, DEFAULT_M3E_SEED_HEX);
        assert_eq!(cfg.wallpaper_path, None);
        assert_eq!(cfg.bento_preset, DEFAULT_M3E_BENTO_PRESET);
        assert_eq!(cfg.bento_widgets[0].col, 11);
        assert_eq!(cfg.bento_widgets[0].w, 1);
        assert_eq!(cfg.bento_widgets[0].h, 12);
        assert_eq!(cfg.bento_widgets[1].col, 8);
        assert_eq!(cfg.bento_widgets[1].w, 4);
        assert_eq!(cfg.bento_widgets[1].h, 1);

        // Lower bound, NaN scrim, lowercase hex normalization, and forward-slash UNC rejection.
        cfg.wallpaper_scrim = f32::NAN;
        cfg.custom_seed_hex = " a1b2c3 ".to_string();
        cfg.wallpaper_path = Some("//nas/share/bg.jpg".to_string());
        cfg.sanitize();
        assert_eq!(cfg.wallpaper_scrim, M3E_SCRIM_DEFAULT);
        assert_eq!(cfg.custom_seed_hex, "#A1B2C3");
        assert_eq!(cfg.wallpaper_path, None);

        cfg.wallpaper_scrim = 0.01;
        cfg.wallpaper_path = Some(r"C:\Wallpapers\forest.PNG".to_string());
        cfg.card_radius_px = 999.0;
        cfg.sanitize();
        assert_eq!(cfg.wallpaper_scrim, M3E_SCRIM_MIN);
        assert_eq!(cfg.card_radius_px, M3E_CARD_RADIUS_MAX);
        assert_eq!(
            cfg.wallpaper_path.as_deref(),
            Some(r"C:\Wallpapers\forest.PNG")
        );

        cfg.card_radius_px = f32::NAN;
        cfg.sanitize();
        assert_eq!(cfg.card_radius_px, M3E_CARD_RADIUS_DEFAULT);
        cfg.card_radius_px = 4.0;
        cfg.sanitize();
        assert_eq!(cfg.card_radius_px, M3E_CARD_RADIUS_MIN);
    }

    #[test]
    fn m3e_card_radius_tokens_migrate_legacy_18_and_36() {
        let mut cfg = M3eConfig {
            card_radius_px: 36.0,
            ..M3eConfig::default()
        };
        cfg.sanitize();
        assert_eq!(cfg.card_radius_px, 32.0);

        cfg.card_radius_px = 18.0;
        cfg.sanitize();
        assert_eq!(cfg.card_radius_px, 20.0);

        cfg.card_radius_px = 28.0;
        cfg.sanitize();
        assert_eq!(cfg.card_radius_px, 28.0);

        cfg.card_radius_px = f32::NAN;
        cfg.sanitize();
        assert_eq!(cfg.card_radius_px, 28.0);
    }

    #[test]
    fn m3e_config_serde_roundtrip_preserves_all_fields() {
        let cfg = M3eConfig {
            color_scheme: M3eColorScheme::FruitSalad,
            contrast: M3eContrast::High,
            seed_source: M3eSeedSource::Custom,
            color_preset: M3eColorPreset::Terracotta,
            custom_seed_hex: "#42A5F5".to_string(),
            wallpaper_enabled: true,
            wallpaper_path: Some(r"C:\Media\bg.jpg".to_string()),
            wallpaper_scrim: 0.68,
            cached_wallpaper_seed: Some([12, 180, 240]),
            motion_preset: M3eMotionPreset::Fluid,
            bento_preset: "editorial_split".to_string(),
            bento_widgets: vec![M3eWidgetPlacement {
                id: "now_playing".to_string(),
                col: 0,
                row: 0,
                w: 6,
                h: 4,
                visible: false,
            }],
            card_radius_px: 32.0,
            show_recent_widget: false,
            show_queue_widget: true,
            backdrop_preset: M3eBackdropPreset::Tension,
            backdrop_seed: 42,
            font_pairing: M3eFontPairing::Editorial,
            guest_display_name: "Linh".to_string(),
            custom_note_text: "Focus session\nLo-fi".to_string(),
            show_heatmap_widget: true,
            heatmap_range: HeatmapRange::W8,
            show_stats_widget: true,
            show_clock_widget: false,
            clock_style: ClockStyle::KineticWedge,
            show_note_widget: true,
            bento_color_strategy: M3eBentoColorStrategy::Expressive,
            block_decor_level: M3eBlockDecorLevel::Subtle,
            player_bar_style: M3ePlayerBarStyle::FloatingPill,
            focus_bg_mode: PlayerSurfaceBgMode::AlbumArtTonal,
            mini_player_bg_mode: PlayerSurfaceBgMode::AppBackdrop,
            block_decor_mode: BlockDecorMode::Random,
            block_decor_seed: 1337,
            sync_decor_random: true,
            clock_font_preference: ClockFontPreference::Editorial,
            hotkeys: HotkeyConfig::default(),
        };
        let json = serde_json::to_string(&cfg).expect("serialize m3e");
        assert!(json.contains("\"fruit-salad\""));
        assert!(json.contains("\"high\""));
        assert!(json.contains("\"custom\""));
        assert!(json.contains("\"fluid\""));

        let mut parsed: M3eConfig = serde_json::from_str(&json).expect("deserialize m3e");
        parsed.sanitize();
        assert_eq!(parsed, cfg);
    }

    #[test]
    fn m3e_color_presets_roundtrip_and_match_hex_rgb() {
        for preset in M3eColorPreset::ALL {
            assert_eq!(parse_hex_rgb(preset.hex()), Some(preset.seed_rgb()));
            assert_eq!(format_hex_rgb(preset.seed_rgb()), preset.hex());
            let json = serde_json::to_string(&preset).expect("serialize preset");
            let back: M3eColorPreset = serde_json::from_str(&json).expect("deserialize preset");
            assert_eq!(back, preset);
        }

        // Legacy JSON missing color_preset defaults cleanly to Indigo.
        let legacy: M3eConfig = serde_json::from_str(r#"{"seed_source":"preset"}"#).expect("legacy");
        assert_eq!(legacy.seed_source, M3eSeedSource::Preset);
        assert_eq!(legacy.color_preset, M3eColorPreset::Indigo);
        assert_eq!(legacy.card_radius_px, 28.0);
        assert!(legacy.show_recent_widget);
        assert!(legacy.show_queue_widget);
    }

    #[test]
    fn hex_rgb_helpers_reject_signs_and_invalid_lengths() {
        assert_eq!(parse_hex_rgb("#B9D89C"), Some([0xB9, 0xD8, 0x9C]));
        assert_eq!(parse_hex_rgb("00ff10"), Some([0x00, 0xFF, 0x10]));
        assert_eq!(parse_hex_rgb("#+12233"), None);
        assert_eq!(parse_hex_rgb("#123"), None);
        assert_eq!(parse_hex_rgb("ZZZZZZ"), None);
        assert_eq!(format_hex_rgb([0x09, 0xAB, 0xCD]), "#09ABCD");
    }

    #[test]
    fn ui_family_defaults_to_classic_and_roundtrips() {
        #[derive(Deserialize)]
        struct Wrap {
            #[serde(default)]
            ui_family: UiFamily,
        }
        let legacy: Wrap = serde_json::from_str("{}").expect("empty wrap");
        assert_eq!(legacy.ui_family, UiFamily::Classic);

        let alias: Wrap = serde_json::from_str(r#"{"ui_family":"m3e"}"#).expect("m3e alias");
        assert_eq!(alias.ui_family, UiFamily::M3eExpressive);

        let classic_json = serde_json::to_string(&UiFamily::Classic).expect("ser classic");
        assert_eq!(classic_json, "\"classic\"");
        assert_eq!(
            serde_json::from_str::<UiFamily>(&classic_json).expect("de classic"),
            UiFamily::Classic
        );

        let m3e_json = serde_json::to_string(&UiFamily::M3eExpressive).expect("ser m3e");
        assert_eq!(m3e_json, "\"m3e-expressive\"");
        assert_eq!(
            serde_json::from_str::<UiFamily>(&m3e_json).expect("de m3e"),
            UiFamily::M3eExpressive
        );
    }

    #[test]
    fn has_allowed_wallpaper_ext_accepts_only_png_and_jpg() {
        assert!(has_allowed_wallpaper_ext(Path::new("wall.png")));
        assert!(has_allowed_wallpaper_ext(Path::new("wall.PNG")));
        assert!(has_allowed_wallpaper_ext(Path::new("wall.jpg")));
        assert!(has_allowed_wallpaper_ext(Path::new("wall.JPEG")));
        assert!(!has_allowed_wallpaper_ext(Path::new("wall.webp")));
        assert!(!has_allowed_wallpaper_ext(Path::new("wall.WEBP")));
        assert!(!has_allowed_wallpaper_ext(Path::new("wall.gif")));
        assert!(!has_allowed_wallpaper_ext(Path::new("wall")));
    }

    #[test]
    fn m3e_config_personalization_defaults_sanitize_and_guest_name_resolution() {
        let legacy: M3eConfig = serde_json::from_str("{}").expect("legacy json");
        assert!(legacy.guest_display_name.is_empty());
        assert!(legacy.custom_note_text.is_empty());
        assert!(!legacy.show_heatmap_widget);
        assert!(!legacy.show_stats_widget);
        assert!(!legacy.show_clock_widget);
        assert!(!legacy.show_note_widget);
        assert_eq!(legacy.resolved_guest_display_name(AppLanguage::Vi), "Bạn");
        assert_eq!(legacy.resolved_guest_display_name(AppLanguage::En), "Friend");

        let mut cfg = M3eConfig {
            guest_display_name: format!("  \x07{}\n ", "a".repeat(60)),
            custom_note_text: format!("Line1\nLine2\r\t\x00{}", "b".repeat(300)),
            ..M3eConfig::default()
        };
        cfg.sanitize();

        assert_eq!(cfg.guest_display_name.chars().count(), 40);
        assert!(!cfg.guest_display_name.chars().any(|c| c.is_control()));
        assert_eq!(cfg.custom_note_text.chars().count(), 280);
        assert!(cfg.custom_note_text.starts_with("Line1\nLine2"));
        assert!(!cfg
            .custom_note_text
            .chars()
            .any(|c| c.is_control() && c != '\n'));

        cfg.guest_display_name = "  Minh Anh  ".to_string();
        assert_eq!(cfg.resolved_guest_display_name(AppLanguage::Vi), "Minh Anh");
        assert_eq!(cfg.resolved_guest_display_name(AppLanguage::En), "Minh Anh");
    }

    #[test]
    fn m3e_v4_expression_enums_default_and_roundtrip() {
        let legacy: M3eConfig = serde_json::from_str("{}").expect("legacy json");
        assert_eq!(legacy.bento_color_strategy, M3eBentoColorStrategy::Balanced);
        assert_eq!(legacy.block_decor_level, M3eBlockDecorLevel::Expressive);
        assert_eq!(legacy.player_bar_style, M3ePlayerBarStyle::ExpressiveDock);

        let cfg = M3eConfig {
            bento_color_strategy: M3eBentoColorStrategy::CalmTonal,
            block_decor_level: M3eBlockDecorLevel::Subtle,
            player_bar_style: M3ePlayerBarStyle::FloatingPill,
            ..M3eConfig::default()
        };
        let json = serde_json::to_string(&cfg).expect("serialize");
        let parsed: M3eConfig = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(parsed.bento_color_strategy, M3eBentoColorStrategy::CalmTonal);
        assert_eq!(parsed.block_decor_level, M3eBlockDecorLevel::Subtle);
        assert_eq!(parsed.player_bar_style, M3ePlayerBarStyle::FloatingPill);

        // Legacy `"backdrop_preset": "clean"` migrates cleanly to `Minimal`, and
        // `"flow"` + `"sculpted-wave"` round-trip accurately.
        let legacy_clean: M3eConfig =
            serde_json::from_str(r#"{"backdrop_preset":"clean"}"#).expect("legacy clean");
        assert_eq!(legacy_clean.backdrop_preset, M3eBackdropPreset::Minimal);

        let v42 = M3eConfig {
            backdrop_preset: M3eBackdropPreset::Flow,
            player_bar_style: M3ePlayerBarStyle::SculptedWave,
            ..M3eConfig::default()
        };
        let v42_json = serde_json::to_string(&v42).expect("serialize v42");
        assert!(v42_json.contains("\"flow\""));
        assert!(v42_json.contains("\"sculpted-wave\""));
        let v42_parsed: M3eConfig = serde_json::from_str(&v42_json).expect("deserialize v42");
        assert_eq!(v42_parsed.backdrop_preset, M3eBackdropPreset::Flow);
        assert_eq!(v42_parsed.player_bar_style, M3ePlayerBarStyle::SculptedWave);
    }

    #[test]
    fn wave_ui2c3_config_enums_default_roundtrip_and_cycle() {
        let legacy: M3eConfig = serde_json::from_str("{}").expect("empty json");
        assert_eq!(legacy.focus_bg_mode, PlayerSurfaceBgMode::Theme);
        assert_eq!(legacy.mini_player_bg_mode, PlayerSurfaceBgMode::Theme);
        assert_eq!(legacy.block_decor_mode, BlockDecorMode::Default);
        assert_eq!(legacy.block_decor_seed, 0);
        assert!(!legacy.sync_decor_random);
        assert_eq!(legacy.clock_font_preference, ClockFontPreference::Rounded);

        let partial: M3eConfig = serde_json::from_str(
            r#"{"color_scheme":"vibrant","backdrop_seed":7}"#,
        )
        .expect("partial wave ui-2 json");
        assert_eq!(partial.focus_bg_mode, PlayerSurfaceBgMode::Theme);
        assert_eq!(partial.mini_player_bg_mode, PlayerSurfaceBgMode::Theme);
        assert_eq!(partial.block_decor_mode, BlockDecorMode::Default);
        assert_eq!(partial.block_decor_seed, 0);
        assert_eq!(partial.clock_font_preference, ClockFontPreference::Rounded);

        assert_eq!(PlayerSurfaceBgMode::Theme.next(), PlayerSurfaceBgMode::AppBackdrop);
        assert_eq!(PlayerSurfaceBgMode::AppBackdrop.next(), PlayerSurfaceBgMode::AlbumArtTonal);
        assert_eq!(PlayerSurfaceBgMode::AlbumArtTonal.next(), PlayerSurfaceBgMode::Theme);

        for mode in PlayerSurfaceBgMode::ALL {
            let json = serde_json::to_string(&mode).expect("ser bg mode");
            let back: PlayerSurfaceBgMode = serde_json::from_str(&json).expect("de bg mode");
            assert_eq!(back, mode);
        }
        for mode in BlockDecorMode::ALL {
            let json = serde_json::to_string(&mode).expect("ser decor mode");
            let back: BlockDecorMode = serde_json::from_str(&json).expect("de decor mode");
            assert_eq!(back, mode);
        }
        for pref in ClockFontPreference::ALL {
            let json = serde_json::to_string(&pref).expect("ser clock font");
            let back: ClockFontPreference = serde_json::from_str(&json).expect("de clock font");
            assert_eq!(back, pref);
        }
        assert_eq!(
            serde_json::to_string(&PlayerSurfaceBgMode::AlbumArtTonal).unwrap(),
            "\"album-art-tonal\""
        );
        assert_eq!(
            serde_json::to_string(&PlayerSurfaceBgMode::AppBackdrop).unwrap(),
            "\"app-backdrop\""
        );
    }
}
