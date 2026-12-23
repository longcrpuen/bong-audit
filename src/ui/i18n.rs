//! Lightweight app-wide Vietnamese (default) / English localization helpers.

pub use bong::config::{
    AppLanguage, CloseAction, M3eBackdropDashMode, M3eBackdropPreset, M3eColorPreset,
    M3eColorScheme, M3eContrast, M3eFontPairing, M3eMotionPreset, M3ePlayerBarStyle,
    M3eSeedSource, UiFamily, localize_soundcloud_shelf_title,
};

use bong::models::{ChartKind, ExploreGenre};

use crate::ui::classic::preset::PresetId;
use crate::ui::state::{ArtistSubTab, NavDestination, SearchTab, SettingsTab};

/// Returns `vi` when `AppLanguage::Vi` is active, otherwise `en`.
#[inline]
pub fn tr<'a>(lang: AppLanguage, vi: &'a str, en: &'a str) -> &'a str {
    match lang {
        AppLanguage::Vi => vi,
        AppLanguage::En => en,
    }
}

pub fn nav_label(lang: AppLanguage, dest: NavDestination) -> &'static str {
    match dest {
        NavDestination::Home => tr(lang, "Trang chủ", "Home"),
        NavDestination::Explore => tr(lang, "Khám phá", "Explore"),
        NavDestination::Feed => tr(lang, "Bảng tin", "Feed"),
        NavDestination::Search => tr(lang, "Tìm kiếm", "Search"),
        NavDestination::Library => tr(lang, "Thư viện", "Library"),
        NavDestination::Settings => tr(lang, "Cài đặt", "Settings"),
        NavDestination::Artist => tr(lang, "Nghệ sĩ", "Artist"),
    }
}

pub fn settings_tab_label(lang: AppLanguage, tab: SettingsTab) -> &'static str {
    match tab {
        SettingsTab::Appearance => tr(lang, "Giao diện", "Appearance"),
        SettingsTab::Audio => tr(lang, "Âm thanh", "Audio"),
        SettingsTab::Equalizer => "Equalizer",
        SettingsTab::System => tr(lang, "Hệ thống", "System"),
    }
}

pub fn close_action_label(lang: AppLanguage, action: CloseAction) -> &'static str {
    match action {
        CloseAction::MinimizeToTray => tr(lang, "Thu về khay", "Minimize to tray"),
        CloseAction::SwitchToMiniPlayer => "Mini Player",
        CloseAction::Exit => tr(lang, "Thoát hẳn", "Exit app"),
    }
}

pub fn search_tab_label(lang: AppLanguage, tab: SearchTab) -> &'static str {
    match tab {
        SearchTab::All => tr(lang, "Tất cả", "All"),
        SearchTab::Tracks => tr(lang, "Bài hát", "Tracks"),
        SearchTab::Playlists => tr(lang, "Playlist & Album", "Playlists & Albums"),
        SearchTab::Artists => tr(lang, "Nghệ sĩ", "Artists"),
    }
}

pub fn artist_subtab_label(lang: AppLanguage, tab: ArtistSubTab) -> &'static str {
    match tab {
        ArtistSubTab::TopTracks => tr(lang, "Nổi bật", "Popular"),
        ArtistSubTab::LatestTracks => tr(lang, "Mới nhất", "Latest"),
        ArtistSubTab::Playlists => tr(lang, "Playlist & Album", "Playlists & Albums"),
        ArtistSubTab::Reposts => "Reposts",
    }
}

pub fn chart_kind_label(lang: AppLanguage, kind: ChartKind) -> &'static str {
    match kind {
        ChartKind::Top => tr(lang, "Bảng xếp hạng", "Top Charts"),
        ChartKind::Trending => tr(lang, "Mới & Hot", "New & Hot"),
    }
}

pub fn explore_genre_label(lang: AppLanguage, genre: &ExploreGenre) -> &'static str {
    if genre.id == "all-music" {
        tr(lang, "Tất cả", "All")
    } else {
        genre.label
    }
}

pub fn preset_blurb(lang: AppLanguage, preset: PresetId) -> &'static str {
    match preset {
        PresetId::AppleMusicRefine => tr(
            lang,
            "Viên thuốc nổi 60px có bóng, bài hát ở giữa, Đang phát gọn với tiêu đề không viền.",
            "60px floating pill with shadow, centered song info, compact Now Playing.",
        ),
        PresetId::BetterYtm => tr(
            lang,
            "Thanh nổi 90px bo nhẹ, bìa trái 60px, tiến trình ngắn đặt giữa.",
            "90px softly rounded floating bar, 60px left cover, centered slim progress.",
        ),
        PresetId::Spicy => tr(
            lang,
            "Kính mờ 84px, nền bìa bão hòa, Đang phát tiêu đề lớn ở giữa.",
            "84px frosted glass, rich cover backdrop, large centered Now Playing title.",
        ),
        PresetId::Clarity => tr(
            lang,
            "Kính tối sâu sắc, nhấn xanh Spotify, đĩa than nhỏ xoay cạnh bìa.",
            "Deep dark glass, Spotify green accent, spinning mini vinyl beside cover.",
        ),
        PresetId::Fluent => tr(
            lang,
            "Lấy màu hệ thống Windows, chỉ báo thanh bên dạng vạch.",
            "Follows Windows system accent with left-bar sidebar indicator.",
        ),
    }
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn m3e_scheme_label(lang: AppLanguage, scheme: M3eColorScheme) -> &'static str {
    match scheme {
        M3eColorScheme::Expressive => tr(lang, "Biểu cảm", "Expressive"),
        M3eColorScheme::Vibrant => tr(lang, "Rực rỡ", "Vibrant"),
        M3eColorScheme::TonalSpot => tr(lang, "Sắc độ cân bằng", "Tonal Spot"),
        M3eColorScheme::Fidelity => tr(lang, "Trung thực", "Fidelity"),
        M3eColorScheme::Content => tr(lang, "Hài hòa nội dung", "Content"),
        M3eColorScheme::Rainbow => tr(lang, "Cầu vồng", "Rainbow"),
        M3eColorScheme::FruitSalad => tr(lang, "Đa sắc", "Fruit Salad"),
        M3eColorScheme::Neutral => tr(lang, "Trung tính", "Neutral"),
        M3eColorScheme::Monochrome => tr(lang, "Đơn sắc", "Monochrome"),
    }
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn m3e_contrast_label(lang: AppLanguage, contrast: M3eContrast) -> &'static str {
    match contrast {
        M3eContrast::Standard => tr(lang, "Tiêu chuẩn", "Standard"),
        M3eContrast::Medium => tr(lang, "Trung bình", "Medium"),
        M3eContrast::High => tr(lang, "Cao", "High"),
    }
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn m3e_seed_source_label(lang: AppLanguage, source: M3eSeedSource) -> &'static str {
    match source {
        M3eSeedSource::AlbumArt => tr(lang, "Bìa nhạc", "Album Art"),
        M3eSeedSource::Preset => tr(lang, "Bộ màu sẵn", "Preset"),
        M3eSeedSource::Wallpaper => tr(lang, "Ảnh nền", "Wallpaper"),
        M3eSeedSource::Custom => tr(lang, "Màu tùy chọn", "Custom Color"),
    }
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn m3e_color_preset_label(lang: AppLanguage, preset: M3eColorPreset) -> &'static str {
    match preset {
        M3eColorPreset::Indigo => tr(lang, "Chàm", "Indigo"),
        M3eColorPreset::OceanBlue => tr(lang, "Xanh dương", "Ocean Blue"),
        M3eColorPreset::Emerald => tr(lang, "Ngọc lục bảo", "Emerald"),
        M3eColorPreset::Coral => tr(lang, "San hô", "Coral"),
        M3eColorPreset::Sage => tr(lang, "Xanh xô thơm", "Sage"),
        M3eColorPreset::Teal => tr(lang, "Xanh ngọc", "Teal"),
        M3eColorPreset::Rose => tr(lang, "Hồng phấn", "Rose"),
        M3eColorPreset::Terracotta => tr(lang, "Đất nung", "Terracotta"),
        M3eColorPreset::Honey => tr(lang, "Mật ong", "Honey"),
        M3eColorPreset::Lavender => tr(lang, "Oải hương", "Lavender"),
        M3eColorPreset::Monochrome => tr(lang, "Đơn sắc", "Monochrome"),
    }
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn m3e_motion_preset_label(_lang: AppLanguage, preset: M3eMotionPreset) -> &'static str {
    match preset {
        M3eMotionPreset::Expressive => "Expressive",
        M3eMotionPreset::Standard => "Standard",
        M3eMotionPreset::Fluid => "Fluid",
    }
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn m3e_ui_family_label(_lang: AppLanguage, family: UiFamily) -> &'static str {
    family.display_name()
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn m3e_backdrop_preset_label(lang: AppLanguage, preset: M3eBackdropPreset) -> &'static str {
    match preset {
        M3eBackdropPreset::Editorial => "Editorial",
        M3eBackdropPreset::Tension => "Tension",
        M3eBackdropPreset::Gallery => "Gallery",
        M3eBackdropPreset::Minimal => "Minimal",
        M3eBackdropPreset::Flow => tr(lang, "Sóng lượn", "Flow"),
    }
}

pub fn m3e_player_bar_style_label(lang: AppLanguage, style: M3ePlayerBarStyle) -> &'static str {
    match style {
        M3ePlayerBarStyle::ExpressiveDock => tr(lang, "Dock bo góc", "Expressive Dock"),
        M3ePlayerBarStyle::FloatingPill => tr(lang, "Viên thuốc nổi", "Floating Pill"),
        M3ePlayerBarStyle::CleanDocked => tr(lang, "Phẳng gọn", "Clean Docked"),
        M3ePlayerBarStyle::SculptedWave => tr(lang, "Sóng uốn", "Sculpted Wave"),
    }
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn m3e_backdrop_dash_mode_label(lang: AppLanguage, mode: M3eBackdropDashMode) -> &'static str {
    match mode {
        M3eBackdropDashMode::OuterHalo => tr(lang, "Vòng ngoài 1.07×", "Outer Halo 1.07×"),
        M3eBackdropDashMode::ExactContour => tr(lang, "Viền sát 1.0×", "Exact Contour 1.0×"),
    }
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn m3e_font_pairing_label(_lang: AppLanguage, pairing: M3eFontPairing) -> &'static str {
    match pairing {
        M3eFontPairing::Rounded => "Rounded",
        M3eFontPairing::Geometric => "Geometric",
        M3eFontPairing::Editorial => "Editorial",
        M3eFontPairing::Mono => "Mono",
    }
}

/// Localization keys for M3E wallpaper, color, motion, and Bento layout controls.
#[cfg_attr(not(test), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum M3eTextKey {
    UiFamily,
    DarkMode,
    LightMode,
    ColorScheme,
    ColorPresets,
    Contrast,
    SeedSource,
    CustomColor,
    MotionPreset,
    AlbumShape,
    Wallpaper,
    ChooseWallpaper,
    ClearWallpaper,
    BackgroundScrim,
    WallpaperNone,
    WallpaperLoading,
    WallpaperFormatHint,
    WallpaperErrInvalidPath,
    WallpaperErrUnsupportedFormat,
    WallpaperErrTooLarge,
    WallpaperErrLoadFailed,
    BentoPreset,
    EditLayout,
    Done,
    ResetLayout,
    BentoCenterStage,
    BentoEditorialSplit,
    BentoMinimalZen,
    BentoStudio,
    M3eSettings,
    WidgetCatalog,
    WidgetHeroArt,
    WidgetPlayerControls,
    WidgetUpNext,
    WidgetQuickPicks,
    WidgetAudioStats,
    AllWidgetsVisible,
    EmptyQueue,
    NoTracksYet,
    NoTrackPlaying,
    CodecStream,
    EqPreset,
    Crossfade,
    OfflineBadge,
    OnlineBadge,
    ExpandNav,
    CollapseNav,
    NowPlaying,
    EditAndPin,
    RecentAndRecommended,
    HoverToMorph,
    LikedTab,
    OpenMorphDisc,
    PlayShuffleNow,
    PlayAll,
    ExpressivePalette,
    LightModeSwitch,
    CanvasWidgets,
    WidgetRecentMorph,
    WidgetUpNextQueue,
    ToggleEditPinFrame,
    CardCornerRadius,
    WidgetMorphDisc,
    WidgetPlayer,
    TopResult,
    BackdropComposition,
    DashedStrokeMode,
    ShuffleSeed,
    FontPairing,
    GlobalSearchHint,
    ExitFullscreen,
    Fullscreen,
    FocusView,
    CollapseFocus,
    QueueDrawer,
    ClearQueue,
    AutoplaySimilar,
    Repeat,
    AutoDj,
    DropToRemove,
    RemovedFromQueue,
    GuestDisplayName,
    GuestNamePlaceholder,
    CustomNote,
    CustomNotePlaceholder,
    WidgetHeatmap,
    WidgetListeningStats,
    WidgetClock,
    WidgetNote,
    StatToday,
    StatLast7Days,
    StatStreak,
    StatTotalTracks,
    HomeSingles,
    GoodMorning,
    GoodAfternoon,
    GoodEvening,
    GoodNight,
    Personalization,
}

#[cfg_attr(not(test), allow(dead_code))]
impl M3eTextKey {
    pub const ALL: [Self; 99] = [
        Self::UiFamily,
        Self::DarkMode,
        Self::LightMode,
        Self::ColorScheme,
        Self::ColorPresets,
        Self::Contrast,
        Self::SeedSource,
        Self::CustomColor,
        Self::MotionPreset,
        Self::AlbumShape,
        Self::Wallpaper,
        Self::ChooseWallpaper,
        Self::ClearWallpaper,
        Self::BackgroundScrim,
        Self::WallpaperNone,
        Self::WallpaperLoading,
        Self::WallpaperFormatHint,
        Self::WallpaperErrInvalidPath,
        Self::WallpaperErrUnsupportedFormat,
        Self::WallpaperErrTooLarge,
        Self::WallpaperErrLoadFailed,
        Self::BentoPreset,
        Self::EditLayout,
        Self::Done,
        Self::ResetLayout,
        Self::BentoCenterStage,
        Self::BentoEditorialSplit,
        Self::BentoMinimalZen,
        Self::BentoStudio,
        Self::M3eSettings,
        Self::WidgetCatalog,
        Self::WidgetHeroArt,
        Self::WidgetPlayerControls,
        Self::WidgetUpNext,
        Self::WidgetQuickPicks,
        Self::WidgetAudioStats,
        Self::AllWidgetsVisible,
        Self::EmptyQueue,
        Self::NoTracksYet,
        Self::NoTrackPlaying,
        Self::CodecStream,
        Self::EqPreset,
        Self::Crossfade,
        Self::OfflineBadge,
        Self::OnlineBadge,
        Self::ExpandNav,
        Self::CollapseNav,
        Self::NowPlaying,
        Self::EditAndPin,
        Self::RecentAndRecommended,
        Self::HoverToMorph,
        Self::LikedTab,
        Self::OpenMorphDisc,
        Self::PlayShuffleNow,
        Self::PlayAll,
        Self::ExpressivePalette,
        Self::LightModeSwitch,
        Self::CanvasWidgets,
        Self::WidgetRecentMorph,
        Self::WidgetUpNextQueue,
        Self::ToggleEditPinFrame,
        Self::CardCornerRadius,
        Self::WidgetMorphDisc,
        Self::WidgetPlayer,
        Self::TopResult,
        Self::BackdropComposition,
        Self::DashedStrokeMode,
        Self::ShuffleSeed,
        Self::FontPairing,
        Self::GlobalSearchHint,
        Self::ExitFullscreen,
        Self::Fullscreen,
        Self::FocusView,
        Self::CollapseFocus,
        Self::QueueDrawer,
        Self::ClearQueue,
        Self::AutoplaySimilar,
        Self::Repeat,
        Self::AutoDj,
        Self::DropToRemove,
        Self::RemovedFromQueue,
        Self::GuestDisplayName,
        Self::GuestNamePlaceholder,
        Self::CustomNote,
        Self::CustomNotePlaceholder,
        Self::WidgetHeatmap,
        Self::WidgetListeningStats,
        Self::WidgetClock,
        Self::WidgetNote,
        Self::StatToday,
        Self::StatLast7Days,
        Self::StatStreak,
        Self::StatTotalTracks,
        Self::HomeSingles,
        Self::GoodMorning,
        Self::GoodAfternoon,
        Self::GoodEvening,
        Self::GoodNight,
        Self::Personalization,
    ];
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn m3e_text(lang: AppLanguage, key: M3eTextKey) -> &'static str {
    match key {
        M3eTextKey::UiFamily => tr(lang, "Hệ giao diện", "UI Family"),
        M3eTextKey::DarkMode => tr(lang, "Tối", "Dark"),
        M3eTextKey::LightMode => tr(lang, "Sáng", "Light"),
        M3eTextKey::ColorScheme => tr(lang, "Bảng màu", "Color scheme"),
        M3eTextKey::ColorPresets => tr(lang, "Bộ màu chọn sẵn", "Color presets"),
        M3eTextKey::Contrast => tr(lang, "Độ tương phản", "Contrast"),
        M3eTextKey::SeedSource => tr(lang, "Nguồn màu chủ đạo", "Color source"),
        M3eTextKey::CustomColor => tr(lang, "Màu tùy chọn", "Custom color"),
        M3eTextKey::MotionPreset => tr(lang, "Chuyển động", "Motion"),
        M3eTextKey::AlbumShape => tr(lang, "Hình dáng bìa nhạc", "Album art shape"),
        M3eTextKey::Wallpaper => tr(lang, "Ảnh nền", "Wallpaper"),
        M3eTextKey::ChooseWallpaper => tr(lang, "Chọn ảnh nền", "Choose wallpaper"),
        M3eTextKey::ClearWallpaper => tr(lang, "Xóa ảnh nền", "Clear wallpaper"),
        M3eTextKey::BackgroundScrim => tr(lang, "Độ phủ tối nền", "Background scrim"),
        M3eTextKey::WallpaperNone => tr(lang, "Chưa chọn ảnh nền", "No wallpaper selected"),
        M3eTextKey::WallpaperLoading => tr(lang, "Đang tải ảnh nền...", "Loading wallpaper..."),
        M3eTextKey::WallpaperFormatHint => {
            tr(lang, "Chỉ hỗ trợ PNG / JPG (tối đa 25 MB)", "PNG / JPG only (max 25 MB)")
        }
        M3eTextKey::WallpaperErrInvalidPath => tr(
            lang,
            "Đường dẫn ảnh nền không hợp lệ",
            "Invalid wallpaper path",
        ),
        M3eTextKey::WallpaperErrUnsupportedFormat => tr(
            lang,
            "Định dạng ảnh nền không được hỗ trợ",
            "Unsupported wallpaper format",
        ),
        M3eTextKey::WallpaperErrTooLarge => tr(
            lang,
            "Ảnh nền vượt quá giới hạn 25 MB",
            "Wallpaper exceeds the 25 MB limit",
        ),
        M3eTextKey::WallpaperErrLoadFailed => tr(
            lang,
            "Không thể tải ảnh nền",
            "Failed to load wallpaper",
        ),
        M3eTextKey::BentoPreset => tr(lang, "Bố cục Bento", "Bento layout"),
        M3eTextKey::EditLayout => tr(lang, "Sửa bố cục", "Edit Layout"),
        M3eTextKey::Done => tr(lang, "Xong", "Done"),
        M3eTextKey::ResetLayout => tr(lang, "Đặt lại bố cục", "Reset layout"),
        M3eTextKey::BentoCenterStage => "Center Stage",
        M3eTextKey::BentoEditorialSplit => "Editorial Split",
        M3eTextKey::BentoMinimalZen => "Minimal Zen",
        M3eTextKey::BentoStudio => "Bento Studio",
        M3eTextKey::M3eSettings => "M3E Studio",
        M3eTextKey::WidgetCatalog => tr(lang, "Thêm thẻ", "Add widgets"),
        M3eTextKey::WidgetHeroArt => tr(lang, "Bìa nhạc", "Album Art"),
        M3eTextKey::WidgetPlayerControls => tr(lang, "Điều khiển phát", "Player Controls"),
        M3eTextKey::WidgetUpNext => tr(lang, "Tiếp theo", "Up Next"),
        M3eTextKey::WidgetQuickPicks => tr(lang, "Gợi ý nhanh", "Quick Picks"),
        M3eTextKey::WidgetAudioStats => tr(lang, "Thông số âm thanh", "Audio Telemetry"),
        M3eTextKey::AllWidgetsVisible => tr(lang, "Tất cả thẻ đang hiển thị", "All widgets are visible"),
        M3eTextKey::EmptyQueue => tr(lang, "Hàng đợi trống", "Queue is empty"),
        M3eTextKey::NoTracksYet => tr(lang, "Chưa có bài hát nào", "No tracks available yet"),
        M3eTextKey::NoTrackPlaying => tr(lang, "Chưa phát bài nào", "Nothing playing"),
        M3eTextKey::CodecStream => tr(lang, "Luồng phát", "Stream"),
        M3eTextKey::EqPreset => "EQ",
        M3eTextKey::Crossfade => tr(lang, "Chuyển bài", "Crossfade"),
        M3eTextKey::OfflineBadge => tr(lang, "Ngoại tuyến", "Offline"),
        M3eTextKey::OnlineBadge => tr(lang, "Trực tuyến", "Online"),
        M3eTextKey::ExpandNav => tr(lang, "Mở rộng menu", "Expand rail"),
        M3eTextKey::CollapseNav => tr(lang, "Thu gọn menu", "Collapse rail"),
        M3eTextKey::NowPlaying => "Vibe",
        M3eTextKey::EditAndPin => tr(lang, "Sửa & Ghim", "Edit & Pin"),
        M3eTextKey::RecentAndRecommended => tr(lang, "Gần đây & Gợi ý", "Recent & Recommended"),
        M3eTextKey::HoverToMorph => tr(lang, "Rê chuột để Morph", "Hover to Morph"),
        M3eTextKey::LikedTab => tr(lang, "Đã thích", "Liked"),
        M3eTextKey::OpenMorphDisc => tr(lang, "Mở Đĩa Morph", "Open Morph Disc"),
        M3eTextKey::PlayShuffleNow => tr(lang, "Phát trộn ngay", "Shuffle Play"),
        M3eTextKey::PlayAll => tr(lang, "Phát tất cả", "Play All"),
        M3eTextKey::ExpressivePalette => tr(lang, "Bảng màu Expressive", "Expressive Palette"),
        M3eTextKey::LightModeSwitch => tr(lang, "Chế độ sáng (Light)", "Light Mode"),
        M3eTextKey::CanvasWidgets => tr(lang, "Widget trên Canvas (Ghim / Ẩn)", "Canvas Widgets (Pin / Hide)"),
        M3eTextKey::WidgetRecentMorph => tr(lang, "Gần đây & Gợi ý (Morph)", "Recent & Recommended (Morph)"),
        M3eTextKey::WidgetUpNextQueue => tr(lang, "Hàng đợi Tiếp theo", "Up Next Queue"),
        M3eTextKey::ToggleEditPinFrame => tr(lang, "Bật khung Sửa & Ghim", "Enable Edit & Pin Mode"),
        M3eTextKey::CardCornerRadius => tr(lang, "Bo góc thẻ (Corner Radius)", "Card Corner Radius"),
        M3eTextKey::WidgetMorphDisc => tr(lang, "Đĩa Morph", "Morph Disc"),
        M3eTextKey::WidgetPlayer => tr(lang, "Trình phát", "Player"),
        M3eTextKey::TopResult => tr(lang, "Kết quả hàng đầu", "Top Result"),
        M3eTextKey::BackdropComposition => tr(lang, "Bố cục nền M3E", "Backdrop Composition"),
        M3eTextKey::DashedStrokeMode => tr(lang, "Kiểu nét đứt", "Dashed Stroke"),
        M3eTextKey::ShuffleSeed => tr(lang, "Đổi bố cục", "Shuffle Seed"),
        M3eTextKey::FontPairing => tr(lang, "Phối chữ", "Font Pairing"),
        M3eTextKey::GlobalSearchHint => tr(lang, "Tìm nhanh...", "Search..."),
        M3eTextKey::ExitFullscreen => tr(lang, "Thoát toàn màn hình (Esc)", "Exit Fullscreen (Esc)"),
        M3eTextKey::Fullscreen => tr(lang, "Toàn màn hình", "Fullscreen"),
        M3eTextKey::FocusView => tr(lang, "Chế độ tập trung", "Focus View"),
        M3eTextKey::CollapseFocus => tr(lang, "Thu gọn", "Collapse"),
        M3eTextKey::QueueDrawer => tr(lang, "Hàng đợi", "Queue"),
        M3eTextKey::ClearQueue => tr(lang, "Xóa hàng đợi", "Clear queue"),
        M3eTextKey::AutoplaySimilar => {
            tr(lang, "Tự động phát bài tương tự", "Autoplay similar songs")
        }
        M3eTextKey::Repeat => tr(lang, "Lặp lại", "Repeat"),
        M3eTextKey::AutoDj => "AutoDJ",
        M3eTextKey::DropToRemove => tr(lang, "Thả để xóa khỏi hàng đợi", "Drop to remove from queue"),
        M3eTextKey::RemovedFromQueue => tr(lang, "Đã xóa khỏi hàng đợi", "Removed from queue"),
        M3eTextKey::GuestDisplayName => tr(lang, "Tên hiển thị (Chế độ khách)", "Display Name (Guest)"),
        M3eTextKey::GuestNamePlaceholder => tr(lang, "Nhập tên của bạn...", "Enter your name..."),
        M3eTextKey::CustomNote => tr(lang, "Ghi chú cá nhân", "Personal Note"),
        M3eTextKey::CustomNotePlaceholder => {
            tr(lang, "Viết ghi chú hoặc lời nhắc...", "Write a note or reminder...")
        }
        M3eTextKey::WidgetHeatmap => tr(lang, "Biểu đồ hoạt động", "Activity Heatmap"),
        M3eTextKey::WidgetListeningStats => tr(lang, "Thống kê nghe nhạc", "Listening Stats"),
        M3eTextKey::WidgetClock => tr(lang, "Đồng hồ & Lời chào", "Clock & Greeting"),
        M3eTextKey::WidgetNote => tr(lang, "Ghi chú", "Note"),
        M3eTextKey::StatToday => tr(lang, "Hôm nay", "Today"),
        M3eTextKey::StatLast7Days => tr(lang, "7 ngày qua", "Last 7 days"),
        M3eTextKey::StatStreak => tr(lang, "Chuỗi ngày", "Streak"),
        M3eTextKey::StatTotalTracks => tr(lang, "Tổng số bài", "Total tracks"),
        M3eTextKey::HomeSingles => tr(lang, "Bài hát nổi bật", "Singles"),
        M3eTextKey::GoodMorning => tr(lang, "Chào buổi sáng", "Good morning"),
        M3eTextKey::GoodAfternoon => tr(lang, "Chào buổi chiều", "Good afternoon"),
        M3eTextKey::GoodEvening => tr(lang, "Chào buổi tối", "Good evening"),
        M3eTextKey::GoodNight => tr(lang, "Chúc ngủ ngon", "Good night"),
        M3eTextKey::Personalization => tr(lang, "Cá nhân hóa", "Personalization"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bong::models::EXPLORE_GENRES;

    #[test]
    fn tr_switches_between_vietnamese_default_and_english() {
        assert_eq!(AppLanguage::default(), AppLanguage::Vi);
        assert_eq!(tr(AppLanguage::Vi, "Trang chủ", "Home"), "Trang chủ");
        assert_eq!(tr(AppLanguage::En, "Trang chủ", "Home"), "Home");
    }

    #[test]
    fn sidebar_settings_and_page_labels_translate_cleanly() {
        assert_eq!(nav_label(AppLanguage::Vi, NavDestination::Home), "Trang chủ");
        assert_eq!(nav_label(AppLanguage::En, NavDestination::Home), "Home");
        assert_eq!(nav_label(AppLanguage::Vi, NavDestination::Explore), "Khám phá");
        assert_eq!(nav_label(AppLanguage::En, NavDestination::Explore), "Explore");
        assert_eq!(nav_label(AppLanguage::Vi, NavDestination::Feed), "Bảng tin");
        assert_eq!(nav_label(AppLanguage::En, NavDestination::Feed), "Feed");
        assert_eq!(nav_label(AppLanguage::Vi, NavDestination::Library), "Thư viện");
        assert_eq!(nav_label(AppLanguage::En, NavDestination::Library), "Library");
        assert_eq!(nav_label(AppLanguage::Vi, NavDestination::Settings), "Cài đặt");
        assert_eq!(nav_label(AppLanguage::En, NavDestination::Settings), "Settings");

        assert_eq!(settings_tab_label(AppLanguage::Vi, SettingsTab::Appearance), "Giao diện");
        assert_eq!(settings_tab_label(AppLanguage::En, SettingsTab::Appearance), "Appearance");
        assert_eq!(settings_tab_label(AppLanguage::Vi, SettingsTab::Audio), "Âm thanh");
        assert_eq!(settings_tab_label(AppLanguage::En, SettingsTab::Audio), "Audio");
        assert_eq!(settings_tab_label(AppLanguage::Vi, SettingsTab::Equalizer), "Equalizer");
        assert_eq!(settings_tab_label(AppLanguage::En, SettingsTab::Equalizer), "Equalizer");
        assert_eq!(settings_tab_label(AppLanguage::Vi, SettingsTab::System), "Hệ thống");
        assert_eq!(settings_tab_label(AppLanguage::En, SettingsTab::System), "System");

        assert_eq!(
            close_action_label(AppLanguage::Vi, CloseAction::MinimizeToTray),
            "Thu về khay"
        );
        assert_eq!(
            close_action_label(AppLanguage::En, CloseAction::MinimizeToTray),
            "Minimize to tray"
        );
        assert_eq!(
            close_action_label(AppLanguage::Vi, CloseAction::SwitchToMiniPlayer),
            "Mini Player"
        );
        assert_eq!(
            close_action_label(AppLanguage::En, CloseAction::SwitchToMiniPlayer),
            "Mini Player"
        );
        assert_eq!(
            close_action_label(AppLanguage::Vi, CloseAction::Exit),
            "Thoát hẳn"
        );
        assert_eq!(
            close_action_label(AppLanguage::En, CloseAction::Exit),
            "Exit app"
        );

        assert_eq!(search_tab_label(AppLanguage::Vi, SearchTab::All), "Tất cả");
        assert_eq!(search_tab_label(AppLanguage::En, SearchTab::All), "All");
        assert_eq!(artist_subtab_label(AppLanguage::Vi, ArtistSubTab::TopTracks), "Nổi bật");
        assert_eq!(artist_subtab_label(AppLanguage::En, ArtistSubTab::TopTracks), "Popular");
        assert_eq!(chart_kind_label(AppLanguage::Vi, ChartKind::Top), "Bảng xếp hạng");
        assert_eq!(chart_kind_label(AppLanguage::En, ChartKind::Top), "Top Charts");
        assert_eq!(explore_genre_label(AppLanguage::Vi, &EXPLORE_GENRES[0]), "Tất cả");
        assert_eq!(explore_genre_label(AppLanguage::En, &EXPLORE_GENRES[0]), "All");
        assert_eq!(
            localize_soundcloud_shelf_title("More of what you like", AppLanguage::Vi),
            "Có thể bạn sẽ thích"
        );
        assert_eq!(
            localize_soundcloud_shelf_title("More of what you like", AppLanguage::En),
            "More of what you like"
        );
    }

    #[test]
    fn nav_rail_and_settings_render_localized_vi_and_en_labels_immediately() {
        use bong::audio::ProcessMemoryMb;
        use egui::{Pos2, Rect, vec2};

        use crate::ui::classic::chrome::render_nav_rail;
        use crate::ui::classic::pages::settings::render_settings_view;
        use crate::ui::classic::pages::test_support::sample_audio_state;
        use crate::ui::classic::preset::{AppearanceConfig, FLUENT_FALLBACK_ACCENT};
        use crate::ui::classic::theme::BongTheme;
        use crate::ui::fonts::configure_vietnamese_fonts;
        use crate::ui::state::{MascotSlots, WindowActions};

        let collect_texts = |out: &egui::FullOutput| -> Vec<String> {
            fn walk(shape: &egui::Shape, acc: &mut Vec<String>) {
                match shape {
                    egui::Shape::Text(t) => acc.push(t.galley.job.text.clone()),
                    egui::Shape::Vec(v) => {
                        for s in v {
                            walk(s, acc);
                        }
                    }
                    _ => {}
                }
            }
            let mut texts = Vec::new();
            for clipped in &out.shapes {
                walk(&clipped.shape, &mut texts);
            }
            texts
        };

        for (lang, expected_nav, expected_settings) in [
            (
                AppLanguage::Vi,
                ["Trang chủ", "Khám phá", "Bảng tin", "Thư viện", "Cài đặt"],
                ["Cài đặt", "Giao diện", "Âm thanh", "Equalizer", "Hệ thống", "Ngôn ngữ"],
            ),
            (
                AppLanguage::En,
                ["Home", "Explore", "Feed", "Library", "Settings"],
                ["Settings", "Appearance", "Audio", "Equalizer", "System", "Language"],
            ),
        ] {
            let ctx = egui::Context::default();
            configure_vietnamese_fonts(&ctx);
            let mut cfg = AppearanceConfig {
                language: lang,
                ..AppearanceConfig::default()
            };
            let theme = BongTheme::from_appearance(&cfg, None, FLUENT_FALLBACK_ACCENT, false);
            theme.apply(&ctx);
            let state = sample_audio_state(None);
            let ram = ProcessMemoryMb::default();
            let mut active_tab = SettingsTab::Appearance;
            let mut nav = NavDestination::Settings;
            let mut rail_expanded = true;

            let mut out = egui::FullOutput::default();
            for t in [0.0, 2.0] {
                out = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 1400.0))),
                        time: Some(t),
                        ..Default::default()
                    },
                    |ctx| {
                        crate::ui::arrive::begin_frame(ctx);
                        crate::ui::arrive::page(ctx, 0.0);
                        let mut slots = MascotSlots::default();
                        let mut win_actions = WindowActions::default();
                        let _ = render_nav_rail(
                            ctx,
                            &theme,
                            220.0,
                            &mut rail_expanded,
                            &mut nav,
                            &mut slots,
                            &mut win_actions,
                        );
                        egui::CentralPanel::default().show(ctx, |ui| {
                            let _ = render_settings_view(
                                ui,
                                &theme,
                                &state,
                                &mut cfg,
                                &mut active_tab,
                                ram,
                                "Mock GPU",
                                false,
                            );
                        });
                    },
                );
            }
            let texts = collect_texts(&out);
            for label in expected_nav {
                assert!(
                    texts.iter().any(|t| t == label),
                    "{lang:?}: missing nav label {label:?} in {texts:?}"
                );
            }
            for label in expected_settings {
                assert!(
                    texts.iter().any(|t| t == label),
                    "{lang:?}: missing settings label {label:?} in {texts:?}"
                );
            }
        }
    }

    fn contains_emoji(s: &str) -> bool {
        s.chars().any(|ch| {
            let cp = ch as u32;
            (0x1F300..=0x1FAFF).contains(&cp)
                || (0x2600..=0x27BF).contains(&cp)
                || cp == 0xFE0F
                || cp == 0x200D
        })
    }

    #[test]
    fn m3e_i18n_keys_return_non_empty_vi_and_en_without_emoji() {
        for lang in [AppLanguage::Vi, AppLanguage::En] {
            for scheme in M3eColorScheme::ALL {
                let s = m3e_scheme_label(lang, scheme);
                assert!(!s.trim().is_empty(), "{lang:?} {scheme:?} empty");
                assert!(!contains_emoji(s), "{lang:?} {scheme:?} contains emoji: {s:?}");
            }
            for contrast in M3eContrast::ALL {
                let s = m3e_contrast_label(lang, contrast);
                assert!(!s.trim().is_empty(), "{lang:?} {contrast:?} empty");
                assert!(!contains_emoji(s), "{lang:?} {contrast:?} contains emoji: {s:?}");
            }
            for src in M3eSeedSource::ALL {
                let s = m3e_seed_source_label(lang, src);
                assert!(!s.trim().is_empty(), "{lang:?} {src:?} empty");
                assert!(!contains_emoji(s), "{lang:?} {src:?} contains emoji: {s:?}");
            }
            for preset in M3eColorPreset::ALL {
                let s = m3e_color_preset_label(lang, preset);
                assert!(!s.trim().is_empty(), "{lang:?} {preset:?} empty");
                assert!(!contains_emoji(s), "{lang:?} {preset:?} contains emoji: {s:?}");
            }
            for motion in M3eMotionPreset::ALL {
                let s = m3e_motion_preset_label(lang, motion);
                assert!(!s.trim().is_empty(), "{lang:?} {motion:?} empty");
                assert!(!contains_emoji(s), "{lang:?} {motion:?} contains emoji: {s:?}");
            }
            for preset in M3eBackdropPreset::ALL {
                let s = m3e_backdrop_preset_label(lang, preset);
                assert!(!s.trim().is_empty(), "{lang:?} {preset:?} empty");
                assert!(!contains_emoji(s), "{lang:?} {preset:?} contains emoji: {s:?}");
            }
            for style in M3ePlayerBarStyle::ALL {
                let s = m3e_player_bar_style_label(lang, style);
                assert!(!s.trim().is_empty(), "{lang:?} {style:?} empty");
                assert!(!contains_emoji(s), "{lang:?} {style:?} contains emoji: {s:?}");
            }
            for mode in M3eBackdropDashMode::ALL {
                let s = m3e_backdrop_dash_mode_label(lang, mode);
                assert!(!s.trim().is_empty(), "{lang:?} {mode:?} empty");
                assert!(!contains_emoji(s), "{lang:?} {mode:?} contains emoji: {s:?}");
            }
            for pairing in M3eFontPairing::ALL {
                let s = m3e_font_pairing_label(lang, pairing);
                assert!(!s.trim().is_empty(), "{lang:?} {pairing:?} empty");
                assert!(!contains_emoji(s), "{lang:?} {pairing:?} contains emoji: {s:?}");
            }
            for key in M3eTextKey::ALL {
                let s = m3e_text(lang, key);
                assert!(!s.trim().is_empty(), "{lang:?} {key:?} empty");
                assert!(!contains_emoji(s), "{lang:?} {key:?} contains emoji: {s:?}");
            }
        }

        // Spot-check key Vi/En pairs required by Wave UI-1a.
        assert_eq!(m3e_contrast_label(AppLanguage::Vi, M3eContrast::Standard), "Tiêu chuẩn");
        assert_eq!(m3e_contrast_label(AppLanguage::En, M3eContrast::Standard), "Standard");
        assert_eq!(m3e_contrast_label(AppLanguage::Vi, M3eContrast::Medium), "Trung bình");
        assert_eq!(m3e_contrast_label(AppLanguage::En, M3eContrast::Medium), "Medium");
        assert_eq!(m3e_contrast_label(AppLanguage::Vi, M3eContrast::High), "Cao");
        assert_eq!(m3e_contrast_label(AppLanguage::En, M3eContrast::High), "High");

        assert_eq!(m3e_seed_source_label(AppLanguage::Vi, M3eSeedSource::AlbumArt), "Bìa nhạc");
        assert_eq!(m3e_seed_source_label(AppLanguage::En, M3eSeedSource::AlbumArt), "Album Art");
        assert_eq!(m3e_seed_source_label(AppLanguage::Vi, M3eSeedSource::Wallpaper), "Ảnh nền");
        assert_eq!(m3e_seed_source_label(AppLanguage::En, M3eSeedSource::Wallpaper), "Wallpaper");
        assert_eq!(m3e_seed_source_label(AppLanguage::Vi, M3eSeedSource::Custom), "Màu tùy chọn");
        assert_eq!(m3e_seed_source_label(AppLanguage::En, M3eSeedSource::Custom), "Custom Color");

        assert_eq!(m3e_text(AppLanguage::Vi, M3eTextKey::ChooseWallpaper), "Chọn ảnh nền");
        assert_eq!(m3e_text(AppLanguage::En, M3eTextKey::ChooseWallpaper), "Choose wallpaper");
        assert_eq!(m3e_text(AppLanguage::Vi, M3eTextKey::ClearWallpaper), "Xóa ảnh nền");
        assert_eq!(m3e_text(AppLanguage::En, M3eTextKey::ClearWallpaper), "Clear wallpaper");
        assert_eq!(m3e_text(AppLanguage::Vi, M3eTextKey::BackgroundScrim), "Độ phủ tối nền");
        assert_eq!(m3e_text(AppLanguage::En, M3eTextKey::BackgroundScrim), "Background scrim");
        assert_eq!(m3e_text(AppLanguage::Vi, M3eTextKey::EditLayout), "Sửa bố cục");
        assert_eq!(m3e_text(AppLanguage::En, M3eTextKey::EditLayout), "Edit Layout");
        assert_eq!(m3e_text(AppLanguage::Vi, M3eTextKey::Done), "Xong");
        assert_eq!(m3e_text(AppLanguage::En, M3eTextKey::Done), "Done");
        assert_eq!(m3e_text(AppLanguage::Vi, M3eTextKey::NowPlaying), "Vibe");
        assert_eq!(m3e_text(AppLanguage::En, M3eTextKey::NowPlaying), "Vibe");
        assert_eq!(m3e_text(AppLanguage::Vi, M3eTextKey::ResetLayout), "Đặt lại bố cục");
        assert_eq!(m3e_text(AppLanguage::En, M3eTextKey::ResetLayout), "Reset layout");
    }
}
