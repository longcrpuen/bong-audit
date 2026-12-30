//! Material 3 Expressive (M3E) V8 desktop shell (Wave UI-1e..UI-2b).
//!
//! - Zero vertical sidebar: replaced by separated Floating Top Pill Islands (Brand | Nav | Search | Actions)
//! - 100% static playful M3E Collage Backdrop behind all views (0% GPU idle)
//! - Cohesive native M3E layouts across all 5 tabs (`Vibe`, `Trang chủ`, `Khám phá`,
//!   `Tìm kiếm`, `Thư viện`) + Artist & Playlist detail views, wired with `wheel.rs` + `arrive.rs`
//! - Shared persistent floating bottom player bar (`96 px`) across Normal mode and Focus View

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak, mpsc};
use std::time::{Duration, Instant};

use bong::config::{
    AppLanguage, M3E_CARD_RADIUS_MAX, M3E_CARD_RADIUS_MIN, M3eColorPreset,
    M3ePlayerBarStyle, UiFamily,
};
use bong::models::{
    ArtistSummary, ChartKind, DownloadedTrack, EXPLORE_GENRES, PlayHistoryEntry, PlaylistSummary,
    RepeatMode, Track,
};
use egui::{
    Align, Align2, Color32, CornerRadius, CursorIcon, FontFamily, FontId, Frame, Id, Layout,
    Margin, Pos2, Rect, RichText, Sense, Stroke, TextEdit, Ui, UiBuilder, Vec2, pos2,
    vec2,
};

use crate::ui::artwork::ArtworkCache;
use crate::ui::classic::preset::ThemeMode;
use crate::ui::classic::queue::paint_scroll_edge_fades;
use crate::ui::classic::shelf::{self, SmoothShelf};
use crate::ui::classic::vector::{self, IconKey};
use crate::ui::classic::{ClassicFrameInput, ClassicFrameOutput, ClassicShell};
use crate::ui::color::{mix_rgb, unorm_black, unorm_tint};
use crate::ui::fonts::{
    bold, font_display_tall, install_m3e_fonts, m3e_body, m3e_display, m3e_display_round,
    m3e_medium, m3e_semibold, medium, regular,
};
use crate::ui::i18n::{self, M3eTextKey};
use super::action_island::{self, Chrome as ActionIsland};
use super::studio_decor_controls::trigger_m3e_randomize;
use crate::ui::m3e::backdrop_cache::M3eBackdropCache;
use crate::ui::m3e::bento::{self, BentoRenderInput, BentoState, render_bento_canvas};
use crate::ui::m3e::color::{
    DEFAULT_M3E_SEED, M3eColorScheme, M3eContrast, M3ePalette, M3eSeedSource,
    generate_palette, palette_for_preset, parse_hex_rgb,
};
use crate::ui::m3e::controls::{
    self, DynamicButtonGroupState, ExpressiveSwitchState, MorphPlayState, NavIndicatorSpring,
    NavPillTabState, SeekbarSpringState, SquircleToggleState, concentric_corner_radius,
    corner_u8, font_mono_bold, m3e_morph_play_button,
    m3e_nav_pill_tab_label, m3e_nav_pill_tab_width, m3e_pill_action_button,
    m3e_pill_volume_slider_fit, m3e_seekbar_with_timestamps, m3e_squircle_icon_button,
    m3e_filter_chips, m3e_state_layer_alpha, m3e_stationary_pill_tabs,
    m3e_connected_button_group,
    m3e_vertical_scroll,
};
use crate::ui::m3e::focus::{
    FocusViewState, focus_backdrop_zoom, focus_unified_y_offset, m3e_drag_theme,
    render_focus_sheet_overlay,
};
use crate::ui::m3e::layers::{self, M3eLayer};
use crate::ui::m3e::motion::{
    FAST_EFFECTS, FAST_SPATIAL, PANEL_SLIDE, SHEET_SLIDE, Spring1D, SpringSpec,
    frame_animation_dt,
};
use crate::ui::m3e::queue_list::{
    QUEUE_LIST_TOP_PAD, QUEUE_ROW_GAP, QUEUE_ROW_H, QUEUE_SCROLLBAR_GUTTER, QueueScrollFade,
    paint_queue_track_row, queue_row_responses, queue_row_rounding, queue_scroll_area,
};
use crate::ui::m3e::settings::{
    M3eFullSettingsExtras, M3eSettingsDrawerState, M3eSettingsInput, M3eSettingsOutput,
    STUDIO_EDGE_FADE_H,
    pick_wallpaper_file_native, render_m3e_full_settings_view, render_m3e_settings_drawer,
};
use crate::ui::m3e::shapes::{
    self, HoverMorphTileState, M3eShapeKind, paint_hover_morph_tile,
};
use crate::ui::m3e::wallpaper::{
    self, DEFAULT_MAX_WALLPAPER_DIM, LoadedWallpaper, WallpaperError, WallpaperState,
};
use crate::ui::row_drag::{self, Rows};
use crate::ui::state::{
    ArtistSubTab, LibrarySubTab, NavDestination, PlayerBarActions, SEARCH_DEBOUNCE_MS,
    SearchBarState, SearchTab, TrackDownloadStatus, ViewsActions, format_duration_ms,
    looks_like_soundcloud_url,
};
use crate::ui::window_frame::{handle_drag_response, handle_edge_resize_hit_targets};

pub const TOP_BAR_H: f32 = crate::ui::classic::chrome::TOP_BAR_HEIGHT;
pub const SHARED_PLAYER_BAR_H: f32 = super::focus::FOCUS_BOTTOM_BAR_H;
pub const FLOATING_PLAYBAR_BOTTOM_INSET: f32 = 14.0;
pub const EXPRESSIVE_PLAYBAR_H: f32 = 84.0;
pub const FLOATING_PILL_PLAYBAR_H: f32 = 80.0;
pub const SCULPTED_WAVE_PLAYBAR_H: f32 = 90.0;

#[inline]
pub(super) fn is_floating_player_bar(style: M3ePlayerBarStyle) -> bool {
    !matches!(style, M3ePlayerBarStyle::CleanDocked)
}

pub(super) fn player_bar_panel_height(style: M3ePlayerBarStyle) -> f32 {
    match style {
        M3ePlayerBarStyle::ExpressiveDock => EXPRESSIVE_PLAYBAR_H + FLOATING_PLAYBAR_BOTTOM_INSET + 4.0,
        M3ePlayerBarStyle::FloatingPill => FLOATING_PILL_PLAYBAR_H + FLOATING_PLAYBAR_BOTTOM_INSET + 4.0,
        M3ePlayerBarStyle::SculptedWave => SCULPTED_WAVE_PLAYBAR_H + FLOATING_PLAYBAR_BOTTOM_INSET + 4.0,
        M3ePlayerBarStyle::CleanDocked => SHARED_PLAYER_BAR_H,
    }
}

pub const PLAYBAR_CONTENT_GAP_PX: f32 = 8.0;

pub(super) fn playbar_reserved_bottom_height(style: M3ePlayerBarStyle) -> f32 {
    match style {
        M3ePlayerBarStyle::ExpressiveDock => {
            EXPRESSIVE_PLAYBAR_H + FLOATING_PLAYBAR_BOTTOM_INSET + PLAYBAR_CONTENT_GAP_PX
        }
        M3ePlayerBarStyle::FloatingPill => {
            FLOATING_PILL_PLAYBAR_H + FLOATING_PLAYBAR_BOTTOM_INSET + PLAYBAR_CONTENT_GAP_PX
        }
        M3ePlayerBarStyle::SculptedWave => {
            SCULPTED_WAVE_PLAYBAR_H + FLOATING_PLAYBAR_BOTTOM_INSET + PLAYBAR_CONTENT_GAP_PX
        }
        M3ePlayerBarStyle::CleanDocked => SHARED_PLAYER_BAR_H + PLAYBAR_CONTENT_GAP_PX,
    }
}

pub(super) fn compute_floating_playbar_rect(avail_rect: Rect, style: M3ePlayerBarStyle) -> Rect {
    let (max_w, bar_h) = match style {
        M3ePlayerBarStyle::ExpressiveDock => (1140.0_f32, EXPRESSIVE_PLAYBAR_H),
        M3ePlayerBarStyle::FloatingPill => (1060.0_f32, FLOATING_PILL_PLAYBAR_H),
        M3ePlayerBarStyle::SculptedWave => (1120.0_f32, SCULPTED_WAVE_PLAYBAR_H),
        M3ePlayerBarStyle::CleanDocked => return avail_rect,
    };
    let max_avail_w = (avail_rect.width() - 36.0).max(320.0).min(avail_rect.width());
    let bar_w = max_avail_w.min(max_w);
    let bottom = (avail_rect.bottom() - FLOATING_PLAYBAR_BOTTOM_INSET)
        .max(avail_rect.top() + bar_h + 4.0);
    let left = avail_rect.center().x - bar_w * 0.5;
    Rect::from_min_size(pos2(left, bottom - bar_h), vec2(bar_w, bar_h))
}

fn playbar_center_rows(bar_rect: Rect, center_rect: Rect, style: M3ePlayerBarStyle) -> (Rect, Rect) {
    let (transport_h, seek_gap, seek_h) = if style == M3ePlayerBarStyle::SculptedWave {
        (40.0, 2.0, 18.0)
    } else {
        (44.0, 4.0, 22.0)
    };
    let stack_h = transport_h + seek_gap + seek_h;
    let transport_rect = Rect::from_min_size(
        pos2(center_rect.left(), bar_rect.center().y - stack_h * 0.5),
        vec2(center_rect.width(), transport_h),
    );
    let seek_rect = Rect::from_min_size(
        pos2(center_rect.left(), transport_rect.bottom() + seek_gap),
        vec2(center_rect.width(), seek_h),
    );
    (transport_rect, seek_rect)
}

pub const SHELF_CARD_W: f32 = 160.0;
pub const SHELF_CARD_GAP: f32 = 16.0;
pub const SHELF_CARD_H: f32 = 220.0;
const SEARCH_PILL_MIN_WIDTH: f32 = 104.0;
const SEARCH_MAX_W: f32 = 360.0;
const TOP_PILL_INSET: f32 = 4.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum M3eSkeletonKind {
    Home,
    Explore,
    Charts,
    Library,
}

pub fn skeleton_kind_for(dest: M3eDestination, explore_kind: ChartKind) -> M3eSkeletonKind {
    match dest {
        M3eDestination::Explore => match explore_kind {
            ChartKind::Top => M3eSkeletonKind::Charts,
            ChartKind::Trending => M3eSkeletonKind::Explore,
        },
        M3eDestination::Library => M3eSkeletonKind::Library,
        M3eDestination::Bento
        | M3eDestination::Home
        | M3eDestination::Search
        | M3eDestination::Settings => M3eSkeletonKind::Home,
    }
}

/// Splits a row `Rect` into non-overlapping `(left_rect, right_rect)` columns with exact `gap`.
pub fn split_two_column_row(row_rect: Rect, gap: f32) -> (Rect, Rect) {
    let col_w = ((row_rect.width() - gap) * 0.5).floor().max(1.0);
    let left_rect = Rect::from_min_size(row_rect.min, vec2(col_w, row_rect.height()));
    let right_x = (left_rect.right() + gap).min(row_rect.right() - 1.0);
    let right_w = (row_rect.right() - right_x).max(1.0).min(col_w);
    let right_rect = Rect::from_min_size(
        pos2(right_x, row_rect.top()),
        vec2(right_w, row_rect.height()),
    );
    (left_rect, right_rect)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum M3eDestination {
    #[default]
    Bento,
    Home,
    Explore,
    Search,
    Library,
    Settings,
}

impl M3eDestination {
    const TOP_TABS: [Self; 4] = [Self::Bento, Self::Home, Self::Explore, Self::Library];

    fn label(self, lang: AppLanguage) -> &'static str {
        match self {
            Self::Bento => i18n::m3e_text(lang, M3eTextKey::NowPlaying),
            Self::Home => i18n::nav_label(lang, NavDestination::Home),
            Self::Explore => i18n::nav_label(lang, NavDestination::Explore),
            Self::Search => i18n::nav_label(lang, NavDestination::Search),
            Self::Library => i18n::nav_label(lang, NavDestination::Library),
            Self::Settings => i18n::tr(lang, "Cài đặt", "Settings"),
        }
    }

    fn nav_icons(self) -> (IconKey, IconKey) {
        match self {
            Self::Bento => (IconKey::NavVibeOutline, IconKey::NavVibeFilled),
            Self::Home => (IconKey::NavHomeOutline, IconKey::NavHomeFilled),
            Self::Explore => (IconKey::NavExploreOutline, IconKey::NavExploreFilled),
            Self::Library => (IconKey::NavLibraryOutline, IconKey::NavLibraryFilled),
            other => {
                let ic = other.icon();
                (ic, ic)
            }
        }
    }

    fn icon(self) -> IconKey {
        match self {
            Self::Bento => IconKey::MusicNote,
            Self::Home => IconKey::Home,
            Self::Explore => IconKey::Explore,
            Self::Search => IconKey::Search,
            Self::Library => IconKey::Library,
            Self::Settings => IconKey::Gear,
        }
    }

    fn to_nav(self) -> Option<NavDestination> {
        match self {
            Self::Bento | Self::Settings => None,
            Self::Home => Some(NavDestination::Home),
            Self::Explore => Some(NavDestination::Explore),
            Self::Search => Some(NavDestination::Search),
            Self::Library => Some(NavDestination::Library),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PaletteCacheKey {
    pub seed: [u8; 3],
    pub preset: Option<M3eColorPreset>,
    pub scheme: M3eColorScheme,
    pub contrast: M3eContrast,
    pub is_dark: bool,
}

#[derive(Debug, Clone)]
pub struct PaletteMemoCache {
    key: Option<PaletteCacheKey>,
    palette: M3ePalette,
    #[cfg(test)]
    recompute_count: u64,
}

impl Default for PaletteMemoCache {
    fn default() -> Self {
        Self::new()
    }
}

impl PaletteMemoCache {
    pub fn new() -> Self {
        Self {
            key: None,
            palette: palette_for_preset(
                M3eColorPreset::Indigo,
                M3eColorScheme::Expressive,
                M3eContrast::Standard,
                true,
            ),
            #[cfg(test)]
            recompute_count: 0,
        }
    }

    pub fn get_or_update(&mut self, key: PaletteCacheKey) -> &M3ePalette {
        if self.key != Some(key) {
            self.palette = match key.preset {
                Some(preset) => palette_for_preset(preset, key.scheme, key.contrast, key.is_dark),
                None => generate_palette(key.seed, key.scheme, key.contrast, key.is_dark),
            };
            self.key = Some(key);
            #[cfg(test)]
            {
                self.recompute_count = self.recompute_count.saturating_add(1);
            }
        }
        &self.palette
    }

    pub fn current(&self) -> &M3ePalette {
        &self.palette
    }

    #[cfg(test)]
    pub fn recompute_count(&self) -> u64 {
        self.recompute_count
    }
}

enum WallpaperAsyncEvent {
    Loaded {
        gen: u64,
        path: String,
        result: Result<LoadedWallpaper, WallpaperError>,
    },
    Picked {
        gen: u64,
        path: Option<PathBuf>,
    },
}

const PLAYBAR_SPLIT_GAP: f32 = 16.0;
const PLAYBAR_VOLUME_MIN_W: f32 = 760.0;
const PLAYBAR_FULL_RIGHT_MIN_W: f32 = 244.0;

fn playbar_split_target(style: M3ePlayerBarStyle, host_width: f32, bar_width: f32) -> f32 {
    if style == M3ePlayerBarStyle::ExpressiveDock && host_width >= 1080.0 && bar_width >= 960.0 {
        1.0
    } else {
        0.0
    }
}

fn playbar_surface(palette: &M3ePalette, is_dark: bool) -> Color32 {
    if is_dark {
        palette.surface_container_high
    } else {
        palette.surface_container_lowest
    }
}

fn playbar_wings(bar: Rect, pad: f32, narrow_right_w: f32, split_t: f32) -> (Rect, Rect, Rect) {
    let width = bar.width();
    let show_volume = width >= PLAYBAR_VOLUME_MIN_W;
    let merged_right_w = if show_volume {
        (width * 0.28).clamp(PLAYBAR_FULL_RIGHT_MIN_W, 320.0)
    } else {
        narrow_right_w
    };
    let left_w = (width * 0.28)
        .clamp(240.0, 340.0)
        .min((width - merged_right_w - pad * 2.0 - 264.0).max(150.0));
    let left = Rect::from_min_size(pos2(bar.left() + pad, bar.top()), vec2(left_w, bar.height()));

    let split_transport_left = left.right() + 2.0 * pad + PLAYBAR_SPLIT_GAP;
    let split_transport_w = (bar.right() - pad - split_transport_left).max(0.0);
    let split_right_w = (split_transport_w * 0.34)
        .clamp(190.0, 290.0)
        .min((split_transport_w * 0.40).max(160.0))
        .max(if show_volume { PLAYBAR_FULL_RIGHT_MIN_W } else { 0.0 });
    let right_w = egui::lerp(merged_right_w..=split_right_w, split_t);
    let right = Rect::from_min_size(
        pos2((bar.right() - pad - right_w).max(left.right() + 8.0), bar.top()),
        vec2(right_w, bar.height()),
    );

    let split_center = (split_transport_left + bar.right() - pad - split_right_w - 12.0) * 0.5;
    let mut center_x = egui::lerp(bar.center().x..=split_center, split_t);
    let center_left = left.right() + egui::lerp(12.0..=(2.0 * pad + PLAYBAR_SPLIT_GAP), split_t);
    let center_right = right.left() - 12.0;
    let mut min_half_w = 110.0 - 20.0 * split_t;
    if show_volume {
        min_half_w = min_half_w.min((center_right - center_left) * 0.5);
        center_x = center_x.max(center_left + min_half_w).min(center_right - min_half_w);
    }
    let center_half_w = (center_x - center_left).min(center_right - center_x).max(min_half_w);
    let center = Rect::from_center_size(
        pos2(center_x, bar.center().y),
        vec2(center_half_w * 2.0, bar.height()),
    );
    (left, center, right)
}

fn playbar_islands(
    bar: Rect,
    seam: f32,
    split_t: f32,
    outer: CornerRadius,
) -> (Rect, Rect, CornerRadius, CornerRadius) {
    let track = Rect::from_min_max(bar.min, pos2(seam, bar.bottom()));
    let transport = Rect::from_min_max(pos2(seam + PLAYBAR_SPLIT_GAP * split_t, bar.top()), bar.max);
    let inner = (f32::from(outer.nw) * split_t).round() as u8;
    (
        track,
        transport,
        CornerRadius { ne: inner, se: inner, ..outer },
        CornerRadius { nw: inner, sw: inner, ..outer },
    )
}

fn playbar_bridge(track: Rect, transport: Rect, split_t: f32) -> Rect {
    let center = pos2((track.right() + transport.left()) * 0.5, track.center().y);
    let gap = transport.left() - track.right();
    Rect::from_center_size(
        center,
        vec2(gap + 56.0 * split_t, track.height() * (1.0 - split_t)),
    )
}

struct SharedPlayerBarState {
    synced: bool,
    split_t: Spring1D,
    shuffle_btn: SquircleToggleState,
    repeat_btn: SquircleToggleState,
    mini_player_btn: SquircleToggleState,
    queue_btn: SquircleToggleState,
    vibe_btn: SquircleToggleState,
    play_btn: MorphPlayState,
    seekbar: SeekbarSpringState,
    thumb_hover_spring: Spring1D,
    thumb_hovered: bool,
    wave_breath_phase: f32,
}

impl Default for SharedPlayerBarState {
    fn default() -> Self {
        Self {
            synced: false,
            split_t: Spring1D::new(0.0, PANEL_SLIDE),
            shuffle_btn: SquircleToggleState::default(),
            repeat_btn: SquircleToggleState::default(),
            mini_player_btn: SquircleToggleState::default(),
            queue_btn: SquircleToggleState::default(),
            vibe_btn: SquircleToggleState::default(),
            play_btn: MorphPlayState::default(),
            seekbar: SeekbarSpringState::default(),
            thumb_hover_spring: Spring1D::new(0.0, FAST_EFFECTS),
            thumb_hovered: false,
            wave_breath_phase: 0.0,
        }
    }
}

/// Deterministically selects an expressive M3E hover silhouette per track ID for the Playbar thumb.
pub(super) fn playbar_hover_shape_for_track(track_id: Option<u64>) -> shapes::M3eShapeKind {
    const POOL: [shapes::M3eShapeKind; 6] = [
        shapes::M3eShapeKind::Circle,
        shapes::M3eShapeKind::Cookie7,
        shapes::M3eShapeKind::Cookie9,
        shapes::M3eShapeKind::Clover4,
        shapes::M3eShapeKind::SoftBurst,
        shapes::M3eShapeKind::Slanted,
    ];
    let mut z = track_id.unwrap_or(0).wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    POOL[((z ^ (z >> 31)) as usize) % POOL.len()]
}

struct TopActionsLayout {
    rect: Rect,
    search_reserved_width: f32,
    avatar: f32,
    edit: f32,
    mini_player: f32,
    settings: f32,
    loader: bool,
    done_label: Option<&'static str>,
}

pub struct M3eShellState {
    destination: M3eDestination,
    nav_tab_states: [NavPillTabState; 4],
    nav_indicator: NavIndicatorSpring,
    last_nav_indicator_rect: Option<Rect>,
    home_hover_tiles: HashMap<u64, HoverMorphTileState>,
    home_shuffle_hover: Spring1D,
    home_cache: HomeRenderCache,
    explore_kind_group: DynamicButtonGroupState,
    explore_genre_group: DynamicButtonGroupState,
    search_tab_group: DynamicButtonGroupState,
    suggestion_labels: Vec<CachedGalley<(FontId, Color32, f32)>>,
    library_tab_group: DynamicButtonGroupState,
    library_tracks: LibraryTracks,
    listening_stats: bong::db::ListeningStatsSnapshot,
    bento_state: BentoState,
    queue_shortcut_down: bool,
    settings_open: bool,
    settings_return_destination: M3eDestination,
    settings_drawer_state: M3eSettingsDrawerState,
    palette_cache: PaletteMemoCache,
    focus_album_palette_cache: PaletteMemoCache,
    last_applied_key: Option<PaletteCacheKey>,
    last_applied_zoom: f32,
    album_seed_cache: Option<(u64, String, [u8; 3])>,
    backdrop_cache: M3eBackdropCache,
    wallpaper_state: WallpaperState,
    wallpaper_gen: u64,
    picker_gen: u64,
    wallpaper_loading: bool,
    picker_in_flight: bool,
    wallpaper_failed_path: Option<String>,
    wallpaper_error: Option<M3eTextKey>,
    wp_tx: mpsc::Sender<WallpaperAsyncEvent>,
    wp_rx: mpsc::Receiver<WallpaperAsyncEvent>,
    last_needs_repaint: bool,
    avatar_spring: Option<Spring1D>,
    account_popover_spring: Spring1D,
    vibe_edit_spring: Option<Spring1D>,
    mini_player_spring: Option<Spring1D>,
    settings_spring: Option<Spring1D>,
    shared_player_bar: SharedPlayerBarState,
    decor_prev_seed: Option<u64>,
    decor_curr_seed: Option<u64>,
    decor_morph_spring: Spring1D,
    focus_view_open: bool,
    was_focus_visible: bool,
    focus_spring: Spring1D,
    focus_synced: bool,
    last_window_fullscreen: bool,
    focus_state: FocusViewState,
    pending_drag_remove: Option<(usize, u64)>,
    queue_drawer_open: bool,
    queue_drawer_spring: Spring1D,
    queue_auto_vibe_switch: ExpressiveSwitchState,
    last_top_drag_rect: Rect,
    last_nav_pill_rect: Rect,
    last_search_pill_rect: Rect,
    last_right_island_rect: Rect,
    last_account_btn_rect: Option<Rect>,
    last_settings_drawer_rect: Option<Rect>,
    last_queue_drawer_rect: Option<Rect>,
    last_mini_dock_rect: Option<Rect>,
    #[cfg(test)]
    last_central_panel_rect: Option<Rect>,
    #[cfg(test)]
    last_edit_btn_rect: Option<Rect>,
    #[cfg(test)]
    last_studio_btn_rect: Option<Rect>,
    #[cfg(test)]
    last_randomize_btn_rect: Option<Rect>,
    #[cfg(test)]
    last_mini_btn_rect: Option<Rect>,
    #[cfg(test)]
    last_settings_btn_rect: Option<Rect>,
    #[cfg(test)]
    last_done_btn_rect: Option<Rect>,
    #[cfg(test)]
    last_volume_slider_rect: Option<Rect>,
    #[cfg(test)]
    last_playbar_right_inner_rect: Option<Rect>,
    discarded_vibe_pass: Option<u64>,
    search_pill_had_focus_last_frame: bool,
    search_escape_dismissed: bool,
    arrive_armed: bool,
    arrive_epoch: u64,
    last_dest: M3eDestination,
    last_detail_open: (bool, bool),
    playing_motion_active: bool,
    disc_motion_active: bool,
    last_frame_at: Instant,
}

impl Default for M3eShellState {
    fn default() -> Self {
        let (wp_tx, wp_rx) = mpsc::channel();
        Self {
            destination: M3eDestination::Bento,
            nav_tab_states: [NavPillTabState::default(); 4],
            nav_indicator: NavIndicatorSpring::default(),
            last_nav_indicator_rect: None,
            home_hover_tiles: HashMap::new(),
            home_shuffle_hover: Spring1D::new(0.0, FAST_SPATIAL),
            home_cache: HomeRenderCache::default(),
            explore_kind_group: DynamicButtonGroupState::default(),
            explore_genre_group: DynamicButtonGroupState::default(),
            search_tab_group: DynamicButtonGroupState::default(),
            suggestion_labels: Vec::new(),
            library_tab_group: DynamicButtonGroupState::default(),
            library_tracks: LibraryTracks::default(),
            listening_stats: bong::db::ListeningStatsSnapshot::default(),
            bento_state: BentoState::default(),
            queue_shortcut_down: false,
            settings_open: false,
            settings_return_destination: M3eDestination::Home,
            settings_drawer_state: M3eSettingsDrawerState::default(),
            palette_cache: PaletteMemoCache::new(),
            focus_album_palette_cache: PaletteMemoCache::new(),
            last_applied_key: None,
            last_applied_zoom: 1.0,
            album_seed_cache: None,
            backdrop_cache: M3eBackdropCache::default(),
            wallpaper_state: WallpaperState::default(),
            wallpaper_gen: 0,
            picker_gen: 0,
            wallpaper_loading: false,
            picker_in_flight: false,
            wallpaper_failed_path: None,
            wallpaper_error: None,
            wp_tx,
            wp_rx,
            last_needs_repaint: false,
            avatar_spring: None,
            account_popover_spring: Spring1D::new(0.0, SpringSpec::new(420.0, 0.88)),
            vibe_edit_spring: None,
            mini_player_spring: None,
            settings_spring: None,
            shared_player_bar: SharedPlayerBarState::default(),
            decor_prev_seed: None,
            decor_curr_seed: None,
            decor_morph_spring: Spring1D::new(1.0, SpringSpec::new(240.0, 0.90)),
            focus_view_open: false,
            was_focus_visible: false,
            focus_spring: Spring1D::new(0.0, SpringSpec::focus_sheet(bong::config::M3eMotionPreset::Expressive)),
            focus_synced: false,
            last_window_fullscreen: false,
            focus_state: FocusViewState::default(),
            pending_drag_remove: None,
            queue_drawer_open: false,
            queue_drawer_spring: Spring1D::new(0.0, SHEET_SLIDE),
            queue_auto_vibe_switch: ExpressiveSwitchState::default(),
            last_top_drag_rect: Rect::NOTHING,
            last_nav_pill_rect: Rect::NOTHING,
            last_search_pill_rect: Rect::NOTHING,
            last_right_island_rect: Rect::NOTHING,
            last_account_btn_rect: None,
            last_settings_drawer_rect: None,
            last_queue_drawer_rect: None,
            last_mini_dock_rect: None,
            #[cfg(test)]
            last_central_panel_rect: None,
            #[cfg(test)]
            last_edit_btn_rect: None,
            #[cfg(test)]
            last_studio_btn_rect: None,
            #[cfg(test)]
            last_randomize_btn_rect: None,
            #[cfg(test)]
            last_mini_btn_rect: None,
            #[cfg(test)]
            last_settings_btn_rect: None,
            #[cfg(test)]
            last_done_btn_rect: None,
            #[cfg(test)]
            last_volume_slider_rect: None,
            #[cfg(test)]
            last_playbar_right_inner_rect: None,
            discarded_vibe_pass: None,
            search_pill_had_focus_last_frame: false,
            search_escape_dismissed: false,
            arrive_armed: false,
            arrive_epoch: 0,
            last_dest: M3eDestination::Bento,
            last_detail_open: (false, false),
            playing_motion_active: false,
            disc_motion_active: false,
            last_frame_at: Instant::now(),
        }
    }
}

impl M3eShellState {
    #[cfg(test)]
    #[inline]
    pub fn is_settings_open(&self) -> bool {
        self.settings_open
    }

    #[inline]
    pub fn close_settings(&mut self) {
        self.settings_open = false;
    }

    #[inline]
    pub fn toggle_settings(&mut self) {
        self.settings_open = !self.settings_open;
        if self.settings_open {
            self.close_queue();
        }
    }

    fn open_full_settings(&mut self) {
        self.close_settings();
        self.close_focus();
        if self.destination != M3eDestination::Settings {
            self.settings_return_destination = self.destination;
            self.destination = M3eDestination::Settings;
        }
    }

    /// Returns whether the shortcut entered Settings.
    pub fn toggle_full_settings(&mut self, detail_open: bool) -> bool {
        if self.destination == M3eDestination::Settings && !self.focus_view_open && !detail_open {
            self.close_settings();
            self.destination = self.settings_return_destination;
            false
        } else {
            self.open_full_settings();
            true
        }
    }

    #[cfg(test)]
    #[inline]
    pub fn is_queue_open(&self) -> bool {
        self.queue_drawer_open
    }

    #[inline]
    pub fn close_queue(&mut self) {
        self.queue_drawer_open = false;
        self.focus_state.up_next_open = false;
    }

    /// Single authoritative M3E `Escape` dismissal chain.
    ///
    /// Returns `true` when `Key::Escape` was consumed to blur search or dismiss
    /// strictly one top-most layer in priority order.
    pub fn handle_escape(
        &mut self,
        ctx: &egui::Context,
        account: &mut crate::ui::state::AccountUiState,
        window_fullscreen: bool,
        out_toggle_fullscreen: &mut bool,
    ) -> bool {
        let hotkey_recording = self.settings_drawer_state.recording_hotkey.is_some()
            || ctx.data(|d| {
                d.get_temp::<bool>(Id::new(crate::ui::hotkeys::HOTKEY_RECORDING_KEY))
                    .unwrap_or(false)
            });
        if hotkey_recording {
            return false;
        }

        let search_edit_id = Id::new(M3E_GLOBAL_SEARCH_EDIT_ID);
        let search_owns_keyboard =
            ctx.memory(|m| m.has_focus(search_edit_id)) || self.search_pill_had_focus_last_frame;
        if search_owns_keyboard {
            let ime_event = ctx.input(|i| {
                i.events
                    .iter()
                    .any(|event| matches!(event, egui::Event::Ime(_)))
            });
            if !ime_event
                && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
            {
                ctx.memory_mut(|m| m.surrender_focus(search_edit_id));
                self.search_pill_had_focus_last_frame = false;
                self.search_escape_dismissed = true;
                return true;
            }
            return false;
        }

        let menu_mem_id = Id::new(M3E_MENU_MEMORY_KEY);
        let has_menu = ctx
            .data(|d| d.get_temp::<ActiveM3eMenu>(menu_mem_id))
            .is_some();

        // Allow Escape to dismiss an open context menu or Account popover even when the
        // manual oauth_token TextEdit inside the popover holds keyboard focus.
        if !has_menu && !account.popover_open && ctx.wants_keyboard_input() {
            return false;
        }

        let has_target = has_menu
            || account.popover_open
            || self.focus_state.bg_popover_open
            || self.settings_open
            || self.focus_view_open
            || window_fullscreen
            || self.queue_drawer_open
            || self.bento_state.edit_mode;
        if !has_target
            || !ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            return false;
        }

        if has_menu {
            ctx.data_mut(|d| d.remove::<ActiveM3eMenu>(menu_mem_id));
        } else if account.popover_open {
            account.popover_open = false;
            account.manual_token_open = false;
            account.manual_token_input.clear();
            ctx.memory_mut(|m| {
                if let Some(focused) = m.focused() {
                    m.surrender_focus(focused);
                }
            });
        } else if self.focus_state.bg_popover_open {
            self.focus_state.bg_popover_open = false;
        } else if self.settings_open {
            self.settings_open = false;
        } else if self.focus_view_open || window_fullscreen {
            self.focus_view_open = false;
            if window_fullscreen {
                *out_toggle_fullscreen = true;
            }
        } else if self.queue_drawer_open {
            self.close_queue();
        } else if self.bento_state.edit_mode {
            self.bento_state.exit_edit_mode();
        }
        true
    }

    /// Jumps cleanly to a top-level M3E destination, closing Studio drawer and Focus View.
    pub fn jump_to_destination(&mut self, dest: M3eDestination) -> Option<NavDestination> {
        self.close_settings();
        self.close_focus();
        self.destination = dest;
        if dest != M3eDestination::Bento {
            self.bento_state.exit_edit_mode();
        }
        dest.to_nav()
    }

    /// Cycles forward/backward through `M3eDestination::TOP_TABS` (`Vibe`, `Home`, `Discover`, `Library`).
    pub fn cycle_top_tab(&mut self, delta: isize) -> Option<NavDestination> {
        let tabs = M3eDestination::TOP_TABS;
        let len = tabs.len() as isize;
        let cur = tabs
            .iter()
            .position(|&d| d == self.destination)
            .unwrap_or(0) as isize;
        let next = (cur + delta).rem_euclid(len) as usize;
        self.jump_to_destination(tabs[next])
    }

    #[inline]
    pub fn toggle_queue_drawer(&mut self) {
        let on_vibe = self.destination == M3eDestination::Bento;
        if self.focus_view_open {
            self.focus_state.up_next_open = !self.focus_state.up_next_open;
            self.queue_drawer_open = if on_vibe {
                false
            } else {
                self.focus_state.up_next_open
            };
            if self.queue_drawer_open {
                self.settings_open = false;
            }
            if self.focus_spring.value >= 0.999 {
                self.queue_drawer_spring
                    .snap(if self.queue_drawer_open { 1.0 } else { 0.0 });
            }
            return;
        }
        // Block Side Queue Drawer on Vibe because Vibe embeds the Up Next bento card.
        if on_vibe {
            self.queue_drawer_open = false;
            self.queue_drawer_spring.snap(0.0);
            return;
        }
        self.queue_drawer_open = !self.queue_drawer_open;
        self.focus_state
            .set_up_next_open_snapped(self.queue_drawer_open);
        if self.queue_drawer_open {
            self.settings_open = false;
        }
    }

    pub fn set_queue_shortcut_down(&mut self, down: bool) {
        self.queue_shortcut_down = down;
    }

    pub fn queue_shortcut_targets_vibe(&self, window_fullscreen: bool) -> bool {
        self.destination == M3eDestination::Bento && !self.focus_view_open && !window_fullscreen
    }

    #[inline]
    pub fn toggle_queue_in_context(&mut self, window_fullscreen: bool) {
        let on_vibe = self.destination == M3eDestination::Bento;
        if self.focus_view_open || window_fullscreen {
            self.focus_state.up_next_open = !self.focus_state.up_next_open;
            self.queue_drawer_open = if on_vibe {
                false
            } else {
                self.focus_state.up_next_open
            };
            if self.queue_drawer_open {
                self.settings_open = false;
            }
            if self.focus_spring.value >= 0.999 {
                self.queue_drawer_spring
                    .snap(if self.queue_drawer_open { 1.0 } else { 0.0 });
            }
        } else if on_vibe {
            self.bento_state.up_next_focus_requested = true;
        } else {
            self.toggle_queue_drawer();
        }
    }

    #[cfg(test)]
    #[inline]
    pub fn is_focus_open(&self) -> bool {
        self.focus_view_open
    }

    #[inline]
    pub fn close_focus(&mut self) {
        self.focus_view_open = false;
    }

    #[inline]
    pub fn toggle_focus(&mut self) {
        self.focus_view_open = !self.focus_view_open;
        if self.focus_view_open {
            self.focus_state
                .set_up_next_open_snapped(self.queue_drawer_open);
        }
    }

    #[cfg(test)]
    pub fn last_top_drag_rect(&self) -> Rect {
        self.last_top_drag_rect
    }

    #[cfg(test)]
    pub fn last_nav_pill_rect(&self) -> Rect {
        self.last_nav_pill_rect
    }

    pub fn search_pill_had_focus_last_frame(&self) -> bool {
        self.search_pill_had_focus_last_frame
    }

    #[cfg(test)]
    pub fn last_search_pill_rect(&self) -> Rect {
        self.last_search_pill_rect
    }

    #[cfg(test)]
    pub fn last_right_island_rect(&self) -> Rect {
        self.last_right_island_rect
    }

    #[cfg(test)]
    pub fn last_nav_indicator_rect(&self) -> Option<Rect> {
        self.last_nav_indicator_rect
    }

    pub fn set_listening_stats(&mut self, stats: bong::db::ListeningStatsSnapshot) {
        self.listening_stats = stats;
    }

    pub fn take_pending_drag_remove(&mut self) -> Option<(usize, u64)> {
        self.pending_drag_remove.take()
    }

    #[cfg(test)]
    pub fn last_account_btn_rect(&self) -> Option<Rect> {
        self.last_account_btn_rect
    }

    #[cfg(test)]
    pub fn focus_up_next_open(&self) -> bool {
        self.focus_state.up_next_open
    }

    #[cfg(test)]
    pub fn last_settings_drawer_rect(&self) -> Option<Rect> {
        self.last_settings_drawer_rect
    }

    #[cfg(test)]
    pub fn last_queue_drawer_rect(&self) -> Option<Rect> {
        self.last_queue_drawer_rect
    }

    #[cfg(test)]
    pub fn last_mini_dock_rect(&self) -> Option<Rect> {
        self.last_mini_dock_rect
    }

    #[cfg(test)]
    pub fn destination(&self) -> M3eDestination {
        self.destination
    }

    #[cfg(test)]
    pub(crate) fn set_destination(&mut self, dest: M3eDestination) {
        self.destination = dest;
    }

    pub fn release_wallpaper_buffers(&mut self) {
        self.wallpaper_state.release_buffers();
        self.wallpaper_gen = self.wallpaper_gen.wrapping_add(1);
        self.wallpaper_loading = false;
    }

    pub fn on_gpu_device_reset(&mut self) {
        self.release_wallpaper_buffers();
        self.last_applied_key = None;
    }

    pub fn needs_repaint(&self) -> bool {
        self.last_needs_repaint
    }

    pub fn playing_motion_active(&self) -> bool {
        self.playing_motion_active
    }

    pub fn disc_motion_active(&self) -> bool {
        self.disc_motion_active
    }

    fn sync_arrive_transition(&mut self, ctx: &egui::Context, detail_open: (bool, bool)) {
        let dest_changed = self.destination != self.last_dest;
        let detail_changed = detail_open != self.last_detail_open;
        if dest_changed || detail_changed {
            self.arrive_epoch = self.arrive_epoch.wrapping_add(1);
            let ui_time = ctx.input(|i| i.time) + self.arrive_epoch as f64 * 1e-6;
            crate::ui::arrive::page(ctx, ui_time);
            if dest_changed && self.destination == M3eDestination::Settings {
                self.settings_drawer_state.arrive_epoch =
                    self.settings_drawer_state.arrive_epoch.wrapping_add(1);
                self.settings_drawer_state.reset_scroll_next_frame = true;
            }
            if self.destination != M3eDestination::Settings {
                self.settings_drawer_state.recording_hotkey = None;
            }
            self.arrive_armed = true;
            self.last_dest = self.destination;
            self.last_detail_open = detail_open;
        }
    }

    pub fn clear_rgba(&self) -> [f32; 4] {
        let s = self.palette_cache.current().bg_base;
        [
            f32::from(s.r()) / 255.0,
            f32::from(s.g()) / 255.0,
            f32::from(s.b()) / 255.0,
            1.0,
        ]
    }

    fn sync_decor_morph_seed(&mut self, decor_seed: u64) -> bool {
        let previous = self.decor_curr_seed.replace(decor_seed);
        if let Some(previous) = previous.filter(|&seed| seed != decor_seed) {
            self.decor_prev_seed = Some(previous);
            self.decor_morph_spring.snap(0.0);
            self.decor_morph_spring.set_target(1.0);
            return true;
        }
        false
    }

    pub fn render_frame(
        &mut self,
        ctx: &egui::Context,
        classic: &mut ClassicShell,
        mut input: ClassicFrameInput<'_>,
    ) -> ClassicFrameOutput {
        let pass_nr = ctx.cumulative_pass_nr();
        let is_vibe_discard_rerun =
            self.discarded_vibe_pass.take() == Some(pass_nr.saturating_sub(1));
        let now = Instant::now();
        self.last_frame_at = now;
        let dt = frame_animation_dt(ctx);
        let wake_dt = ctx.input(|i| i.predicted_dt).clamp(0.001, 1.0 / 60.0);
        self.sync_decor_morph_seed(classic.appearance.m3e.block_decor_seed);
        let mut decor_repaint = if ctx.output(|o| o.num_completed_passes == 0) {
            self.decor_morph_spring.step(dt)
        } else {
            !self.decor_morph_spring.is_settled()
        };
        if !decor_repaint && self.decor_morph_spring.value >= 0.999 {
            self.decor_prev_seed = None;
        }

        crate::ui::arrive::begin_frame_with_speed(ctx, classic.appearance.anim_speed);
        crate::ui::classic::shelf::begin_frame(ctx);
        crate::ui::row_drag::begin_frame(ctx);
        crate::ui::classic::widgets::set_frame_download_status(
            ctx,
            std::sync::Arc::clone(&input.downloads.status_map),
        );

        let mut config_changed = false;

        // 1) Drain off-UI-thread wallpaper load & native picker events.
        while let Ok(ev) = self.wp_rx.try_recv() {
            match ev {
                WallpaperAsyncEvent::Loaded { gen, path, result } => {
                    if gen != self.wallpaper_gen {
                        continue;
                    }
                    self.wallpaper_loading = false;
                    match result {
                        Ok(wp) => {
                            let seed = wp.dominant_seed;
                            self.wallpaper_state.set_loaded(path, wp);
                            self.wallpaper_failed_path = None;
                            self.wallpaper_error = None;
                            if classic.appearance.m3e.cached_wallpaper_seed != Some(seed) {
                                classic.appearance.m3e.cached_wallpaper_seed = Some(seed);
                                config_changed = true;
                            }
                        }
                        Err(err) => {
                            self.wallpaper_failed_path = Some(path);
                            self.wallpaper_error = Some(map_wallpaper_error(&err));
                        }
                    }
                }
                WallpaperAsyncEvent::Picked { gen, path } => {
                    self.picker_in_flight = false;
                    if gen != self.picker_gen {
                        continue;
                    }
                    if let Some(pb) = path {
                        let path_str = pb.to_string_lossy().into_owned();
                        classic.appearance.m3e.wallpaper_path = Some(path_str.clone());
                        classic.appearance.m3e.wallpaper_enabled = true;
                        classic.appearance.m3e.cached_wallpaper_seed = None;
                        self.wallpaper_failed_path = None;
                        self.wallpaper_error = None;
                        self.wallpaper_state.clear();
                        config_changed = true;
                        if input.window_visible && !input.window_minimized {
                            self.spawn_wallpaper_load(ctx, path_str);
                        }
                    }
                }
            }
        }

        // Release wallpaper buffers when disabled or minimized/hidden.
        let desired_wp_path = classic.appearance.m3e.wallpaper_path.as_deref();
        if !classic.appearance.m3e.wallpaper_enabled
            || input.window_minimized
            || !input.window_visible
        {
            if self.wallpaper_state.has_buffers() || self.wallpaper_loading {
                self.release_wallpaper_buffers();
            }
        } else {
            if let Some(loaded_path) = self.wallpaper_state.source_path() {
                if desired_wp_path != Some(loaded_path) {
                    self.release_wallpaper_buffers();
                    self.wallpaper_failed_path = None;
                }
            }
            if let Some(path) = desired_wp_path {
                if !self.wallpaper_state.has_buffers()
                    && !self.wallpaper_loading
                    && !self.picker_in_flight
                    && self.wallpaper_failed_path.as_deref() != Some(path)
                {
                    self.spawn_wallpaper_load(ctx, path.to_string());
                }
            }
        }

        // 2) Resolve active track artwork, memoized seed & M3E Expressive palette.
        let is_dark = match classic.appearance.theme_mode {
            ThemeMode::Dark => true,
            ThemeMode::Light => false,
            ThemeMode::System => !classic.sys_light,
        };

        let display_track = input
            .state
            .active_track
            .as_ref()
            .or(input.state.loading_track.as_ref());
        let cover_url = display_track
            .and_then(|t| t.artwork_url.as_deref())
            .map(str::trim)
            .filter(|u| !u.is_empty());
        if let Some(u) = cover_url {
            let _ = input.artwork.get_or_request(ctx, u);
        }

        let (seed, active_preset) =
            self.resolve_seed_and_preset(classic, display_track, cover_url, input.artwork);
        let effective_scheme = if active_preset == Some(M3eColorPreset::Monochrome) {
            M3eColorScheme::Monochrome
        } else {
            classic.appearance.m3e.color_scheme
        };
        let cache_key = PaletteCacheKey {
            seed,
            preset: active_preset,
            scheme: effective_scheme,
            contrast: classic.appearance.m3e.contrast,
            is_dark,
        };
        let palette = *self.palette_cache.get_or_update(cache_key);

        if install_m3e_fonts(ctx, false, classic.appearance.m3e.font_pairing) {
            apply_m3e_style(ctx, &palette, is_dark);
            self.last_applied_key = Some(cache_key);
            ctx.request_repaint();
        }
        let target_zoom = classic.appearance.ui_zoom.clamp(0.8, 1.5);
        if (target_zoom - self.last_applied_zoom).abs() > 0.001 {
            ctx.set_zoom_factor(target_zoom);
            self.last_applied_zoom = target_zoom;
        }
        if self.last_applied_key != Some(cache_key) {
            apply_m3e_style(ctx, &palette, is_dark);
            self.last_applied_key = Some(cache_key);
        }

        let mut out = ClassicFrameOutput::default();
        let lang = classic.appearance.language;

        let entered_fullscreen = input.window_fullscreen && !self.last_window_fullscreen;
        self.last_window_fullscreen = input.window_fullscreen;
        let in_focus = self.focus_view_open || input.window_fullscreen;
        let motion = classic.appearance.m3e.motion_preset;
        self.focus_spring.set_spec(SpringSpec::focus_sheet(motion));
        if !self.focus_synced || entered_fullscreen {
            self.focus_synced = true;
            if input.window_fullscreen {
                self.focus_spring.snap(1.0);
                self.focus_state
                    .set_up_next_open_snapped(self.queue_drawer_open);
            }
        }
        self.focus_spring.set_target(if in_focus { 1.0 } else { 0.0 });
        let focus_spring_repaint = self.focus_spring.step_waking(dt, wake_dt);
        let focus_raw = self.focus_spring.value;
        let focus_t = focus_raw.clamp(0.0, 1.0);
        let focus_visible = in_focus || focus_t > 0.005;
        let was_focus_visible = self.was_focus_visible;
        if !was_focus_visible && focus_visible {
            self.focus_state
                .disc_motion
                .sync_on_reveal(display_track.map(|t| t.id));
        }
        self.was_focus_visible = focus_visible;

        if in_focus {
            input.account.popover_open = false;
            input.account.manual_token_open = false;
            input.account.manual_token_input.clear();
        }

        let show_bento = self.destination == M3eDestination::Bento
            && input.playlist_page.is_none()
            && input.artist_page.is_none();
        let initial_loading = !show_bento && is_m3e_page_initial_loading(self.destination, &input);
        let bg_loading = !show_bento
            && !initial_loading
            && is_m3e_background_loading(self.destination, &input);

        let focus_opaque = focus_t >= 0.999;

        // 3) Cached static M3E Backdrop on M3eLayer::Backdrop (gated off when opaque Focus covers viewport).
        let screen_rect = ctx.screen_rect();
        let mut backdrop_repaint = false;
        if !focus_opaque {
            let bg_painter = M3eLayer::Backdrop.painter(ctx);
            let mut paint_static_backdrop = |p: &egui::Painter| {
                backdrop_repaint |= self.backdrop_cache.paint_scaled(
                    ctx,
                    p,
                    screen_rect,
                    &palette,
                    classic.appearance.m3e.backdrop_preset,
                    classic.appearance.m3e.backdrop_seed,
                    focus_backdrop_zoom(focus_raw),
                    dt,
                );
            };
            if classic.appearance.m3e.wallpaper_enabled
                && input.window_visible
                && !input.window_minimized
            {
                if let Some(tex) = self.wallpaper_state.ensure_texture(ctx) {
                    bg_painter.rect_filled(screen_rect, CornerRadius::ZERO, palette.bg_base);
                    let uv = aspect_fill_uv(screen_rect.size(), tex.size_vec2());
                    bg_painter.image(tex.id(), screen_rect, uv, Color32::WHITE);
                    bg_painter.rect_filled(
                        screen_rect,
                        CornerRadius::ZERO,
                        unorm_black(classic.appearance.m3e.wallpaper_scrim),
                    );
                } else {
                    paint_static_backdrop(&bg_painter);
                }
            } else {
                paint_static_backdrop(&bg_painter);
            }
        }

        // The navigation can slide under Focus. The right-hand actions stay on WindowChrome.
        let bar_rect = Rect::from_min_size(screen_rect.min, vec2(screen_rect.width(), TOP_BAR_H));
        let (top_actions, mut top_nav_repaint) =
            self.prepare_top_actions(ctx, bar_rect, &input, lang, in_focus, bg_loading, dt);
        self.last_right_island_rect = top_actions.rect;
        if !focus_opaque {
            let top_resp = egui::TopBottomPanel::top("m3e_floating_top_bar")
                .exact_height(TOP_BAR_H)
                .show_separator_line(false)
                .frame(Frame::NONE)
                .show(ctx, |_| {});
            let top_rect = top_resp.response.rect;
            let top_layer = if focus_visible {
                top_resp.response.layer_id
            } else {
                M3eLayer::WindowChrome.layer_id()
            };
            let mut top_ui = egui::Ui::new(
                ctx.clone(),
                top_layer.id.with("m3e_top_navigation"),
                UiBuilder::new().layer_id(top_layer).max_rect(top_rect),
            );
            top_ui.set_clip_rect(top_rect);
            top_nav_repaint |= self.render_floating_top_bar(
                &mut top_ui,
                &palette,
                lang,
                dt,
                classic,
                &mut input,
                &top_actions,
                &mut config_changed,
                &mut out,
            );
        } else {
            self.search_pill_had_focus_last_frame = false;
            if classic.search_bar.suggestions_open || classic.search_bar.last_typed_at.is_some() {
                dismiss_search_suggestions(&mut classic.search_bar);
            }
        }
        top_nav_repaint |= self.render_top_actions(
            ctx,
            top_actions,
            &palette,
            lang,
            in_focus,
            classic,
            &mut input,
            &mut config_changed,
            &mut out,
        );
        // A Top Bar reroll starts at the old pose in this pass.
        decor_repaint |= self.sync_decor_morph_seed(classic.appearance.m3e.block_decor_seed);

        // 5) Reserve space for the Playbar below the main content.
        // All 4 styles render ONCE after `FocusSheet` in `M3eLayer::Playbar`.
        let show_bento_post_nav = self.destination == M3eDestination::Bento
            && input.playlist_page.is_none()
            && input.artist_page.is_none()
            && !out.view_actions.close_playlist_page
            && !out.view_actions.close_artist_page;
        let bar_style = classic.appearance.m3e.player_bar_style;
        let floating_bar = is_floating_player_bar(bar_style);
        let bar_panel_h = player_bar_panel_height(bar_style);
        let show_persistent_dock = !show_bento_post_nav;
        let vibe_attached_bar = show_bento_post_nav && focus_visible;
        let reserve_playbar_space = || {
            egui::TopBottomPanel::bottom("m3e_shared_player_bar")
                .exact_height(playbar_reserved_bottom_height(bar_style))
                .show_separator_line(false)
                .frame(Frame::NONE)
                .show(ctx, |_| {});
        };
        if show_persistent_dock && !floating_bar {
            reserve_playbar_space();
        }

        if in_focus {
            input.account.popover_open = false;
        }

        // 6) Non-modal Docked Queue Side Sheet rendered BEFORE CentralPanel so drag-to-queue
        //    `row_drag::receive` claims cross-list drops before source pages call `row_drag::carry`.
        //    Keep rendering underneath Focus while sliding (`focus_t < 0.999`); occlusion-cull once opaque.
        let (queue_drawer_repaint, queue_width_changed) = if show_bento_post_nav && !in_focus {
            self.queue_drawer_open = false;
            self.queue_drawer_spring.snap(0.0);
            self.last_queue_drawer_rect = None;
            (false, false)
        } else if focus_opaque {
            self.last_queue_drawer_rect = None;
            self.queue_drawer_spring
                .snap(if self.queue_drawer_open { 1.0 } else { 0.0 });
            (false, false)
        } else {
            self.render_global_queue_drawer(
                ctx,
                &palette,
                lang,
                is_dark,
                classic,
                dt,
                !in_focus,
                &mut input,
                &mut out.view_actions,
                &mut out.player_actions.open_external_url,
            )
        };
        config_changed |= queue_width_changed;
        if !self.queue_drawer_open && !in_focus {
            *input.row_drag = None;
        }

        let detail_open = (input.playlist_page.is_some(), input.artist_page.is_some());
        self.sync_arrive_transition(ctx, detail_open);

        let show_bento_now = self.destination == M3eDestination::Bento
            && input.playlist_page.is_none()
            && input.artist_page.is_none();
        let show_vibe_queue = show_bento_now
            && !in_focus
            && bento::up_next_card_visible(&classic.appearance.m3e);
        self.bento_state.set_up_next_keyboard_held(show_vibe_queue && self.queue_shortcut_down);
        if !show_vibe_queue {
            self.bento_state.set_up_next_pointer_held(false);
        }
        if !show_bento_now {
            self.bento_state.up_next_focus_requested = false;
        }

        // 6) Main Content Area: V8 Now Playing Bento OR Native M3E 5-Tab / Detail Pages.
        let mut bento_needs_repaint = false;
        let mut bento_playing_motion = false;
        let mut bento_hero_disc_visible = false;
        let mut page_hover_repaint = false;
        let mut coarse_clock_repaint: Option<std::time::Duration> = None;
        let mut full_settings_out: Option<M3eSettingsOutput> = None;
        if !focus_opaque {
            egui::CentralPanel::default()
                .frame(Frame::NONE)
                .show(ctx, |ui| {
                #[cfg(test)]
                {
                    self.last_central_panel_rect = Some(ui.max_rect());
                }
                if show_bento_now {
                    let bento_out = render_bento_canvas(
                        ui,
                        &mut classic.appearance.m3e,
                        &mut self.bento_state,
                        BentoRenderInput {
                            audio: input.state,
                            dsp: &classic.appearance.audio_dsp,
                            liked_ids: input.liked_ids,
                            liked_tracks: input.liked_tracks,
                            history: input.history,
                            home_feed: input.home_feed,
                            downloads: input.downloads,
                            listening_stats: &self.listening_stats,
                            window_visible_unminimized: input.window_visible
                                && !input.window_minimized,
                            artwork: input.artwork,
                            seek_wheel: input.seek_wheel,
                            volume_wheel: input.volume_wheel,
                            wheel_target_ms: classic.seek_latch.wheel_target_ms,
                            queue_drawer_open: self.queue_drawer_open,
                            palette: &palette,
                            lang,
                            is_dark,
                            arrive_active: self.arrive_armed,
                        },
                    );
                    bento_needs_repaint = bento_out.needs_repaint;
                    bento_playing_motion = bento_out.playing_motion_active;
                    bento_hero_disc_visible = bento_out.hero_disc_visible;
                    coarse_clock_repaint = bento_out.coarse_repaint_after;
                    config_changed |= bento_out.config_changed;
                    let prev_player = std::mem::take(&mut out.player_actions);
                    out.player_actions =
                        merge_player_actions(prev_player, bento_out.player_actions);
                    let prev_views = std::mem::take(&mut out.view_actions);
                    out.view_actions = merge_views_actions(prev_views, bento_out.view_actions);
                    out.win_actions.start_drag |= bento_out.win_actions.start_drag;
                    out.win_actions.toggle_maximize |= bento_out.win_actions.toggle_maximize;
                } else {
                    if self.last_queue_drawer_rect.is_some() {
                        // Leave breathing room between the page scrollbar and the docked sheet.
                        ui.set_max_width((ui.available_width() - 8.0).max(1.0));
                    }
                    let content_rect = ui.available_rect_before_wrap();
                    ui.set_clip_rect(content_rect.intersect(ui.clip_rect()));

                    let cur_view_key = classic.current_view_key(
                        input.explore_state,
                        input.search_state,
                        input.artist_page,
                        input.playlist_page,
                    );
                    if cur_view_key != classic.last_view_key {
                        classic.last_view_key = cur_view_key;
                        classic.pending_scroll_reset = true;
                        classic.tab_changed_this_frame = true;
                    }
                    let reset_scroll = std::mem::take(&mut classic.pending_scroll_reset);
                    let card_r = card_corner_radius(&classic.appearance.m3e);

                    let is_explore_or_library_tab = matches!(
                        self.destination,
                        M3eDestination::Explore | M3eDestination::Library
                    ) && input.playlist_page.is_none()
                        && input.artist_page.is_none();

                    if initial_loading && !is_explore_or_library_tab {
                        let skel_kind = if input.playlist_page.is_some()
                            || input.artist_page.is_some()
                        {
                            M3eSkeletonKind::Library
                        } else {
                            skeleton_kind_for(self.destination, input.explore_state.kind)
                        };
                        Frame::new()
                            .inner_margin(Margin::symmetric(22, 8))
                            .fill(Color32::TRANSPARENT)
                            .stroke(Stroke::NONE)
                            .show(ui, |ui| {
                                render_m3e_loading_skeleton(ui, skel_kind, &palette, card_r);
                            });
                    } else {
                        let (page_actions, hover_rep, tab_coarse) =
                            self.render_native_tab_view(
                                ui,
                                &palette,
                                lang,
                                is_dark,
                                seed,
                                classic,
                                &mut input,
                                card_r,
                                bar_panel_h,
                                dt,
                                reset_scroll,
                                &mut full_settings_out,
                                &mut out.player_actions.open_external_url,
                            );
                        page_hover_repaint = hover_rep;
                        coarse_clock_repaint = tab_coarse;
                        let prev_views = std::mem::take(&mut out.view_actions);
                        out.view_actions = merge_views_actions(prev_views, page_actions);
                    }
                }
            });
        }

        if let Some(wait) = coarse_clock_repaint {
            out.debounce_repaint = Some(match out.debounce_repaint {
                Some(prev) => prev.min(wait),
                None => wait,
            });
        }

        let mut dock_or_nav_toggled = false;
        let mut shared_bar_repaint = false;
        let mut back_to_vibe_clicked = false;
        let mut focus_sheet_repaint = false;
        let mut focus_toggled_from_sheet = false;
        let vibe_y_offset = if vibe_attached_bar {
            focus_unified_y_offset(screen_rect.height(), focus_t)
        } else {
            0.0
        };
        if focus_visible {
            let prev_focus_up_next = self.focus_state.up_next_open;
            let focus_album_palette = if classic.appearance.m3e.focus_bg_mode
                == bong::config::PlayerSurfaceBgMode::AlbumArtTonal
            {
                self.resolve_track_album_seed(display_track, cover_url, input.artwork)
                    .map(|art_seed| {
                        let art_key = PaletteCacheKey {
                            seed: art_seed,
                            preset: None,
                            scheme: M3eColorScheme::Expressive,
                            contrast: classic.appearance.m3e.contrast,
                            is_dark,
                        };
                        *self.focus_album_palette_cache.get_or_update(art_key)
                    })
            } else {
                None
            };
            let focus_out = render_focus_sheet_overlay(
                ctx,
                &palette,
                focus_album_palette.as_ref(),
                lang,
                is_dark,
                classic,
                dt,
                focus_raw,
                bar_panel_h,
                &mut self.focus_state,
                &mut input,
                &mut out,
            );
            focus_sheet_repaint = focus_out.needs_repaint;
            if let Some(updated_cfg) = focus_out.updated_m3e_config {
                classic.appearance.m3e = updated_cfg;
                decor_repaint |=
                    self.sync_decor_morph_seed(classic.appearance.m3e.block_decor_seed);
                config_changed = true;
            }
            if in_focus && self.focus_state.up_next_open != prev_focus_up_next {
                if show_bento_post_nav {
                    self.queue_drawer_open = false;
                } else {
                    self.queue_drawer_open = self.focus_state.up_next_open;
                }
                if self.queue_drawer_open {
                    self.settings_open = false;
                }
                if focus_opaque {
                    self.queue_drawer_spring
                        .snap(if self.queue_drawer_open { 1.0 } else { 0.0 });
                }
            }
            if focus_out.drag_remove_queue.is_some() {
                self.pending_drag_remove = focus_out.drag_remove_queue;
            }
            if focus_out.close_requested {
                self.focus_view_open = false;
                focus_toggled_from_sheet = true;
                if input.window_fullscreen {
                    out.win_actions.toggle_fullscreen = true;
                }
            }
        }

        if full_settings_out.is_some() {
            decor_repaint |= self.sync_decor_morph_seed(classic.appearance.m3e.block_decor_seed);
        }
        // Single unified Player Bar (`CleanDocked`, `ExpressiveDock`, `FloatingPill`, `SculptedWave`)
        // rendered strictly on `M3eLayer::Playbar` above `FocusSheet` across both Normal & Focus modes.
        let render_playbar = show_persistent_dock || vibe_attached_bar;
        if render_playbar {
            let base_rect = if floating_bar {
                compute_floating_playbar_rect(screen_rect, bar_style)
            } else {
                Rect::from_min_size(
                    pos2(screen_rect.left(), screen_rect.bottom() - SHARED_PLAYER_BAR_H),
                    vec2(screen_rect.width(), SHARED_PLAYER_BAR_H),
                )
            };
            let bar_rect = if vibe_attached_bar && !show_persistent_dock {
                base_rect.translate(vec2(0.0, vibe_y_offset))
            } else {
                base_rect
            };
            let visible_bar = bar_rect.intersect(screen_rect);
            if visible_bar.is_positive() {
                M3eLayer::Playbar
                    .fixed_area(ctx, bar_rect)
                    .show(ctx, |ui| {
                        ui.set_min_size(bar_rect.size());
                        ui.set_max_size(bar_rect.size());
                        ui.set_clip_rect(visible_bar);
                        let (bar_rep, go_vibe) = self.render_shared_player_bar(
                            ui,
                            bar_rect,
                            screen_rect.width(),
                            &palette,
                            lang,
                            classic,
                            dt,
                            in_focus,
                            &mut input,
                            &mut out.player_actions,
                            &mut out.view_actions,
                        );
                        shared_bar_repaint = bar_rep;
                        back_to_vibe_clicked = go_vibe;
                    });
                self.last_mini_dock_rect = Some(bar_rect);
            } else {
                self.last_mini_dock_rect = None;
            }
        } else {
            self.last_mini_dock_rect = None;
        }

        if in_focus && out.view_actions.open_artist_by_name.is_some() {
            self.focus_view_open = false;
            focus_toggled_from_sheet = true;
            if input.window_fullscreen {
                out.win_actions.toggle_fullscreen = true;
            }
            dock_or_nav_toggled = true;
        }
        if back_to_vibe_clicked {
            self.focus_view_open = false;
            if input.window_fullscreen {
                out.win_actions.toggle_fullscreen = true;
            }
            self.navigate_to(M3eDestination::Bento, classic, &input, &mut out);
            dock_or_nav_toggled = true;
        }

        if out.view_actions.go_search {
            self.destination = M3eDestination::Search;
            classic.nav = NavDestination::Search;
        }
        if out.submit_search_query.is_some() {
            self.destination = M3eDestination::Search;
            classic.nav = NavDestination::Search;
        }

        let q_toggle = std::mem::take(&mut out.player_actions.toggle_queue_drawer);
        let f_toggle = std::mem::take(&mut out.player_actions.toggle_now_playing);
        out.win_actions.toggle_mini_player |= out.player_actions.toggle_mini_player;
        if f_toggle && input.window_fullscreen {
            out.win_actions.toggle_fullscreen = true;
            self.focus_view_open = false;
            dock_or_nav_toggled = true;
        }
        let f_toggle_windowed = f_toggle && !input.window_fullscreen;
        if !is_vibe_discard_rerun && (q_toggle || f_toggle_windowed) {
            if q_toggle {
                if show_bento_now && !in_focus && !input.window_fullscreen {
                    // Side Queue Drawer is blocked on Vibe; keep toggle cleanly inactive/no-op.
                    self.queue_drawer_open = false;
                } else {
                    self.toggle_queue_in_context(input.window_fullscreen);
                }
            }
            if f_toggle_windowed {
                self.toggle_focus();
            }
            dock_or_nav_toggled = true;
            self.discarded_vibe_pass = Some(pass_nr);
            ctx.request_repaint();
            ctx.request_discard("m3e_vibe_panel_toggle");
        }

        // 7) Right Slide-In `M3E Studio` Inspector & SoundCloud Account Popover.
        let playbar_bottom_inset = self.last_mini_dock_rect.map_or(0.0, |bar_rect| {
            (screen_rect.bottom() - bar_rect.top()).max(0.0)
        });
        let drawer_bottom_inset = if self.last_mini_dock_rect.is_some() {
            playbar_bottom_inset + PLAYBAR_CONTENT_GAP_PX
        } else {
            10.0
        };
        let wp_err_str = self.wallpaper_error.map(|k| i18n::m3e_text(lang, k));
        let settings_out = render_m3e_settings_drawer(
            ctx,
            self.settings_open,
            &mut classic.appearance,
            &mut self.settings_drawer_state,
            M3eSettingsInput {
                palette: &palette,
                seed,
                lang,
                is_dark,
                edit_mode: self.bento_state.edit_mode,
                wallpaper_loading: self.wallpaper_loading,
                wallpaper_error: wp_err_str,
                top_inset: TOP_BAR_H,
                bottom_inset: drawer_bottom_inset,
                crossfade_ms: input.state.crossfade_ms,
                crossfade_style: input.state.crossfade_style,
                instant_pause: input.state.instant_pause,
            },
        );
        self.last_settings_drawer_rect = settings_out.drawer_rect;

        let popover_repaint = self.step_account_popover(input.account.popover_open, dt);
        if self.account_popover_spring.value > 0.005 || input.account.popover_open {
            self.render_m3e_account_popover(ctx, &palette, lang, &mut input, &mut out.view_actions);
        }
        // A popover action or an outside press can change the target after this frame's step.
        let popover_closed = self.account_popover_spring.target > 0.0 && !input.account.popover_open;

        out.toast_undo = crate::ui::classic::toast::render_m3e_toast(
            ctx,
            &classic.theme,
            &mut classic.toast,
            playbar_bottom_inset,
            now,
            crate::ui::classic::toast::M3eToastStyle {
                inverse_surface: palette.inverse_surface,
                inverse_on_surface: palette.inverse_on_surface,
                inverse_primary: palette.inverse_primary,
                layer: M3eLayer::Toast,
            },
        );

        self.apply_settings_drawer_output(
            ctx,
            lang,
            &settings_out,
            classic,
            &input,
            &mut out,
            &mut config_changed,
        );
        if let Some(ref full_out) = full_settings_out {
            self.apply_settings_drawer_output(
                ctx,
                lang,
                full_out,
                classic,
                &input,
                &mut out,
                &mut config_changed,
            );
        }

        // 8) Centralized Z-Order Stack + Edge Resize Hit Targets + <=60 Hz Paced Repaints.
        layers::enforce_m3e_layer_stack(ctx);
        self.sync_arrive_transition(ctx, detail_open);
        handle_edge_resize_hit_targets(ctx, input.window_maximized, &mut out.win_actions);

        self.disc_motion_active = input.state.is_playing
            && input.window_visible
            && !input.window_minimized
            && (focus_visible || (show_bento_now && bento_hero_disc_visible));
        self.playing_motion_active = (if show_bento_now {
            bento_playing_motion || input.state.is_playing
        } else {
            input.state.is_playing
        }) && !self.disc_motion_active
            && input.window_visible
            && !input.window_minimized;

        classic.arrive_active = crate::ui::arrive::is_active(ctx);
        classic.shelf_scroll_active = crate::ui::classic::shelf::is_active(ctx);
        classic.row_drag_active = crate::ui::row_drag::is_dragging(input.row_drag);

        // Studio's side drawer runs after both content and the Playbar have painted.
        // Start its morph at the next pass, before either surface reads the new seed.
        decor_repaint |= self.decor_curr_seed != Some(classic.appearance.m3e.block_decor_seed);
        if decor_repaint {
            ctx.request_repaint();
        }
        self.last_needs_repaint = top_nav_repaint
            || popover_repaint
            || popover_closed
            || backdrop_repaint
            || bento_needs_repaint
            || shared_bar_repaint
            || decor_repaint
            || focus_spring_repaint
            || focus_sheet_repaint
            || focus_toggled_from_sheet
            || page_hover_repaint
            || settings_out.needs_repaint
            || settings_out.open_full_settings
            || full_settings_out.as_ref().is_some_and(|o| o.needs_repaint)
            || queue_drawer_repaint
            || dock_or_nav_toggled
            || input.state.is_buffering
            || classic.arrive_active;

        out
    }

    fn resolve_track_album_seed(
        &mut self,
        display_track: Option<&Track>,
        cover_url: Option<&str>,
        artwork: &ArtworkCache,
    ) -> Option<[u8; 3]> {
        let track = display_track?;
        let url = cover_url?;
        if let Some((cached_id, ref cached_url, cached_seed)) = self.album_seed_cache {
            if cached_id == track.id && cached_url == url {
                return Some(cached_seed);
            }
        }
        let seed = super::decor_system::extract_cover_seed_from_artwork(artwork, url)?;
        self.album_seed_cache = Some((track.id, url.to_string(), seed));
        Some(seed)
    }

    fn resolve_seed_and_preset(
        &mut self,
        classic: &ClassicShell,
        display_track: Option<&Track>,
        cover_url: Option<&str>,
        artwork: &ArtworkCache,
    ) -> ([u8; 3], Option<M3eColorPreset>) {
        match classic.appearance.m3e.seed_source {
            M3eSeedSource::AlbumArt => {
                if let Some(seed) = self.resolve_track_album_seed(display_track, cover_url, artwork)
                {
                    return (seed, None);
                }
                let p = classic.appearance.m3e.color_preset;
                (p.seed_rgb(), Some(p))
            }
            M3eSeedSource::Preset => {
                let p = classic.appearance.m3e.color_preset;
                (p.seed_rgb(), Some(p))
            }
            M3eSeedSource::Wallpaper => (
                self.wallpaper_state
                    .dominant_seed()
                    .or(classic.appearance.m3e.cached_wallpaper_seed)
                    .unwrap_or(DEFAULT_M3E_SEED),
                None,
            ),
            M3eSeedSource::Custom => (
                parse_hex_rgb(&classic.appearance.m3e.custom_seed_hex).unwrap_or(DEFAULT_M3E_SEED),
                None,
            ),
        }
    }

    #[cfg(test)]
    fn resolve_seed(
        &mut self,
        classic: &ClassicShell,
        display_track: Option<&Track>,
        cover_url: Option<&str>,
        artwork: &ArtworkCache,
    ) -> [u8; 3] {
        self.resolve_seed_and_preset(classic, display_track, cover_url, artwork)
            .0
    }

    fn spawn_wallpaper_load(&mut self, ctx: &egui::Context, path: String) {
        self.wallpaper_gen = self.wallpaper_gen.wrapping_add(1);
        let gen = self.wallpaper_gen;
        self.wallpaper_loading = true;
        self.wallpaper_error = None;
        let tx = self.wp_tx.clone();
        let repaint_ctx = ctx.clone();
        if std::thread::Builder::new()
            .name("m3e-wallpaper-load".into())
            .spawn(move || {
                let result = wallpaper::load_wallpaper(Path::new(&path), DEFAULT_MAX_WALLPAPER_DIM);
                let _ = tx.send(WallpaperAsyncEvent::Loaded { gen, path, result });
                repaint_ctx.request_repaint();
            })
            .is_err()
        {
            self.wallpaper_loading = false;
            self.wallpaper_error = Some(M3eTextKey::WallpaperErrLoadFailed);
        }
    }

    fn spawn_wallpaper_picker(&mut self, ctx: &egui::Context, lang: AppLanguage) {
        if self.picker_in_flight {
            return;
        }
        self.picker_gen = self.picker_gen.wrapping_add(1);
        let gen = self.picker_gen;
        self.picker_in_flight = true;
        let tx = self.wp_tx.clone();
        let repaint_ctx = ctx.clone();
        if std::thread::Builder::new()
            .name("m3e-wallpaper-picker".into())
            .spawn(move || {
                let path = pick_wallpaper_file_native(lang);
                let _ = tx.send(WallpaperAsyncEvent::Picked { gen, path });
                repaint_ctx.request_repaint();
            })
            .is_err()
        {
            self.picker_in_flight = false;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_global_queue_drawer(
        &mut self,
        ctx: &egui::Context,
        palette: &M3ePalette,
        lang: AppLanguage,
        is_dark: bool,
        classic: &mut ClassicShell,
        dt: f32,
        allow_resize: bool,
        input: &mut ClassicFrameInput<'_>,
        actions: &mut ViewsActions,
        open_external_url: &mut Option<String>,
    ) -> (bool, bool) {
        if self.destination == M3eDestination::Bento
            && input.playlist_page.is_none()
            && input.artist_page.is_none()
        {
            self.queue_drawer_open = false;
            self.queue_drawer_spring.snap(0.0);
            self.last_queue_drawer_rect = None;
            return (false, false);
        }
        self.queue_drawer_spring.set_spec(SHEET_SLIDE);
        self.queue_drawer_spring
            .set_target(if self.queue_drawer_open { 1.0 } else { 0.0 });
        let wake_dt = ctx.input(|i| i.predicted_dt).clamp(0.001, 1.0 / 60.0);
        let is_animating = self.queue_drawer_spring.step_waking(dt, wake_dt);
        let q_raw = self.queue_drawer_spring.value.clamp(0.0, 1.08);
        if !self.queue_drawer_open && q_raw <= 0.01 && !is_animating {
            self.last_queue_drawer_rect = None;
            return (false, false);
        }

        let screen = ctx.screen_rect();
        let available = ctx.available_rect();
        let max_visible_w = (available.width() - 320.0).max(0.0);
        if max_visible_w < 1.0 || available.height() <= 0.0 {
            self.last_queue_drawer_rect = None;
            return (is_animating, false);
        }

        let drawer_w = crate::ui::classic::queue::clamp_queue_drawer_width(
            classic.appearance.queue_drawer_width,
            screen.width(),
        )
        .min(max_visible_w);
        let visible_w = (drawer_w * q_raw).clamp(1.0, max_visible_w);
        let mut body_repaint = false;
        let mut visible_sheet = Rect::NOTHING;
        let bar_style = classic.appearance.m3e.player_bar_style;

        egui::SidePanel::right("bong_m3e_queue_sheet")
            .resizable(false)
            .exact_width(visible_w)
            .show_separator_line(false)
            .frame(Frame::NONE)
            .show(ctx, |ui| {
                let mut panel_rect = ui.max_rect();
                if is_floating_player_bar(bar_style) {
                    // Keep Queue clear of the stationary floating Playbar.
                    panel_rect.max.y = panel_rect.max.y.min(
                        screen.bottom() - playbar_reserved_bottom_height(bar_style),
                    );
                }
                if !panel_rect.is_positive() {
                    return;
                }
                visible_sheet = panel_rect.intersect(screen);
                // Keep the full layout during reveal and give it the extra reserved width at the peak.
                let sheet_rect = Rect::from_min_size(
                    panel_rect.min,
                    vec2(drawer_w.max(panel_rect.width()), panel_rect.height()),
                );
                let bg_rect = Rect::from_min_max(
                    sheet_rect.min,
                    pos2(
                        (sheet_rect.right() + 24.0).max(screen.right() + 24.0),
                        sheet_rect.bottom(),
                    ),
                );
                let clip_rect = visible_sheet;
                ui.set_clip_rect(clip_rect);
                let drawer_radius = CornerRadius {
                    nw: 26,
                    sw: 26,
                    ne: 0,
                    se: 0,
                };
                ui.painter().rect_filled(bg_rect, drawer_radius, palette.surface_container_low);

                ui.scope_builder(
                    UiBuilder::new()
                        .id_salt("m3e_queue_sheet_inner")
                        .max_rect(sheet_rect)
                        .layout(Layout::top_down(Align::LEFT)),
                    |ui| {
                        ui.set_clip_rect(clip_rect);
                        let header_rect = Rect::from_min_size(
                            pos2(sheet_rect.left() + 16.0, sheet_rect.top() + 14.0),
                            vec2((sheet_rect.width() - 30.0).max(120.0), 34.0),
                        );
                        ui.scope_builder(
                            UiBuilder::new()
                                .id_salt("m3e_queue_sheet_header")
                                .max_rect(header_rect)
                                .layout(Layout::left_to_right(Align::Center)),
                            |ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "{} ({})",
                                        i18n::m3e_text(lang, M3eTextKey::QueueDrawer),
                                        input.state.queue.len()
                                    ))
                                    .font(font_semibold(ui.ctx(), 18.0))
                                    .color(palette.on_surface),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    let (close_r, close_resp) = ui.allocate_exact_size(
                                        vec2(32.0, 32.0),
                                        Sense::click(),
                                    );
                                    let close_resp =
                                        close_resp.on_hover_cursor(CursorIcon::PointingHand);
                                    ui.painter().circle_filled(
                                        close_r.center(),
                                        16.0,
                                        mix_rgb(
                                            palette.surface_container_high,
                                            palette.on_surface,
                                            m3e_state_layer_alpha(&close_resp),
                                        ),
                                    );
                                    vector::paint_icon(
                                        ui.painter(),
                                        IconKey::Close,
                                        close_r.center(),
                                        14.0,
                                        palette.on_surface,
                                    );
                                    if close_resp.clicked() {
                                        self.queue_drawer_open = false;
                                    }

                                    if !input.state.queue.is_empty() {
                                        let (clr_r, clr_resp) = ui.allocate_exact_size(
                                            vec2(32.0, 32.0),
                                            Sense::click(),
                                        );
                                        let clr_resp = clr_resp
                                            .on_hover_cursor(CursorIcon::PointingHand)
                                            .on_hover_text(i18n::m3e_text(
                                                lang,
                                                M3eTextKey::ClearQueue,
                                            ));
                                        if clr_resp.hovered() {
                                            ui.painter().circle_filled(
                                                clr_r.center(),
                                                16.0,
                                                palette.surface_container_high,
                                            );
                                        }
                                        vector::paint_icon(
                                            ui.painter(),
                                            IconKey::Trash,
                                            clr_r.center(),
                                            15.0,
                                            palette.on_surface_variant,
                                        );
                                        if clr_resp.clicked() {
                                            actions.clear_queue = true;
                                        }
                                    }
                                });
                            },
                        );

                        let body_rect = Rect::from_min_max(
                            pos2(sheet_rect.left() + 16.0, header_rect.bottom() + 8.0),
                            pos2(
                                (sheet_rect.right() - (14.0 - QUEUE_SCROLLBAR_GUTTER).max(4.0))
                                    .max(sheet_rect.left() + 80.0),
                                (sheet_rect.bottom() - 12.0).max(header_rect.bottom() + 8.0),
                            ),
                        );
                        ui.scope_builder(
                            UiBuilder::new()
                                .id_salt("m3e_queue_sheet_body")
                                .max_rect(body_rect)
                                .layout(Layout::top_down(Align::LEFT)),
                            |ui| {
                                let mut body_clip = body_rect;
                                body_clip.max.y += 2.0;
                                ui.set_clip_rect(body_clip.intersect(ui.clip_rect()));
                                body_repaint |= render_global_queue_body(
                                    ui,
                                    sheet_rect,
                                    drawer_radius,
                                    palette,
                                    lang,
                                    is_dark,
                                    classic,
                                    input,
                                    &mut self.queue_auto_vibe_switch,
                                    actions,
                                    &mut self.pending_drag_remove,
                                    open_external_url,
                                );
                            },
                        );
                    },
                );
            });

        self.last_queue_drawer_rect = visible_sheet.is_positive().then_some(visible_sheet);
        let width_changed = if allow_resize
            && self.queue_drawer_open
            && !is_animating
            && visible_sheet.is_positive()
        {
            crate::ui::classic::queue::handle_queue_left_edge_resize(
                ctx,
                &classic.theme,
                visible_sheet,
                &mut classic.appearance.queue_drawer_width,
                screen.width(),
            )
        } else {
            false
        };
        (is_animating || body_repaint, width_changed)
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_settings_drawer_output(
        &mut self,
        ctx: &egui::Context,
        lang: AppLanguage,
        settings_out: &crate::ui::m3e::settings::M3eSettingsOutput,
        classic: &mut ClassicShell,
        input: &ClassicFrameInput<'_>,
        out: &mut ClassicFrameOutput,
        config_changed: &mut bool,
    ) {
        *config_changed |= settings_out.config_changed;
        if settings_out.close_requested {
            self.settings_open = false;
        }
        if settings_out.open_full_settings {
            self.open_full_settings();
            if input.window_fullscreen {
                out.win_actions.toggle_fullscreen = true;
            }
            if input.playlist_page.is_some() {
                out.view_actions.close_playlist_page = true;
            }
            if input.artist_page.is_some() {
                out.view_actions.close_artist_page = true;
            }
        }
        if settings_out.toggle_edit_mode {
            self.bento_state.edit_mode = !self.bento_state.edit_mode;
            self.focus_view_open = false;
            self.destination = M3eDestination::Bento;
            if input.window_fullscreen {
                out.win_actions.toggle_fullscreen = true;
            }
            if input.playlist_page.is_some() {
                out.view_actions.close_playlist_page = true;
            }
            if input.artist_page.is_some() {
                out.view_actions.close_artist_page = true;
            }
        }
        if settings_out.pick_wallpaper {
            self.spawn_wallpaper_picker(ctx, lang);
        }
        if settings_out.clear_wallpaper {
            self.picker_gen = self.picker_gen.wrapping_add(1);
            self.wallpaper_gen = self.wallpaper_gen.wrapping_add(1);
            self.wallpaper_loading = false;
            self.wallpaper_failed_path = None;
            self.wallpaper_error = None;
            self.wallpaper_state.clear();
            classic.appearance.m3e.wallpaper_enabled = false;
            classic.appearance.m3e.wallpaper_path = None;
            classic.appearance.m3e.cached_wallpaper_seed = None;
            *config_changed = true;
        }
        if let Some(ms) = settings_out.set_crossfade_ms {
            out.view_actions.set_crossfade_ms = Some(ms);
        }
        if let Some(style) = settings_out.set_crossfade_style {
            out.view_actions.set_crossfade_style = Some(style);
        }
        if let Some(vol) = settings_out.set_volume {
            out.view_actions.set_volume = Some(vol);
        }
        if let Some(auto_radio) = settings_out.set_auto_radio_enabled {
            out.view_actions.set_auto_radio_enabled = Some(auto_radio);
        }
        if let Some(instant) = settings_out.set_instant_pause {
            out.view_actions.set_instant_pause = Some(instant);
        }
        if settings_out.save_dsp_config {
            out.view_actions.save_dsp_config = true;
        }
        if classic.theme.lang != classic.appearance.language {
            classic.theme.lang = classic.appearance.language;
        }

        let switched_to_classic =
            settings_out.switch_to_classic || classic.appearance.ui_family == UiFamily::Classic;
        if settings_out.switch_to_classic {
            classic.appearance.ui_family = UiFamily::Classic;
        }
        if switched_to_classic {
            self.release_wallpaper_buffers();
            self.settings_open = false;
            self.queue_drawer_open = false;
            self.focus_view_open = false;
            classic.sync_appearance(ctx, None, input.theme_preset, true);
        } else if *config_changed || out.view_actions.save_dsp_config {
            classic.save_config();
        }
    }

    fn vibe_edit_available(&self, input: &ClassicFrameInput<'_>) -> bool {
        self.destination == M3eDestination::Bento
            && !self.focus_view_open
            && !input.window_fullscreen
            && input.playlist_page.is_none()
            && input.artist_page.is_none()
            && !self.bento_state.edit_mode
    }

    #[allow(clippy::too_many_arguments)]
    fn prepare_top_actions(
        &mut self,
        ctx: &egui::Context,
        bar: Rect,
        input: &ClassicFrameInput<'_>,
        lang: AppLanguage,
        in_focus: bool,
        bg_loading: bool,
        dt: f32,
    ) -> (TopActionsLayout, bool) {
        let mut repaint = false;
        let mut reveal = |slot: &mut Option<Spring1D>, visible: bool| {
            let target = f32::from(visible);
            let spring = slot.get_or_insert_with(|| Spring1D::new(target, PANEL_SLIDE));
            spring.set_target(target);
            repaint |= spring.step(dt);
            spring.value.clamp(0.0, 1.0)
        };
        let edit_available = self.vibe_edit_available(input);
        let avatar = reveal(&mut self.avatar_spring, !in_focus);
        let edit = reveal(&mut self.vibe_edit_spring, edit_available);
        let mini_player = reveal(&mut self.mini_player_spring, in_focus);
        let settings = reveal(&mut self.settings_spring, !in_focus);
        let done_label = (!in_focus
            && self.bento_state.edit_mode
            && self.destination == M3eDestination::Bento
            && input.playlist_page.is_none()
            && input.artist_page.is_none())
        .then(|| i18n::m3e_text(lang, M3eTextKey::Done));
        let loader = bg_loading && !in_focus && done_label.is_none();
        let loader_width = if loader {
            24.0 + action_island::GAP
        } else {
            0.0
        };
        let done_width = done_label.map_or(0.0, |label| {
            let font = font_medium(ctx, 12.5);
            ctx.fonts(|fonts| fonts.layout_no_wrap(label.to_owned(), font, Color32::PLACEHOLDER))
                .size()
                .x
                + 26.0
                + action_island::GAP
        });
        let leading = loader_width
            + done_width
            + [avatar, edit, settings, mini_player]
                .into_iter()
                .map(action_island::slot_width)
                .sum::<f32>();
        (
            TopActionsLayout {
                rect: action_island::bounds(bar, leading),
                search_reserved_width: action_island::bounds(
                    bar,
                    loader_width + 3.0 * action_island::slot_width(1.0),
                )
                .width(),
                avatar,
                edit,
                mini_player,
                settings,
                loader,
                done_label,
            },
            repaint,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn render_top_actions(
        &mut self,
        ctx: &egui::Context,
        layout: TopActionsLayout,
        palette: &M3ePalette,
        lang: AppLanguage,
        in_focus: bool,
        classic: &mut ClassicShell,
        input: &mut ClassicFrameInput<'_>,
        config_changed: &mut bool,
        out: &mut ClassicFrameOutput,
    ) -> bool {
        let chrome = ActionIsland {
            lang,
            config: &classic.appearance.m3e,
            studio_open: self.settings_open,
            window_maximized: input.window_maximized,
            window_fullscreen: input.window_fullscreen,
        };
        let edit_enabled = self.vibe_edit_available(input);
        self.last_account_btn_rect = None;
        let mut done = None;
        let mut edit = None;
        let mut settings = None;
        let mut mini = None;
        let actions = M3eLayer::WindowChrome
            .fixed_area(ctx, layout.rect)
            .show(ctx, |ui| {
                chrome.render(ui, layout.rect, palette, &mut out.win_actions, |ui| {
                    if layout.loader {
                        let (rect, _) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::hover());
                        controls::m3e_buffer_loader(
                            ui.painter(),
                            rect.center(),
                            24.0,
                            true,
                            ui.input(|i| i.time),
                            palette,
                        );
                    }
                    if let Some(label) = layout.done_label {
                        done = Some(m3e_pill_action_button(
                            ui,
                            label,
                            true,
                            palette.primary,
                            palette.on_primary,
                            palette.surface_container_high,
                            palette.on_surface,
                            30.0,
                        ));
                    }
                    self.render_top_account(ui, palette, lang, layout.avatar, !in_focus, input);
                    edit = action_island::contextual_icon(
                        ui,
                        palette,
                        IconKey::BentoGrid,
                        layout.edit,
                        edit_enabled,
                        false,
                    )
                    .map(|resp| resp.on_hover_text(i18n::m3e_text(lang, M3eTextKey::EditAndPin)));
                    let settings_active = self.destination == M3eDestination::Settings
                        && input.playlist_page.is_none()
                        && input.artist_page.is_none();
                    settings = action_island::contextual_icon(
                        ui,
                        palette,
                        IconKey::Gear,
                        layout.settings,
                        !in_focus,
                        settings_active,
                    )
                    .map(|resp| {
                        resp.on_hover_text(format!(
                            "{} ({})",
                            i18n::tr(lang, "Cài đặt", "Settings"),
                            crate::ui::hotkeys::format_action_hotkey(
                                &chrome.config.hotkeys,
                                bong::config::HotkeyAction::OpenFullSettings,
                            ),
                        ))
                    });
                    mini = action_island::contextual_icon(
                        ui,
                        palette,
                        IconKey::MiniPlayer,
                        layout.mini_player,
                        in_focus,
                        false,
                    )
                    .map(|resp| {
                        resp.on_hover_text(i18n::tr(lang, "Trình phát thu nhỏ", "Mini Player"))
                    });
                })
            })
            .inner;

        #[cfg(test)]
        {
            self.last_done_btn_rect = done.as_ref().map(|response| response.rect);
            self.last_edit_btn_rect = edit.as_ref().map(|response| response.rect);
            self.last_settings_btn_rect = settings.as_ref().map(|response| response.rect);
            self.last_mini_btn_rect = mini.as_ref().map(|response| response.rect);
            self.last_studio_btn_rect = Some(actions.studio.rect);
            self.last_randomize_btn_rect = Some(actions.randomize.rect);
        }
        let mut repaint = false;
        if done.is_some_and(|response| response.clicked()) {
            self.bento_state.exit_edit_mode();
            repaint = true;
        }
        if edit.is_some_and(|response| response.clicked()) {
            self.bento_state.edit_mode = true;
            repaint = true;
        }
        if actions.studio.clicked() {
            self.toggle_settings();
            repaint = true;
        }
        if actions.randomize.clicked() {
            let config = &mut classic.appearance.m3e;
            trigger_m3e_randomize(config);
            if in_focus {
                config.focus_bg_mode = bong::config::PlayerSurfaceBgMode::AppBackdrop;
            }
            *config_changed = true;
            repaint = true;
        }
        if settings.is_some_and(|response| response.clicked()) {
            self.open_full_settings();
            self.navigate_to(M3eDestination::Settings, classic, input, out);
            repaint = true;
        }
        out.win_actions.toggle_mini_player |= mini.is_some_and(|response| response.clicked());
        repaint
    }

    fn render_top_account(
        &mut self,
        ui: &mut Ui,
        palette: &M3ePalette,
        lang: AppLanguage,
        reveal: f32,
        enabled: bool,
        input: &mut ClassicFrameInput<'_>,
    ) {
        let Some((acct_r, response)) =
            action_island::contextual_slot(ui, IconKey::UserSilhouette, reveal, enabled)
        else {
            return;
        };
        self.last_account_btn_rect = response.as_ref().map(|response| response.rect);
        let acct_resp = response.map(|resp| {
            if !input.account.popover_open && !resp.clicked() {
                let acct_tip = if let Some(ref prof) = input.account.profile {
                    if prof.permalink.trim().is_empty() {
                        prof.display_name().to_string()
                    } else {
                        format!("{} (@{})", prof.display_name(), prof.permalink)
                    }
                } else if input.account.is_signing_in || input.account.is_loading_profile {
                    i18n::tr(
                        lang,
                        "Đang đăng nhập SoundCloud...",
                        "Signing in to SoundCloud...",
                    )
                    .to_string()
                } else {
                    i18n::tr(lang, "Đăng nhập SoundCloud", "Sign in to SoundCloud").to_string()
                };
                resp.on_hover_text(acct_tip)
            } else {
                resp
            }
        });
        let avatar_url = input
            .account
            .profile
            .as_ref()
            .and_then(|p| p.avatar_url.as_deref())
            .filter(|u| !u.is_empty() && !u.contains("default_avatar"));
        let avatar_tex = avatar_url.and_then(|u| input.artwork.get_or_request(ui.ctx(), u));
        paint_m3e_account_avatar(
            ui.painter(),
            acct_r,
            input.account.profile.as_ref().map(|p| p.display_name()),
            avatar_tex,
            input.account.popover_open
                || acct_resp
                    .as_ref()
                    .is_some_and(|response| response.hovered()),
            reveal,
            palette,
        );
        if acct_resp.is_some_and(|response| response.clicked()) {
            input.account.popover_open = !input.account.popover_open;
            if input.account.popover_open {
                self.settings_open = false;
            } else {
                input.account.manual_token_open = false;
                input.account.manual_token_input.clear();
            }
            ui.ctx().request_repaint();
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_floating_top_bar(
        &mut self,
        ui: &mut egui::Ui,
        palette: &M3ePalette,
        lang: AppLanguage,
        dt: f32,
        classic: &mut ClassicShell,
        input: &mut ClassicFrameInput<'_>,
        top_actions: &TopActionsLayout,
        config_changed: &mut bool,
        out: &mut ClassicFrameOutput,
    ) -> bool {
        let mut needs_repaint = false;
        let screen = ui.ctx().screen_rect();
        let bar_rect = ui.max_rect();
        let panel_rect = Rect::from_min_max(
            pos2(screen.left().min(bar_rect.left()), screen.top().min(bar_rect.top())),
            pos2(
                screen.right().max(bar_rect.right()),
                (screen.top() + TOP_BAR_H).min(screen.bottom()).max(bar_rect.bottom()),
            ),
        );
        self.last_top_drag_rect = panel_rect;
        let bg_drag_resp = ui.interact(
            panel_rect,
            Id::new("m3e_top_bar_bg_drag"),
            Sense::click_and_drag(),
        );

        let island_fill = palette.surface_container_low;
        const ISLAND_H: f32 = action_island::HEIGHT;
        let island_top = bar_rect.center().y - ISLAND_H * 0.5;
        let pill_r = CornerRadius::same(21);
        let side_pad = action_island::SIDE_PAD;
        let gap = 10.0_f32;
        let motion = classic.appearance.m3e.motion_preset;
        let right_rect = top_actions.rect;

        // Replace the left navigation with the Bento edit controls.
        if top_actions.done_label.is_some() {
            let max_left_w = (right_rect.left() - gap - (bar_rect.left() + side_pad)).max(120.0);
            let hidden = bento::hidden_optional_widgets(&classic.appearance.m3e);
            let mut left_content_w = 24.0_f32;
            let edit_title = i18n::m3e_text(lang, M3eTextKey::EditAndPin);
            left_content_w += ui
                .painter()
                .layout_no_wrap(edit_title.to_string(), font_semibold(ui.ctx(), 13.0), palette.primary)
                .size()
                .x
                + 10.0;
            for &opt_id in &hidden {
                let lbl = format!("+ {}", i18n::m3e_text(lang, bento::widget_label_key_for_bar(opt_id)));
                left_content_w += ui
                    .painter()
                    .layout_no_wrap(lbl, font_medium(ui.ctx(), 12.5), palette.on_surface)
                    .size()
                    .x
                    + 26.0
                    + 6.0;
            }
            let reset_label = i18n::m3e_text(lang, M3eTextKey::ResetLayout);
            left_content_w += ui
                .painter()
                .layout_no_wrap(reset_label.to_string(), font_medium(ui.ctx(), 12.5), palette.on_surface)
                .size()
                .x
                + 26.0;
            let left_w = left_content_w.ceil().min(max_left_w);
            let left_rect = Rect::from_min_size(
                pos2(bar_rect.left() + side_pad, island_top),
                vec2(left_w, ISLAND_H),
            );

            self.last_search_pill_rect = Rect::NOTHING;
            self.last_nav_indicator_rect = None;
            let mut left_island_rect = left_rect;
            crate::ui::classic::queue::child_no_advance(
                ui,
                UiBuilder::new()
                    .id_salt("m3e_top_edit_left_island")
                    .max_rect(left_rect)
                    .layout(Layout::top_down(Align::LEFT)),
                |ui| {
                    ui.set_clip_rect(left_rect.intersect(ui.clip_rect()));
                    let resp = Frame::new()
                        .fill(island_fill)
                        .corner_radius(pill_r)
                        .inner_margin(Margin::symmetric(12, 5))
                        .show(ui, |ui| {
                            ui.allocate_ui_with_layout(
                                vec2((left_rect.width() - 24.0).max(20.0), 32.0),
                                Layout::left_to_right(Align::Center),
                                |ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    ui.label(
                                        RichText::new(edit_title)
                                            .font(font_semibold(ui.ctx(), 13.0))
                                            .color(palette.primary),
                                    );
                                    for &opt_id in &hidden {
                                        let lbl = format!(
                                            "+ {}",
                                            i18n::m3e_text(lang, bento::widget_label_key_for_bar(opt_id))
                                        );
                                        let (fill, on_fill) = if opt_id == bento::WIDGET_QUICK_PICKS {
                                            (palette.primary_container, palette.on_primary_container)
                                        } else {
                                            (palette.secondary_container, palette.on_secondary_container)
                                        };
                                        if m3e_pill_action_button(
                                            ui,
                                            &lbl,
                                            false,
                                            palette.primary,
                                            palette.on_primary,
                                            fill,
                                            on_fill,
                                            30.0,
                                        )
                                        .clicked()
                                        {
                                            bento::add_optional_widget(&mut classic.appearance.m3e, opt_id);
                                            *config_changed = true;
                                            needs_repaint = true;
                                        }
                                    }
                                    if m3e_pill_action_button(
                                        ui,
                                        reset_label,
                                        false,
                                        palette.primary,
                                        palette.on_primary,
                                        palette.surface_container_high,
                                        palette.on_surface,
                                        30.0,
                                    )
                                    .clicked()
                                    {
                                        bento::reset_default_bento_layout(&mut classic.appearance.m3e);
                                        *config_changed = true;
                                        needs_repaint = true;
                                    }
                                },
                            );
                        });
                    left_island_rect = resp.response.rect;
                    self.last_nav_pill_rect = left_island_rect;
                },
            );

            let pointer_in_edit_island = bg_drag_resp.interact_pointer_pos().is_some_and(|p| {
                left_island_rect.contains(p) || self.last_right_island_rect.contains(p)
            });
            if !pointer_in_edit_island {
                handle_drag_response(&bg_drag_resp, &mut out.win_actions);
            }
            return needs_repaint;
        }

        let brand_g = ui.painter().layout_no_wrap(
            "Bông".to_string(),
            font_display(ui.ctx(), 17.0),
            palette.on_surface,
        );
        let brand_w = (10.0 + 32.0 + 8.0 + brand_g.size().x + 8.0).ceil();

        let no_detail = input.playlist_page.is_none() && input.artist_page.is_none();
        let mut tab_widths = [38.0_f32; 4];
        let mut tabs_inner_w = 0.0_f32;
        for (idx, &dest) in M3eDestination::TOP_TABS.iter().enumerate() {
            let active = self.destination == dest && no_detail;
            needs_repaint |= self.nav_tab_states[idx].step(active, motion, dt);
            let t_col = self.nav_tab_states[idx].active_spring.value;
            let tw = m3e_nav_pill_tab_width(ui.ctx(), dest.label(lang), t_col);
            tab_widths[idx] = tw;
            tabs_inner_w += tw;
        }
        let nav_w = (2.0 * TOP_PILL_INSET + tabs_inner_w + 4.0 * 3.0).ceil();

        // Reserve the full normal width for search while the contextual slots animate.
        let remaining = (bar_rect.width() - side_pad * 2.0)
            - brand_w
            - nav_w
            - top_actions.search_reserved_width
            - gap * 3.0;

        let brand_rect = Rect::from_min_size(
            pos2(bar_rect.left() + side_pad, island_top),
            vec2(brand_w, ISLAND_H),
        );
        let center_min_x = brand_rect.right() + gap;
        let center_max_x = (right_rect.left() - gap).max(center_min_x);
        let nav_x = center_min_x;
        let nav_rect = Rect::from_min_size(
            pos2(nav_x, island_top),
            vec2(nav_w.min((center_max_x - nav_x).max(0.0)), ISLAND_H),
        );
        let search_left = nav_rect.right() + gap;
        let search_width = (center_max_x - search_left).min(SEARCH_MAX_W);
        let search_rect = if search_width >= ISLAND_H {
            Rect::from_min_size(pos2(search_left, island_top), vec2(search_width, ISLAND_H))
        } else {
            Rect::NOTHING
        };

        // 1) Left Brand Island: painted purely via `ui.painter()` (zero `Sense::hover()` or widget
        //    allocation) so dragging or double-clicking on `Bông` falls straight through to `bg_drag_resp`.
        {
            let painter = ui.painter().with_clip_rect(brand_rect.intersect(ui.clip_rect()));
            painter.rect_filled(brand_rect, pill_r, island_fill);
            let badge_center = pos2(brand_rect.left() + 5.0 + 16.0, brand_rect.center().y);
            painter.circle_filled(badge_center, 16.0, palette.primary);
            painter.text(
                badge_center,
                Align2::CENTER_CENTER,
                "B",
                font_display(ui.ctx(), 16.0),
                palette.on_primary,
            );
            painter.galley(
                pos2(
                    badge_center.x + 16.0 + 8.0,
                    brand_rect.center().y - brand_g.size().y * 0.5,
                ),
                brand_g,
                palette.on_surface,
            );
        }

        // 2a) Active-Expanded Navigation Pill (`m3e_top_nav_pill`, R_outer = 21, pad = 4 -> R_inner = 17).
        crate::ui::classic::queue::child_no_advance(
            ui,
            UiBuilder::new()
                .id_salt("m3e_top_nav_island")
                .max_rect(nav_rect)
                .layout(Layout::top_down(Align::LEFT)),
            |ui| {
                ui.set_clip_rect(nav_rect.intersect(ui.clip_rect()));
                ui.painter().rect_filled(nav_rect, pill_r, island_fill);
                let nav_inner = nav_rect.shrink(TOP_PILL_INSET);
                Frame::new()
                    .inner_margin(Margin::same(4))
                    .show(ui, |ui| {
                        ui.set_clip_rect(nav_inner.intersect(ui.clip_rect()));
                        let bg_shape_idx = ui.painter().add(egui::Shape::Noop);
                        let mut tab_rects = [Rect::NOTHING; 4];

                        ui.allocate_ui_with_layout(
                            vec2(nav_inner.width().max(0.0), nav_inner.height()),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                for (idx, &dest) in M3eDestination::TOP_TABS.iter().enumerate() {
                                    let active = self.destination == dest && no_detail;
                                    let t_col = self.nav_tab_states[idx].active_spring.value;
                                    let (ic_inactive, ic_active) = dest.nav_icons();
                                    let tip_action = match dest {
                                        M3eDestination::Bento => Some(bong::config::HotkeyAction::JumpToVibe),
                                        M3eDestination::Home => Some(bong::config::HotkeyAction::JumpToHome),
                                        M3eDestination::Explore => Some(bong::config::HotkeyAction::JumpToTab3),
                                        M3eDestination::Library => Some(bong::config::HotkeyAction::JumpToTab4),
                                        _ => None,
                                    };
                                    let tip = tip_action.map(|action| {
                                        format!(
                                            "{} ({})",
                                            dest.label(lang),
                                            crate::ui::hotkeys::format_action_hotkey(
                                                &classic.appearance.m3e.hotkeys,
                                                action,
                                            )
                                        )
                                    });
                                    let tab_resp = m3e_nav_pill_tab_label(
                                        ui,
                                        ic_inactive,
                                        ic_active,
                                        dest.label(lang),
                                        tip.as_deref(),
                                        active,
                                        t_col,
                                        palette,
                                    );
                                    tab_rects[idx] = tab_resp.rect;
                                    if tab_resp.clicked() {
                                        self.navigate_to(dest, classic, input, out);
                                        ui.ctx().request_repaint();
                                    }
                                }
                            },
                        );

                        let active_idx = if no_detail {
                            M3eDestination::TOP_TABS
                                .iter()
                                .position(|&d| d == self.destination)
                        } else {
                            None
                        };
                        let nav_origin_x = nav_rect.left();
                        let target_bounds = active_idx.map(|i| {
                            (
                                (tab_rects[i].left() - nav_origin_x).max(0.0),
                                (tab_rects[i].right() - nav_origin_x).max(0.0),
                            )
                        });
                        needs_repaint |= self.nav_indicator.step(target_bounds, motion, dt);

                        let ind_alpha = self.nav_indicator.alpha.value.clamp(0.0, 1.0);
                        if ind_alpha > 0.01 && nav_inner.is_positive() {
                            let min_x = nav_inner.left();
                            let max_x = nav_inner.right();
                            let ind_left = (nav_origin_x + self.nav_indicator.left.value)
                                .clamp(min_x, max_x);
                            let ind_right = (nav_origin_x + self.nav_indicator.right.value)
                                .clamp(ind_left, max_x);
                            let ind_rect = Rect::from_min_max(
                                pos2(ind_left, nav_inner.top()),
                                pos2(ind_right, nav_inner.bottom()),
                            );
                            if ind_rect.is_positive() {
                                self.last_nav_indicator_rect = Some(ind_rect);
                                ui.painter().set(
                                    bg_shape_idx,
                                    egui::Shape::rect_filled(
                                        ind_rect,
                                        CornerRadius::same(17),
                                        unorm_tint(palette.primary, ind_alpha),
                                    ),
                                );
                            } else {
                                self.last_nav_indicator_rect = None;
                            }
                        } else {
                            self.last_nav_indicator_rect = None;
                        }
                    });
                self.last_nav_pill_rect = nav_rect;
            },
        );

        // 2b) Persistent Global Search Pill.
        let search_bg = if self.destination == M3eDestination::Search {
            palette.secondary_container
        } else {
            palette.surface_container_high
        };
        let edit_id = Id::new(M3E_GLOBAL_SEARCH_EDIT_ID);
        let ctx = ui.ctx().clone();
        let mut edit = None;
        self.last_search_pill_rect = Rect::NOTHING;
        if remaining >= SEARCH_PILL_MIN_WIDTH && search_width >= SEARCH_PILL_MIN_WIDTH {
            let mut search_ui = ui.new_child(
                UiBuilder::new()
                    .id_salt("m3e_top_search_island")
                    .max_rect(search_rect)
                    .layout(Layout::top_down(Align::LEFT)),
            );
            search_ui.set_clip_rect(ui.clip_rect().intersect(search_rect));
            let (rect, output) = render_search_pill(
                &mut search_ui,
                search_rect,
                palette,
                lang,
                [island_fill, search_bg],
                &mut classic.search_bar,
                edit_id,
            );
            self.last_search_pill_rect = rect;
            edit = Some(output);
        } else {
            if search_rect.is_positive() {
                self.last_search_pill_rect = search_rect;
                let button = ui
                    .interact(search_rect, edit_id.with("compact"), Sense::click())
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(i18n::m3e_text(lang, M3eTextKey::GlobalSearchHint));
                ui.painter().rect_filled(search_rect, pill_r, island_fill);
                ui.painter().rect_filled(
                    search_rect.shrink(TOP_PILL_INSET),
                    CornerRadius::same(17),
                    if button.hovered() {
                        palette.surface_container_highest
                    } else {
                        search_bg
                    },
                );
                vector::paint_icon(
                    ui.painter(),
                    IconKey::Search,
                    search_rect.center(),
                    18.0,
                    palette.on_surface_variant,
                );
                if button.clicked() {
                    classic.search_bar.focus_requested = true;
                }
            }
            if classic.search_bar.focus_requested || ctx.memory(|m| m.has_focus(edit_id)) {
                let width = 240.0_f32.min(bar_rect.width());
                let anchor = if search_rect.is_positive() {
                    search_rect.left()
                } else {
                    nav_rect.left()
                };
                let anchor = pos2(
                    anchor.min(bar_rect.right() - width),
                    bar_rect.bottom() + 4.0,
                );
                let bounds = Rect::from_min_size(anchor, vec2(width, 42.0));
                let (rect, output) = M3eLayer::PopoverAndMenu
                    .fixed_area(&ctx, bounds)
                    .show(&ctx, |ui| {
                        render_search_pill(
                            ui,
                            bounds,
                            palette,
                            lang,
                            [island_fill, search_bg],
                            &mut classic.search_bar,
                            edit_id,
                        )
                    })
                    .inner;
                self.last_search_pill_rect = rect;
                edit = Some(output);
            }
        }

        let search = &mut classic.search_bar;
        if std::mem::take(&mut self.search_escape_dismissed) {
            dismiss_search_suggestions(search);
        }
        let editor_visible = edit.is_some();
        let mut submitted = edit.flatten();
        if editor_visible {
            if submitted.is_none() && search.suggestions_open && !search.suggestions.is_empty() {
                submitted = render_search_suggestions(
                    &ctx,
                    palette,
                    self.last_search_pill_rect,
                    search,
                    &mut self.suggestion_labels,
                );
                if submitted.is_some() {
                    ctx.memory_mut(|m| m.request_focus(edit_id));
                }
            } else if self.search_pill_had_focus_last_frame
                && ctx.input(|i| {
                    i.pointer.any_pressed()
                        && i.pointer
                            .interact_pos()
                            .is_some_and(|p| !self.last_search_pill_rect.contains(p))
                })
            {
                dismiss_search_suggestions(search);
            }
            if let Some(typed_at) = search.last_typed_at {
                out.debounce_repaint = Some(
                    Duration::from_millis(SEARCH_DEBOUNCE_MS).saturating_sub(typed_at.elapsed()),
                );
            }
        } else if search.suggestions_open || search.last_typed_at.is_some() {
            dismiss_search_suggestions(search);
        }
        if let Some(query) = submitted {
            search.query_input.clone_from(&query);
            dismiss_search_suggestions(search);
            self.navigate_to(M3eDestination::Search, classic, input, out);
            out.submit_search_query = Some(query);
        }
        self.search_pill_had_focus_last_frame = ctx.memory(|m| m.has_focus(edit_id));

        let press_origin = ctx.input(|i| i.pointer.press_origin())
            .or_else(|| bg_drag_resp.interact_pointer_pos());
        let pointer_in_interactive_island = press_origin.is_some_and(|p| {
            self.last_nav_pill_rect.contains(p)
                || (self.last_search_pill_rect.is_positive()
                    && self.last_search_pill_rect.contains(p))
                || self.last_right_island_rect.contains(p)
        });
        if !pointer_in_interactive_island {
            handle_drag_response(&bg_drag_resp, &mut out.win_actions);
        }

        needs_repaint
    }

    fn navigate_to(
        &mut self,
        dest: M3eDestination,
        classic: &mut ClassicShell,
        input: &ClassicFrameInput<'_>,
        out: &mut ClassicFrameOutput,
    ) {
        self.destination = dest;
        if dest != M3eDestination::Bento && self.bento_state.edit_mode {
            self.bento_state.exit_edit_mode();
        }
        if let Some(nav) = dest.to_nav() {
            classic.nav = nav;
            classic.pending_scroll_reset = true;
            classic.tab_changed_this_frame = true;
            out.nav_switched = Some(nav);
        } else {
            if input.playlist_page.is_some() {
                out.view_actions.close_playlist_page = true;
            }
            if input.artist_page.is_some() {
                out.view_actions.close_artist_page = true;
            }
        }
    }

    /// Anchors the connected track actions beside the measured title and artist.
    pub(super) fn docked_bar_like_rect(
        text_left: f32,
        text_w: f32,
        left_right: f32,
        mid_y: f32,
        has_more: bool,
    ) -> (Rect, f32) {
        let count = if has_more { 2.0 } else { 1.0 };
        let gap = if has_more {
            controls::CONNECTED_ACTION_GAP
        } else {
            0.0
        };
        let action_size = if left_right - text_left < 116.0 { 30.0 } else { 40.0 };
        let cluster_w = action_size * count + gap;
        let like_left = (text_left + text_w + 12.0).min(left_right - cluster_w - 4.0);
        let like_rect = Rect::from_min_size(
            pos2(like_left, mid_y - action_size * 0.5),
            Vec2::splat(action_size),
        );
        let text_max_w = (like_left - 8.0 - text_left).max(0.0);
        (like_rect, text_max_w)
    }

    #[allow(clippy::too_many_arguments)]
    fn render_shared_player_bar(
        &mut self,
        ui: &mut egui::Ui,
        bar_rect: Rect,
        host_avail_w: f32,
        palette: &M3ePalette,
        lang: AppLanguage,
        classic: &ClassicShell,
        dt: f32,
        in_focus: bool,
        input: &mut ClassicFrameInput<'_>,
        player_actions: &mut PlayerBarActions,
        view_actions: &mut ViewsActions,
    ) -> (bool, bool) {
        let mut needs_repaint = false;
        let mut back_to_vibe_clicked = false;
        let track = input
            .state
            .active_track
            .as_ref()
            .or(input.state.loading_track.as_ref());
        let queue_selected = if in_focus {
            self.focus_state.up_next_open
        } else if self.destination == M3eDestination::Bento {
            false
        } else {
            self.queue_drawer_open
        };
        let motion = classic.appearance.m3e.motion_preset;

        let bar_style = classic.appearance.m3e.player_bar_style;
        let split_target = playbar_split_target(bar_style, host_avail_w, bar_rect.width());
        if !self.shared_player_bar.synced {
            self.shared_player_bar.split_t.snap(split_target);
            self.shared_player_bar.synced = true;
            self.shared_player_bar
                .shuffle_btn
                .morph_spring
                .snap(if input.state.shuffle_enabled { 1.0 } else { 0.0 });
            self.shared_player_bar
                .repeat_btn
                .morph_spring
                .snap(if input.state.repeat_mode != RepeatMode::Off { 1.0 } else { 0.0 });
            self.shared_player_bar
                .mini_player_btn
                .morph_spring
                .snap(0.0);
            self.shared_player_bar
                .queue_btn
                .morph_spring
                .snap(if queue_selected { 1.0 } else { 0.0 });
            self.shared_player_bar
                .vibe_btn
                .morph_spring
                .snap(0.0);
        }

        self.shared_player_bar
            .thumb_hover_spring
            .set_spec(FAST_EFFECTS);
        self.shared_player_bar
            .thumb_hover_spring
            .set_target(if self.shared_player_bar.thumb_hovered {
                1.0
            } else {
                0.0
            });
        needs_repaint |= self.shared_player_bar.thumb_hover_spring.step(dt);

        self.shared_player_bar.split_t.set_target(split_target);
        needs_repaint |= self.shared_player_bar.split_t.step(dt);
        let split_t = if bar_style == M3ePlayerBarStyle::ExpressiveDock {
            self.shared_player_bar.split_t.value.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if bar_style == M3ePlayerBarStyle::SculptedWave && input.state.is_playing {
            self.shared_player_bar.wave_breath_phase =
                (self.shared_player_bar.wave_breath_phase + dt * 2.1).rem_euclid(std::f32::consts::TAU);
        }
        let _ = ui.allocate_rect(bar_rect, Sense::hover());

        let bar_fill = playbar_surface(palette, ui.visuals().dark_mode);
        let (bar_corner_r, pad_x) = match bar_style {
            M3ePlayerBarStyle::ExpressiveDock => (CornerRadius::same(28), 16.0_f32),
            M3ePlayerBarStyle::FloatingPill => (
                CornerRadius::same((bar_rect.height() * 0.5).round().clamp(28.0, 44.0) as u8),
                22.0,
            ),
            M3ePlayerBarStyle::SculptedWave => (CornerRadius::same(28), 22.0),
            M3ePlayerBarStyle::CleanDocked => (CornerRadius::ZERO, 16.0),
        };
        let pad_x = if bar_corner_r == CornerRadius::ZERO {
            pad_x
        } else {
            pad_x.max(controls::optical_safe_pad_x(f32::from(bar_corner_r.nw)))
        };
        let show_back_to_vibe = self.destination != M3eDestination::Bento
            || input.playlist_page.is_some()
            || input.artist_page.is_some();
        let narrow_right_w = if show_back_to_vibe { 144.0 } else { 96.0 };
        let (left_rect, center_rect, right_rect) =
            playbar_wings(bar_rect, pad_x, narrow_right_w, split_t);
        let wave = (bar_style == M3ePlayerBarStyle::SculptedWave).then(|| {
            shapes::SculptedPlaybarCacheKey::new(
                bar_rect.size(), input.state.is_playing, self.shared_player_bar.wave_breath_phase,
            )
        });
        let islands = if split_t > 0.0 {
            let seam = left_rect.right() + pad_x * split_t;
            let (track, transport, track_r, transport_r) =
                playbar_islands(bar_rect, seam, split_t, bar_corner_r);
            ui.painter().rect_filled(track, track_r, bar_fill);
            ui.painter().rect_filled(transport, transport_r, bar_fill);
            let bridge = playbar_bridge(track, transport, split_t);
            if bridge.is_positive() {
                ui.painter().rect_filled(bridge, track_r.ne, bar_fill);
            }
            Some((track, transport, track_r, transport_r))
        } else {
            if let Some(wave) = wave {
                shapes::paint_sculpted_wave_playbar(ui.painter(), bar_rect, bar_fill, wave);
            } else {
                ui.painter().rect_filled(bar_rect, bar_corner_r, bar_fill);
            }
            None
        };

        use bong::config::M3eBlockDecorLevel;
        let decor_alpha = match (classic.appearance.m3e.block_decor_level, ui.visuals().dark_mode) {
            (M3eBlockDecorLevel::Off, _) => 0.0,
            (M3eBlockDecorLevel::Subtle, true) => 0.055,
            (M3eBlockDecorLevel::Expressive, true) => 0.085,
            (M3eBlockDecorLevel::Subtle, false) => 0.105,
            (M3eBlockDecorLevel::Expressive, false) => 0.165,
        };
        if decor_alpha > 0.0 {
            let decor_seed = self
                .decor_curr_seed
                .unwrap_or(classic.appearance.m3e.block_decor_seed);
            let decor_prev = self.decor_prev_seed;
            let decor_t = self.decor_morph_spring.value.clamp(0.0, 1.0);
            if let Some((track, transport, track_r, transport_r)) = islands {
                let curr = super::decor_system::resolve_playbar_decor(bar_rect, decor_seed);
                let prev = decor_prev
                    .filter(|&ps| ps != decor_seed && decor_t < 0.999)
                    .map(|ps| super::decor_system::resolve_playbar_decor(bar_rect, ps));
                let paint_one = |island: Rect, rounding, idx: usize| {
                    let c_center = pos2(
                        egui::lerp(
                            curr[idx].rect.center().x
                                ..=island.left() + island.width() * (0.28 + 0.44 * idx as f32),
                            split_t,
                        ),
                        curr[idx].rect.center().y,
                    );
                    let mut c = curr[idx];
                    c.rect = Rect::from_center_size(c_center, c.rect.size());
                    if let Some(p_arr) = prev {
                        let p_center = pos2(
                            egui::lerp(
                                p_arr[idx].rect.center().x
                                    ..=island.left() + island.width() * (0.28 + 0.44 * idx as f32),
                                split_t,
                            ),
                            p_arr[idx].rect.center().y,
                        );
                        let mut p = p_arr[idx];
                        p.rect = Rect::from_center_size(p_center, p.rect.size());
                        super::decor_system::paint_morphed_block_decor(
                            ui.painter(),
                            island,
                            rounding,
                            p,
                            c,
                            decor_t,
                            palette.primary,
                            decor_alpha,
                        );
                    } else {
                        super::decor_system::paint_resolved_block_decor(
                            ui.painter(),
                            island,
                            rounding,
                            c,
                            palette.primary,
                            decor_alpha,
                        );
                    }
                };
                paint_one(track, track_r, 0);
                paint_one(transport, transport_r, 1);
            } else if let Some(wave) = wave {
                super::decor_system::paint_sculpted_playbar_decor(
                    ui.painter(),
                    bar_rect,
                    wave,
                    decor_prev,
                    decor_seed,
                    decor_t,
                    palette.primary,
                    decor_alpha,
                );
            } else {
                super::decor_system::paint_playbar_decor_morphed(
                    ui.painter(),
                    bar_rect,
                    bar_corner_r,
                    decor_prev,
                    decor_seed,
                    decor_t,
                    palette.primary,
                    decor_alpha,
                );
            }
        }

        ui.scope_builder(
            UiBuilder::new()
                .id_salt("m3e_shared_player_bar_inner")
                .max_rect(bar_rect),
            |ui| {
                ui.set_clip_rect(bar_rect.intersect(ui.clip_rect()));
                let wing_top = bar_rect.top();
                let wing_h = bar_rect.height().max(60.0);
                let bar_w = bar_rect.width();
                let mid_y = wing_top + wing_h * 0.5;
                let show_vol = bar_w >= PLAYBAR_VOLUME_MIN_W;

                // Register background click-to-toggle Focus View BEFORE child zones so transport,
                // seekbar, volume, Like, More, Shuffle, Repeat, Queue, and Back-to-Vibe win hit-testing.
                let bg_toggle_clicked = if let Some((ti, tr, ..)) = islands {
                    let r1 = ui
                        .interact(ti, ui.id().with("m3e_shared_bar_bg_toggle_l"), Sense::click())
                        .on_hover_cursor(CursorIcon::PointingHand);
                    let r2 = ui
                        .interact(tr, ui.id().with("m3e_shared_bar_bg_toggle_r"), Sense::click())
                        .on_hover_cursor(CursorIcon::PointingHand);
                    let bridge_clicked = split_t < 1.0
                        && ui.interact(
                            playbar_bridge(ti, tr, split_t),
                            ui.id().with("m3e_shared_bar_bg_toggle_bridge"),
                            Sense::click(),
                        ).on_hover_cursor(CursorIcon::PointingHand).clicked();
                    r1.clicked() || r2.clicked() || bridge_clicked
                } else {
                    ui.interact(
                        bar_rect,
                        ui.id().with("m3e_shared_bar_bg_toggle"),
                        Sense::click(),
                    )
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
                };
                let mut child_clicked = false;

                // Left zone: [52x52 Artwork] + 12 px + [Title/Artist] + anchored [40x40 Like on mid_y].
                ui.scope_builder(
                    UiBuilder::new()
                        .id_salt("m3e_shared_bar_left")
                        .max_rect(left_rect),
                    |ui| {
                        ui.set_clip_rect(left_rect.expand(6.0).intersect(bar_rect.intersect(ui.clip_rect())));
                        let thumb_rect = Rect::from_min_size(
                            pos2(left_rect.left(), mid_y - 26.0),
                            vec2(52.0, 52.0),
                        );
                        let thumb_resp = ui.interact(
                            thumb_rect,
                            ui.id().with("m3e_shared_bar_thumb"),
                            Sense::click(),
                        );
                        let now_thumb_hovered = ui.rect_contains_pointer(thumb_rect);
                        if now_thumb_hovered != self.shared_player_bar.thumb_hovered {
                            self.shared_player_bar.thumb_hovered = now_thumb_hovered;
                            needs_repaint = true;
                        }
                        let tex_id = track
                            .as_ref()
                            .and_then(|t| t.artwork_url.as_deref())
                            .and_then(|u| input.artwork.get_or_request(ui.ctx(), u));
                        let hover_t =
                            self.shared_player_bar.thumb_hover_spring.value.clamp(0.0, 1.0);
                        let scale = 1.0 + 0.06 * hover_t;
                        let draw_rect =
                            Rect::from_center_size(thumb_rect.center(), thumb_rect.size() * scale);
                        let target_shape = playbar_hover_shape_for_track(track.as_ref().map(|t| t.id));
                        if hover_t <= 0.002 {
                            shapes::paint_rounded_artwork(
                                ui.painter(),
                                draw_rect,
                                CornerRadius::same(10),
                                tex_id,
                                palette.secondary_container,
                                Color32::WHITE,
                            );
                        } else if target_shape == shapes::M3eShapeKind::Circle {
                            let r = (10.0 + 16.0 * hover_t).round().clamp(10.0, 26.0) as u8;
                            shapes::paint_rounded_artwork(
                                ui.painter(),
                                draw_rect,
                                CornerRadius::same(r),
                                tex_id,
                                palette.secondary_container,
                                Color32::WHITE,
                            );
                        } else {
                            let poly = shapes::morph_shapes(
                                shapes::playbar_rest_rounded_rect_polygon(),
                                target_shape.polygon(),
                                hover_t,
                            );
                            shapes::paint_morphed_artwork(
                                ui.painter(),
                                draw_rect,
                                &poly,
                                tex_id,
                                palette.secondary_container,
                                Color32::WHITE,
                            );
                        }
                        if tex_id.is_none() {
                            vector::paint_icon(
                                ui.painter(),
                                IconKey::MusicNote,
                                draw_rect.center(),
                                20.0,
                                palette.on_secondary_container,
                            );
                        }
                        if input.state.is_buffering {
                            controls::m3e_buffer_loader(
                                ui.painter(),
                                thumb_rect.center(),
                                26.0,
                                true,
                                ui.input(|i| i.time),
                                palette,
                            );
                        }
                        let thumb_resp = thumb_resp.on_hover_cursor(CursorIcon::PointingHand);
                        if thumb_resp.hovered() {
                            let tip = format!(
                                "{} ({})",
                                i18n::m3e_text(
                                    lang,
                                    if in_focus {
                                        M3eTextKey::CollapseFocus
                                    } else {
                                        M3eTextKey::FocusView
                                    },
                                ),
                                crate::ui::hotkeys::format_action_hotkey(
                                    &classic.appearance.m3e.hotkeys,
                                    bong::config::HotkeyAction::ToggleFocusView,
                                )
                            );
                            controls::m3e_upward_tooltip(ui.ctx(), thumb_rect, &tip, palette);
                        }
                        if thumb_resp.clicked()
                        {
                            child_clicked = true;
                            player_actions.toggle_now_playing = true;
                        }

                        let title_text = track
                            .as_ref()
                            .map(|t| t.title.as_str())
                            .unwrap_or_else(|| i18n::m3e_text(lang, M3eTextKey::NoTrackPlaying));
                        let artist_text = track.as_ref().map(|t| t.artist.as_str()).unwrap_or("");
                        let title_font = font_semibold(ui.ctx(), 14.0);
                        let artist_font = font_body(ui.ctx(), 12.0);
                        let measured_title_w = ui
                            .painter()
                            .layout_no_wrap(
                                title_text.to_string(),
                                title_font.clone(),
                                palette.on_surface,
                            )
                            .size()
                            .x;
                        let measured_artist_w = if artist_text.is_empty() {
                            0.0
                        } else {
                            ui.painter()
                                .layout_no_wrap(
                                    artist_text.to_string(),
                                    artist_font.clone(),
                                    palette.on_surface_variant,
                                )
                                .size()
                                .x
                        };
                        let text_left = thumb_rect.right() + 12.0;
                        let (like_rect, text_max_w) = Self::docked_bar_like_rect(
                            text_left,
                            measured_title_w.max(measured_artist_w),
                            left_rect.right(),
                            mid_y,
                            track.is_some(),
                        );
                        let text_rect = Rect::from_center_size(
                            pos2(text_left + text_max_w * 0.5, mid_y),
                            vec2(text_max_w, 38.0),
                        );
                        ui.scope_builder(
                            UiBuilder::new()
                                .id_salt("m3e_shared_bar_text")
                                .max_rect(text_rect)
                                .layout(Layout::top_down(Align::Min)),
                            |ui| {
                                ui.set_clip_rect(text_rect.intersect(ui.clip_rect()));
                                ui.set_max_width(text_max_w);
                                ui.spacing_mut().item_spacing.y = 2.0;
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(title_text)
                                            .font(title_font)
                                            .color(palette.on_surface),
                                    )
                                    .truncate()
                                    .selectable(false),
                                );
                                if !artist_text.is_empty() {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(artist_text)
                                                .font(artist_font)
                                                .color(palette.on_surface_variant),
                                        )
                                        .truncate()
                                        .selectable(false),
                                    );
                                }
                            },
                        );

                        child_clicked |= render_m3e_track_actions(
                            ui,
                            like_rect,
                            track,
                            18.0,
                            palette,
                            lang,
                            input.liked_ids,
                            input.downloads,
                            player_actions,
                            view_actions,
                        );
                    },
                );

                // Center zone (mathematically centered on bar_rect.center().x):
                // Sculpted Wave uses a compact transport and timestamped seek stack.
                ui.scope_builder(
                    UiBuilder::new()
                        .id_salt("m3e_shared_bar_center")
                        .max_rect(center_rect),
                    |ui| {
                        ui.set_clip_rect(center_rect.intersect(ui.clip_rect()));
                        let (top_row_rect, seek_row_rect) = playbar_center_rows(bar_rect, center_rect, bar_style);
                        ui.scope_builder(
                            UiBuilder::new()
                                .id_salt("m3e_shared_bar_transport_row")
                                .max_rect(top_row_rect),
                            |ui| {
                                let play_size = top_row_rect.height();
                                let row_w = (200.0 + play_size).min(top_row_rect.width());
                                let side_pad = ((top_row_rect.width() - row_w) * 0.5).max(0.0);
                                ui.horizontal_centered(|ui| {
                                    ui.spacing_mut().item_spacing.x = 10.0;
                                    if side_pad > 0.0 {
                                        ui.add_space(side_pad);
                                    }

                                    let (shuf_r, shuf_rep) = m3e_squircle_icon_button(
                                        ui,
                                        input.state.shuffle_enabled,
                                        vec2(40.0, 40.0),
                                        palette,
                                        motion,
                                        &mut self.shared_player_bar.shuffle_btn,
                                        |painter, r, fg| {
                                            vector::paint_icon(
                                                painter,
                                                IconKey::Shuffle,
                                                r.center(),
                                                18.0,
                                                fg,
                                            );
                                        },
                                    );
                                    needs_repaint |= shuf_rep;
                                    if shuf_r.clicked() {
                                        child_clicked = true;
                                        player_actions.toggle_shuffle = true;
                                    }

                                    let (prev_r, prev_resp) =
                                        ui.allocate_exact_size(vec2(40.0, 40.0), Sense::click());
                                    let prev_resp =
                                        prev_resp.on_hover_cursor(CursorIcon::PointingHand);
                                    let prev_alpha = m3e_state_layer_alpha(&prev_resp);
                                    if prev_alpha > 0.0 {
                                        ui.painter().circle_filled(
                                            prev_r.center(),
                                            20.0,
                                            unorm_tint(palette.on_surface, prev_alpha),
                                        );
                                    }
                                    vector::paint_icon(
                                        ui.painter(),
                                        IconKey::Prev,
                                        prev_r.center(),
                                        18.0,
                                        palette.on_surface,
                                    );
                                    if prev_resp.clicked() {
                                        child_clicked = true;
                                        player_actions.prev = true;
                                    }

                                    let (play_resp, play_rep) = if is_floating_player_bar(bar_style) {
                                        controls::m3e_pill_play_button(
                                            ui,
                                            input.state.is_playing,
                                            vec2(play_size, play_size),
                                            palette,
                                            motion,
                                            &mut self.shared_player_bar.play_btn,
                                        )
                                    } else {
                                        m3e_morph_play_button(
                                            ui,
                                            input.state.is_playing,
                                            vec2(44.0, 44.0),
                                            palette,
                                            motion,
                                            &mut self.shared_player_bar.play_btn,
                                        )
                                    };
                                    needs_repaint |= play_rep;
                                    if play_resp.clicked() {
                                        child_clicked = true;
                                        player_actions.toggle_pause = true;
                                    }

                                    let (next_r, next_resp) =
                                        ui.allocate_exact_size(vec2(40.0, 40.0), Sense::click());
                                    let next_resp =
                                        next_resp.on_hover_cursor(CursorIcon::PointingHand);
                                    let next_alpha = m3e_state_layer_alpha(&next_resp);
                                    if next_alpha > 0.0 {
                                        ui.painter().circle_filled(
                                            next_r.center(),
                                            20.0,
                                            unorm_tint(palette.on_surface, next_alpha),
                                        );
                                    }
                                    vector::paint_icon(
                                        ui.painter(),
                                        IconKey::Next,
                                        next_r.center(),
                                        18.0,
                                        palette.on_surface,
                                    );
                                    if next_resp.clicked() {
                                        child_clicked = true;
                                        player_actions.next = true;
                                    }

                                    let repeat_on = input.state.repeat_mode != RepeatMode::Off;
                                    let repeat_icon = match input.state.repeat_mode {
                                        RepeatMode::One => IconKey::RepeatOne,
                                        RepeatMode::Off | RepeatMode::All => IconKey::Repeat,
                                    };
                                    let (rep_r, rep_anim) = m3e_squircle_icon_button(
                                        ui,
                                        repeat_on,
                                        vec2(40.0, 40.0),
                                        palette,
                                        motion,
                                        &mut self.shared_player_bar.repeat_btn,
                                        |painter, r, fg| {
                                            vector::paint_icon(
                                                painter,
                                                repeat_icon,
                                                r.center(),
                                                18.0,
                                                fg,
                                            );
                                        },
                                    );
                                    needs_repaint |= rep_anim;
                                    if rep_r.hovered() {
                                        controls::m3e_upward_tooltip(
                                            ui.ctx(),
                                            rep_r.rect,
                                            i18n::m3e_text(lang, M3eTextKey::Repeat),
                                            palette,
                                        );
                                    }
                                    if rep_r.clicked() {
                                        child_clicked = true;
                                        player_actions.cycle_repeat = true;
                                    }
                                });
                            },
                        );

                        ui.scope_builder(
                            UiBuilder::new()
                                .id_salt("m3e_shared_bar_seek_row")
                                .max_rect(seek_row_rect),
                            |ui| {
                                let dur_ms = input
                                    .state
                                    .duration_ms
                                    .max(track.as_ref().map_or(0, |t| t.duration_ms));
                                let pos_ms = classic
                                    .seek_latch
                                    .wheel_target_ms
                                    .unwrap_or(input.state.position_ms)
                                    .min(dur_ms.max(input.state.position_ms));
                                needs_repaint |= m3e_seekbar_with_timestamps(
                                    ui,
                                    pos_ms,
                                    dur_ms,
                                    input.state.is_playing,
                                    palette,
                                    motion,
                                    &mut self.shared_player_bar.seekbar,
                                    input.seek_wheel,
                                    player_actions,
                                );
                            },
                        );
                    },
                );

                // Right zone: [Speaker + Volume Slider] [Mini Player] [Queue] [Back to Vibe?].
                let right_inner = Rect::from_center_size(
                    right_rect.center(),
                    vec2(right_rect.width(), 40.0),
                );
                ui.scope_builder(
                    UiBuilder::new()
                        .id_salt("m3e_shared_bar_right")
                        .max_rect(right_inner),
                    |ui| {
                        ui.set_clip_rect(right_inner.intersect(ui.clip_rect()));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 7.0;

                            if show_back_to_vibe {
                                let (vibe_r, vibe_rep) = m3e_squircle_icon_button(
                                    ui,
                                    false,
                                    vec2(40.0, 40.0),
                                    palette,
                                    motion,
                                    &mut self.shared_player_bar.vibe_btn,
                                    |painter, r, fg| {
                                        vector::paint_icon(
                                            painter,
                                            IconKey::MusicNote,
                                            r.center(),
                                            18.0,
                                            fg,
                                        );
                                    },
                                );
                                needs_repaint |= vibe_rep;
                                if vibe_r.hovered() {
                                    let tip = format!(
                                        "{} ({})",
                                        i18n::tr(lang, "Về Vibe", "Back to Vibe"),
                                        crate::ui::hotkeys::format_action_hotkey(
                                            &classic.appearance.m3e.hotkeys,
                                            bong::config::HotkeyAction::JumpToVibe,
                                        )
                                    );
                                    controls::m3e_upward_tooltip(ui.ctx(), vibe_r.rect, &tip, palette);
                                }
                                if vibe_r.clicked() {
                                    child_clicked = true;
                                    back_to_vibe_clicked = true;
                                }
                            }

                            let (q_r, q_rep) = m3e_squircle_icon_button(
                                ui,
                                queue_selected,
                                vec2(40.0, 40.0),
                                palette,
                                motion,
                                &mut self.shared_player_bar.queue_btn,
                                |painter, r, fg| {
                                    vector::paint_icon(
                                        painter,
                                        IconKey::UpNext,
                                        r.center(),
                                        18.0,
                                        fg,
                                    );
                                },
                            );
                            needs_repaint |= q_rep;
                            if q_r.hovered() {
                                let tip = format!(
                                    "{} ({})",
                                    i18n::m3e_text(
                                        lang,
                                        if in_focus {
                                            M3eTextKey::WidgetUpNext
                                        } else {
                                            M3eTextKey::QueueDrawer
                                        },
                                    ),
                                    crate::ui::hotkeys::format_action_hotkey(
                                        &classic.appearance.m3e.hotkeys,
                                        bong::config::HotkeyAction::ToggleQueue,
                                    )
                                );
                                controls::m3e_upward_tooltip(ui.ctx(), q_r.rect, &tip, palette);
                            }
                            if q_r.clicked() {
                                child_clicked = true;
                                player_actions.toggle_queue_drawer = true;
                            }

                            let (mini_r, mini_rep) = m3e_squircle_icon_button(
                                ui,
                                false,
                                Vec2::splat(36.0),
                                palette,
                                motion,
                                &mut self.shared_player_bar.mini_player_btn,
                                |painter, r, fg| {
                                    vector::paint_icon(
                                        painter,
                                        IconKey::MiniPlayer,
                                        r.center(),
                                        18.0,
                                        fg,
                                    );
                                },
                            );
                            needs_repaint |= mini_rep;
                            if mini_r.hovered() {
                                let tip = format!(
                                    "{} ({})",
                                    i18n::tr(lang, "Trình phát thu nhỏ", "Mini Player"),
                                    crate::ui::hotkeys::format_action_hotkey(
                                        &classic.appearance.m3e.hotkeys,
                                        bong::config::HotkeyAction::ToggleMiniPlayer,
                                    )
                                );
                                controls::m3e_upward_tooltip(ui.ctx(), mini_r.rect, &tip, palette);
                            }
                            if mini_r.clicked() {
                                child_clicked = true;
                                player_actions.toggle_mini_player = true;
                            }

                            #[cfg(test)]
                            {
                                self.last_playbar_right_inner_rect = Some(right_inner);
                                self.last_volume_slider_rect = None;
                            }
                            if show_vol {
                                let (next_vol, _vol_rect) = m3e_pill_volume_slider_fit(
                                    ui,
                                    input.state.volume,
                                    palette,
                                    ui.available_width(),
                                    Some(input.volume_wheel),
                                );
                                #[cfg(test)]
                                {
                                    self.last_volume_slider_rect = Some(_vol_rect);
                                }
                                if let Some(next_vol) = next_vol {
                                    child_clicked = true;
                                    player_actions.set_volume = Some(next_vol);
                                }
                            }
                        });
                    },
                );

                let interactive_taken = child_clicked
                    || player_actions.toggle_now_playing
                    || player_actions.toggle_queue_drawer
                    || player_actions.toggle_mini_player
                    || player_actions.toggle_pause
                    || player_actions.prev
                    || player_actions.next
                    || player_actions.toggle_shuffle
                    || player_actions.cycle_repeat
                    || player_actions.toggle_like_track.is_some()
                    || player_actions.seek_commit_ms.is_some()
                    || player_actions.seek_preview_ms.is_some()
                    || player_actions.set_volume.is_some();
                if bg_toggle_clicked && !interactive_taken {
                    player_actions.toggle_now_playing = true;
                }
            });

        (needs_repaint, back_to_vibe_clicked)
    }

    #[allow(clippy::too_many_arguments)]
    fn render_native_tab_view(
        &mut self,
        ui: &mut egui::Ui,
        palette: &M3ePalette,
        lang: AppLanguage,
        is_dark: bool,
        seed: [u8; 3],
        classic: &mut ClassicShell,
        input: &mut ClassicFrameInput<'_>,
        card_r: CornerRadius,
        bar_panel_h: f32,
        dt: f32,
        reset_scroll: bool,
        full_settings_out: &mut Option<M3eSettingsOutput>,
        open_external_url: &mut Option<String>,
    ) -> (ViewsActions, bool, Option<Duration>) {
        let mut actions = ViewsActions::default();
        let mut hover_repaint = false;
        let mut coarse_repaint = None;
        let motion = classic.appearance.m3e.motion_preset;
        let queue_open = self.queue_drawer_open;

        if let Some(playlist_page) = input.playlist_page {
            render_playlist_detail_view(
                ui,
                palette,
                lang,
                is_dark,
                card_r,
                playlist_page,
                classic,
                input,
                queue_open,
                reset_scroll,
                &mut actions,
                open_external_url,
            );
            return (actions, hover_repaint, coarse_repaint);
        }

        if let Some(artist_page) = input.artist_page {
            render_artist_detail_view(
                ui,
                palette,
                lang,
                is_dark,
                card_r,
                artist_page,
                classic,
                input,
                queue_open,
                reset_scroll,
                &mut actions,
                open_external_url,
            );
            return (actions, hover_repaint, coarse_repaint);
        }

        match self.destination {
            M3eDestination::Bento | M3eDestination::Home => {
                let (rep, home_coarse) = render_home_tab(
                    ui,
                    palette,
                    lang,
                    is_dark,
                    card_r,
                    motion,
                    dt,
                    classic,
                    queue_open,
                    reset_scroll,
                    &mut self.home_hover_tiles,
                    &mut self.home_shuffle_hover,
                    &mut self.home_cache,
                    input,
                    &mut actions,
                    open_external_url,
                );
                hover_repaint |= rep;
                coarse_repaint = home_coarse;
            }
            M3eDestination::Explore => {
                hover_repaint |= render_explore_tab(
                    ui,
                    palette,
                    lang,
                    is_dark,
                    card_r,
                    motion,
                    classic,
                    queue_open,
                    reset_scroll,
                    &mut self.explore_kind_group,
                    &mut self.explore_genre_group,
                    input,
                    &mut actions,
                    open_external_url,
                );
            }
            M3eDestination::Search => {
                hover_repaint |= render_search_tab(
                    ui,
                    palette,
                    lang,
                    is_dark,
                    card_r,
                    self.decor_prev_seed
                        .map(|ps| (ps, self.decor_morph_spring.value)),
                    classic,
                    queue_open,
                    reset_scroll,
                    &mut self.search_tab_group,
                    input,
                    &mut actions,
                    open_external_url,
                );
            }
            M3eDestination::Library => {
                hover_repaint |= render_library_tab(
                    ui,
                    palette,
                    lang,
                    is_dark,
                    card_r,
                    classic,
                    queue_open,
                    reset_scroll,
                    &mut self.library_tab_group,
                    &mut self.library_tracks,
                    input,
                    &mut actions,
                    open_external_url,
                );
            }
            M3eDestination::Settings => {
                let wp_err_str = self.wallpaper_error.map(|k| i18n::m3e_text(lang, k));
                let full_out = render_m3e_full_settings_view(
                    ui,
                    &mut classic.appearance,
                    &mut self.settings_drawer_state,
                    M3eSettingsInput {
                        palette,
                        seed,
                        lang,
                        is_dark,
                        edit_mode: self.bento_state.edit_mode,
                        wallpaper_loading: self.wallpaper_loading,
                        wallpaper_error: wp_err_str,
                        top_inset: TOP_BAR_H,
                        bottom_inset: bar_panel_h,
                        crossfade_ms: input.state.crossfade_ms,
                        crossfade_style: input.state.crossfade_style,
                        instant_pause: input.state.instant_pause,
                    },
                    Some(M3eFullSettingsExtras {
                        volume: input.state.volume,
                        auto_radio_enabled: input.state.auto_radio_enabled,
                        generation_id: input.state.generation_id,
                        active_voices: input.state.active_voices,
                        ram: input.ram,
                        gpu_adapter_name: input.gpu_adapter_name,
                        storage: Some((
                            input.cache_storage,
                            input.data_dir,
                            &mut classic.cache_status,
                        )),
                        downloads: Some(input.downloads),
                        account: Some(input.account),
                        actions: &mut actions,
                    }),
                );
                hover_repaint |= full_out.needs_repaint;
                *full_settings_out = Some(full_out);
            }
        }

        (actions, hover_repaint, coarse_repaint)
    }

    fn step_account_popover(&mut self, open: bool, dt: f32) -> bool {
        self.account_popover_spring.set_target(f32::from(open));
        self.account_popover_spring.step(dt)
    }

    fn render_m3e_account_popover(
        &self,
        ctx: &egui::Context,
        palette: &M3ePalette,
        lang: AppLanguage,
        input: &mut ClassicFrameInput<'_>,
        actions: &mut ViewsActions,
    ) {
        let screen = ctx.screen_rect();
        let open = input.account.popover_open;
        let t = self.account_popover_spring.value;
        let alpha = t.clamp(0.0, 1.0);
        let y_offset = (1.0 - t) * -8.0;
        let scale = egui::lerp(0.96..=1.0, t);
        let pop_w = 316.0_f32.min((screen.width() - 24.0).max(1.0));
        let anchor_rect = self.last_account_btn_rect.unwrap_or_else(|| {
            Rect::from_min_size(
                pos2(self.last_right_island_rect.right() - 38.0, self.last_right_island_rect.center().y - 15.0),
                vec2(30.0, 30.0),
            )
        });
        let pop_x = (anchor_rect.center().x - pop_w * 0.5)
            .clamp(screen.left() + 12.0, (screen.right() - pop_w - 12.0).max(screen.left() + 12.0));
        let pop_y = self.last_right_island_rect.bottom() + 8.0;
        let outer_r = 22.0_f32;
        let inner_pad = 16_i8;
        let button_r = CornerRadius::same(17);

        let pop_bounds = Rect::from_min_size(
            pos2(pop_x, pop_y),
            vec2(pop_w, (screen.bottom() - pop_y - 12.0).max(220.0)),
        );
        let area = M3eLayer::PopoverAndMenu
            .area_with(Id::new("bong_m3e_account_popover"))
            .movable(false)
            .interactable(open)
            .fade_in(false)
            .fixed_pos(pop_bounds.min)
            .default_width(pop_w)
            .constrain_to(pop_bounds);
        let pivot = vec2(anchor_rect.center().x.clamp(pop_x, pop_x + pop_w), pop_y);
        let transform = egui::emath::TSTransform::new(
            pivot * (1.0 - scale) + vec2(0.0, y_offset),
            scale,
        );
        ctx.set_transform_layer(area.layer(), transform);

        let resp = area
            .show(ctx, |ui| {
                ui.multiply_opacity(alpha);
                ui.set_min_width(pop_w);
                ui.set_max_width(pop_w);
                Frame::new()
                    .fill(palette.surface_container_high)
                    .corner_radius(CornerRadius::same(outer_r.round() as u8))
                    .stroke(Stroke::NONE)
                    .inner_margin(Margin::same(inner_pad))
                    .show(ui, |ui| {
                        ui.set_width((pop_w - f32::from(inner_pad) * 2.0).max(200.0));
                        ui.spacing_mut().item_spacing.y = 10.0;

                        if let Some(prof) = input.account.profile.clone() {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 12.0;
                                let (av_r, _) =
                                    ui.allocate_exact_size(vec2(44.0, 44.0), Sense::hover());
                                let av_tex = prof
                                    .avatar_url
                                    .as_deref()
                                    .filter(|u| !u.is_empty() && !u.contains("default_avatar"))
                                    .and_then(|u| input.artwork.get_or_request(ui.ctx(), u));
                                paint_m3e_account_avatar(
                                    ui.painter(),
                                    av_r,
                                    Some(prof.display_name()),
                                    av_tex,
                                    false,
                                    1.0,
                                    palette,
                                );
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 2.0;
                                    ui.label(
                                        RichText::new(prof.display_name())
                                            .font(font_semibold(ui.ctx(), 15.0))
                                            .color(palette.on_surface),
                                    );
                                    if !prof.permalink.trim().is_empty() {
                                        ui.label(
                                            RichText::new(format!("@{}", prof.permalink))
                                                .font(font_body(ui.ctx(), 12.0))
                                                .color(palette.on_surface_variant),
                                        );
                                    }
                                    ui.label(
                                        RichText::new(format!(
                                            "{} {} · {} {}",
                                            prof.followers_count,
                                            i18n::tr(lang, "người theo dõi", "followers"),
                                            prof.playlist_count,
                                            i18n::tr(lang, "playlist", "playlists"),
                                        ))
                                        .font(font_body(ui.ctx(), 11.0))
                                        .color(palette.on_surface_variant),
                                    );
                                });
                            });

                            let btn_w = ui.available_width();
                            if m3e_popover_button(
                                ui,
                                i18n::tr(lang, "Hồ sơ của tôi", "My profile"),
                                btn_w,
                                button_r,
                                palette.secondary_container,
                                palette.on_secondary_container,
                            )
                            .clicked()
                                && open
                            {
                                actions.open_my_profile = true;
                                input.account.popover_open = false;
                            }

                            let sync_lbl = if input.account.is_syncing {
                                i18n::tr(lang, "Đang đồng bộ...", "Syncing...")
                            } else {
                                i18n::tr(lang, "Đồng bộ lại", "Sync now")
                            };
                            if m3e_popover_button(
                                ui,
                                sync_lbl,
                                btn_w,
                                button_r,
                                palette.surface_container_highest,
                                palette.on_surface,
                            )
                            .clicked()
                                && open
                                && !input.account.is_syncing
                            {
                                actions.sync_account = true;
                            }

                            if m3e_popover_button(
                                ui,
                                i18n::tr(lang, "Đăng xuất", "Sign out"),
                                btn_w,
                                button_r,
                                palette.error_container,
                                palette.on_error_container,
                            )
                            .clicked()
                                && open
                            {
                                actions.sign_out = true;
                                input.account.popover_open = false;
                            }
                        } else {
                            ui.label(
                                RichText::new(i18n::tr(
                                    lang,
                                    "Tài khoản SoundCloud",
                                    "SoundCloud Account",
                                ))
                                .font(font_semibold(ui.ctx(), 16.0))
                                .color(palette.on_surface),
                            );
                            ui.label(
                                RichText::new(i18n::tr(
                                    lang,
                                    "Đăng nhập để đồng bộ Bài hát đã thích, Bảng tin và Playlist cá nhân.",
                                    "Sign in to sync your Liked tracks, Feed, and personal Playlists.",
                                ))
                                .font(font_body(ui.ctx(), 12.0))
                                .color(palette.on_surface_variant),
                            );

                            let busy =
                                input.account.is_signing_in || input.account.is_loading_profile;
                            let cta_lbl = if input.account.is_signing_in {
                                i18n::tr(
                                    lang,
                                    "Đang mở cửa sổ đăng nhập...",
                                    "Opening sign-in window...",
                                )
                            } else if input.account.is_loading_profile {
                                i18n::tr(lang, "Đang tải hồ sơ...", "Loading profile...")
                            } else {
                                i18n::tr(lang, "Đăng nhập SoundCloud", "Sign in to SoundCloud")
                            };
                            let btn_w = ui.available_width();
                            if m3e_popover_button(
                                ui,
                                cta_lbl,
                                btn_w,
                                button_r,
                                palette.primary,
                                palette.on_primary,
                            )
                            .clicked()
                                && open
                                && !busy
                            {
                                actions.start_signin_webview = true;
                            }

                            let toggle_lbl = if input.account.manual_token_open {
                                i18n::tr(
                                    lang,
                                    "Ẩn nhập oauth_token thủ công",
                                    "Hide manual oauth_token",
                                )
                            } else {
                                i18n::tr(
                                    lang,
                                    "Nhập oauth_token thủ công",
                                    "Enter oauth_token manually",
                                )
                            };
                            if ui
                                .add(
                                    egui::Label::new(
                                        RichText::new(toggle_lbl)
                                            .font(font_medium(ui.ctx(), 12.0))
                                            .color(palette.primary),
                                    )
                                    .sense(Sense::click()),
                                )
                                .on_hover_cursor(CursorIcon::PointingHand)
                                .clicked()
                                && open
                            {
                                input.account.manual_token_open = !input.account.manual_token_open;
                            }

                            if input.account.manual_token_open {
                                Frame::new()
                                    .fill(palette.surface_container)
                                    .corner_radius(CornerRadius::same(12))
                                    .inner_margin(Margin::symmetric(10, 6))
                                    .show(ui, |ui| {
                                        let ed = ui.add(
                                            TextEdit::singleline(
                                                &mut input.account.manual_token_input,
                                            )
                                            .password(true)
                                            .interactive(open)
                                            .hint_text(i18n::tr(
                                                lang,
                                                "Dán cookie oauth_token...",
                                                "Paste oauth_token cookie...",
                                            ))
                                            .font(font_body(ui.ctx(), 12.0))
                                            .frame(false)
                                            .desired_width(btn_w - 20.0),
                                        );
                                        let enter = open && ed.lost_focus()
                                            && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                        if enter && !input.account.manual_token_input.trim().is_empty()
                                        {
                                            actions.submit_manual_token = Some(
                                                input.account.manual_token_input.trim().to_string(),
                                            );
                                            input.account.manual_token_input.clear();
                                        }
                                    });
                                if m3e_popover_button(
                                    ui,
                                    i18n::tr(lang, "Xác nhận", "Confirm"),
                                    btn_w,
                                    button_r,
                                    palette.secondary_container,
                                    palette.on_secondary_container,
                                )
                                .clicked()
                                    && open
                                    && !input.account.manual_token_input.trim().is_empty()
                                {
                                    actions.submit_manual_token =
                                        Some(input.account.manual_token_input.trim().to_string());
                                    input.account.manual_token_input.clear();
                                }
                            }

                            if let Some(ref err) = input.account.status_error {
                                ui.label(
                                    RichText::new(err)
                                        .font(font_body(ui.ctx(), 11.5))
                                        .color(palette.error),
                                );
                            }
                        }
                    });
            });

        let pop_rect = transform * resp.response.rect;
        let outside_click = open && ctx.input(|i| {
            let pressed = i.pointer.primary_pressed() || i.pointer.secondary_pressed();
            pressed
                && i.pointer.interact_pos().is_some_and(|p| {
                    !pop_rect.contains(p)
                        && !self.last_account_btn_rect.is_some_and(|b| b.contains(p))
                })
        });
        if outside_click {
            input.account.popover_open = false;
            input.account.manual_token_open = false;
            input.account.manual_token_input.clear();
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_global_queue_body(
    ui: &mut Ui,
    panel_rect: Rect,
    drawer_radius: CornerRadius,
    palette: &M3ePalette,
    lang: AppLanguage,
    is_dark: bool,
    classic: &ClassicShell,
    input: &mut ClassicFrameInput<'_>,
    auto_vibe_switch: &mut ExpressiveSwitchState,
    actions: &mut ViewsActions,
    drag_remove_queue: &mut Option<(usize, u64)>,
    open_external_url: &mut Option<String>,
) -> bool {
    let list_id = Id::new("m3e_global_queue_list");
    let queue = &input.state.queue;
    let autoplay_w = ui.available_width().max(60.0);
    let mut needs_repaint = false;
    ui.allocate_ui_with_layout(
        vec2(autoplay_w, 28.0),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.label(
                RichText::new(i18n::m3e_text(lang, M3eTextKey::AutoplaySimilar))
                    .font(font_medium(ui.ctx(), 12.5))
                    .color(palette.on_surface_variant),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let auto_on = input.state.auto_radio_enabled;
                let (response, repaint) = controls::m3e_expressive_switch(
                    ui,
                    auto_on,
                    palette,
                    classic.appearance.m3e.motion_preset,
                    auto_vibe_switch,
                );
                needs_repaint |= repaint;
                if response.clicked() {
                    actions.set_auto_radio_enabled = Some(!auto_on);
                }
            });
        },
    );
    ui.add_space(6.0);

    let rows = |top| Rows {
        top,
        first: 0,
        lowest: 0,
        end: queue.len(),
        row_stride: QUEUE_ROW_H + QUEUE_ROW_GAP,
        item_spacing_y: QUEUE_ROW_GAP,
        accent: palette.primary,
        spaced: None,
    };
    if queue.is_empty() {
        let empty = Frame::new()
            .fill(palette.surface_container)
            .corner_radius(CornerRadius::same(12))
            .inner_margin(Margin::same(16))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new(i18n::m3e_text(lang, M3eTextKey::EmptyQueue))
                        .font(font_body(ui.ctx(), 13.0))
                        .color(palette.on_surface_variant),
                );
            });
        if let Some((gap, track)) =
            row_drag::receive(ui, input.row_drag, list_id, rows(empty.response.rect.top()))
        {
            actions.insert_queue_at = Some((gap, track));
        }
        return needs_repaint;
    }
    if ui.available_height() <= 0.0 {
        return needs_repaint;
    }

    let drag_theme = m3e_drag_theme(&classic.theme, palette, is_dark);
    let window_active = input.window_visible && !input.window_minimized;
    let mut fade = QueueScrollFade::new(palette.surface_container_low, drawer_radius);
    fade.height = STUDIO_EDGE_FADE_H;
    queue_scroll_area(
        ui,
        "m3e_global_queue_scroll",
        fade,
        QUEUE_LIST_TOP_PAD,
        true,
        |ui, row_w| {
            let rows = rows(ui.cursor().top());
            for (idx, track) in queue.iter().enumerate() {
                let (rect, _) =
                    ui.allocate_exact_size(vec2(row_w, QUEUE_ROW_H), Sense::hover());
                if !ui.is_rect_visible(rect) {
                    continue;
                }
                let active = input.state.queue_index == Some(idx);
                row_drag::grip_rect(ui, input.row_drag, list_id, idx, track, rect);
                let id = list_id.with(idx);
                let (row, remove) = queue_row_responses(ui, rect, id, active, true);
                let menu_active = render_m3e_track_context_menu(
                    ui.ctx(),
                    id.with(("menu", track.id)),
                    &row,
                    None,
                    track,
                    palette,
                    lang,
                    input.liked_ids,
                    input.downloads,
                    actions,
                    open_external_url,
                );
                let artist_clicked = paint_queue_track_row(
                    ui,
                    rect,
                    track,
                    active,
                    ui.rect_contains_pointer(rect) || menu_active,
                    queue_row_rounding(idx, queue.len(), active),
                    remove.as_ref(),
                    input.state.is_playing,
                    window_active,
                    true,
                    1.0,
                    input.artwork,
                    palette,
                    id,
                );
                if remove.as_ref().is_some_and(egui::Response::clicked) {
                    actions.remove_queue_index = Some(idx);
                } else if artist_clicked {
                    actions.open_artist_by_name =
                        Some((track.artist.clone(), track.permalink_url.clone()));
                } else if row.clicked() && !menu_active {
                    if active {
                        actions.toggle_pause = true;
                    } else {
                        actions.play_queue_index = Some(idx);
                    }
                }
            }
            match row_drag::feedback_with_remove(
                ui,
                input.row_drag,
                list_id,
                rows,
                panel_rect,
                i18n::m3e_text(lang, M3eTextKey::DropToRemove),
                &drag_theme,
                input.artwork,
            ) {
                Some(row_drag::QueueDragOutcome::Reordered(dropped)) => {
                    actions.reorder_queue = Some((dropped.from, dropped.gap, dropped.track_id));
                }
                Some(row_drag::QueueDragOutcome::RemoveOutside { index, track_id }) => {
                    *drag_remove_queue = Some((index, track_id));
                }
                None => {}
            }
            if let Some((gap, track)) = row_drag::receive(ui, input.row_drag, list_id, rows) {
                actions.insert_queue_at = Some((gap, track));
            }
        },
    );
    needs_repaint
}

fn m3e_popover_button(
    ui: &mut egui::Ui,
    label: &str,
    width: f32,
    rounding: CornerRadius,
    bg: Color32,
    fg: Color32,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(width.max(80.0), 34.0), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    ui.painter().rect_filled(
        rect,
        rounding,
        mix_rgb(bg, fg, m3e_state_layer_alpha(&resp)),
    );
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        font_medium(ui.ctx(), 12.5),
        fg,
    );
    resp
}

fn paint_m3e_account_avatar(
    painter: &egui::Painter,
    rect: Rect,
    display_name: Option<&str>,
    tex_id: Option<egui::TextureId>,
    active_or_hovered: bool,
    alpha: f32,
    palette: &M3ePalette,
) {
    let alpha = alpha.clamp(0.0, 1.0);
    if alpha <= 0.01 {
        return;
    }
    let r = rect.width().min(rect.height()) * 0.5;
    if let Some(id) = tex_id {
        let cr = CornerRadius::same((r.round() as u8).max(1));
        shapes::paint_rounded_artwork(
            painter,
            rect,
            cr,
            Some(id),
            unorm_tint(palette.primary_container, alpha),
            unorm_tint(Color32::WHITE, alpha),
        );
    } else if let Some(name) = display_name {
        painter.circle_filled(
            rect.center(),
            r,
            unorm_tint(palette.primary_container, alpha),
        );
        let initial = name
            .chars()
            .next()
            .map(|c| c.to_uppercase().to_string())
            .unwrap_or_else(|| "U".to_string());
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            initial,
            font_semibold(painter.ctx(), (r * 0.92).clamp(12.0, 20.0)),
            unorm_tint(palette.on_primary_container, alpha),
        );
    } else {
        painter.circle_filled(
            rect.center(),
            r,
            unorm_tint(palette.surface_container_high, alpha),
        );
        let c = rect.center();
        let fg = unorm_tint(palette.on_surface_variant, alpha);
        painter.circle_filled(pos2(c.x, c.y - r * 0.20), r * 0.28, fg);
        painter.rect_filled(
            Rect::from_center_size(pos2(c.x, c.y + r * 0.36), vec2(r * 0.92, r * 0.44)),
            CornerRadius::same((r * 0.22).round() as u8),
            fg,
        );
    }
    if active_or_hovered {
        painter.circle_filled(
            rect.center(),
            r,
            unorm_tint(palette.on_surface, alpha * 0.08),
        );
    }
}

const M3E_MENU_MEMORY_KEY: &str = "bong_m3e_track_menu";
const M3E_GLOBAL_SEARCH_EDIT_ID: &str = "m3e_global_search_pill";

#[derive(Clone, Copy)]
struct ActiveM3eMenu {
    id: Id,
    pos: Pos2,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_m3e_track_actions(
    ui: &Ui,
    like_rect: Rect,
    track: Option<&Track>,
    icon_size: f32,
    palette: &M3ePalette,
    lang: AppLanguage,
    liked_ids: &HashSet<u64>,
    downloads: &crate::ui::state::DownloadsUiState,
    player_actions: &mut PlayerBarActions,
    view_actions: &mut ViewsActions,
) -> bool {
    let like = ui.interact(
        like_rect,
        ui.id().with("connected_track_like"),
        Sense::click(),
    );
    let liked = track.is_some_and(|track| liked_ids.contains(&track.id));
    controls::paint_connected_track_action(
        ui,
        &like,
        palette,
        if liked {
            IconKey::HeartFilled
        } else {
            IconKey::HeartOutline
        },
        icon_size,
        track.is_some(),
        liked,
    );

    let Some(track) = track else {
        return like.clicked();
    };
    let like = like.on_hover_cursor(CursorIcon::PointingHand);
    if like.clicked() {
        player_actions.toggle_like_track = Some(track.clone());
    }

    let more_rect = like_rect.translate(vec2(
        like_rect.width() + controls::CONNECTED_ACTION_GAP,
        0.0,
    ));
    let more = ui
        .interact(
            more_rect,
            ui.id().with("connected_track_more"),
            Sense::click(),
        )
        .on_hover_cursor(CursorIcon::PointingHand);
    let menu_id = ui.id().with(("connected_track_menu", track.id));
    let more_clicked = more.clicked();
    let menu_consumed_input = render_m3e_track_context_menu(
        ui.ctx(),
        menu_id,
        &more,
        more_clicked.then(|| more_rect.left_top() - vec2(0.0, 6.0)),
        track,
        palette,
        lang,
        liked_ids,
        downloads,
        view_actions,
        &mut player_actions.open_external_url,
    );
    let menu_open = ui.ctx().data(|data| {
        data.get_temp::<ActiveM3eMenu>(Id::new(M3E_MENU_MEMORY_KEY))
            .is_some_and(|menu| menu.id == menu_id)
    });
    controls::paint_connected_track_action(
        ui,
        &more,
        palette,
        IconKey::MoreHoriz,
        icon_size,
        true,
        menu_open,
    );
    if !menu_consumed_input && more.hovered() {
        controls::m3e_upward_tooltip(
            ui.ctx(),
            more.rect,
            i18n::tr(lang, "Tùy chọn bài hát", "Track actions"),
            palette,
        );
    }
    like.clicked() || more_clicked || menu_consumed_input
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_m3e_track_context_menu(
    ctx: &egui::Context,
    menu_id: Id,
    trigger_resp: &egui::Response,
    explicit_toggle_pos: Option<Pos2>,
    track: &Track,
    palette: &M3ePalette,
    lang: AppLanguage,
    liked_ids: &HashSet<u64>,
    downloads: &crate::ui::state::DownloadsUiState,
    actions: &mut ViewsActions,
    open_external_url: &mut Option<String>,
) -> bool {
    let mem_id = Id::new(M3E_MENU_MEMORY_KEY);
    if trigger_resp.secondary_clicked() {
        let pos = trigger_resp
            .interact_pointer_pos()
            .unwrap_or_else(|| trigger_resp.rect.right_bottom());
        ctx.data_mut(|d| d.insert_temp(mem_id, ActiveM3eMenu { id: menu_id, pos }));
    } else if let Some(pos) = explicit_toggle_pos {
        let was_open = ctx
            .data(|d| d.get_temp::<ActiveM3eMenu>(mem_id))
            .is_some_and(|m| m.id == menu_id);
        ctx.data_mut(|d| {
            if was_open {
                d.remove::<ActiveM3eMenu>(mem_id);
            } else {
                d.insert_temp(mem_id, ActiveM3eMenu { id: menu_id, pos });
            }
        });
    }

    let Some(active) = ctx.data(|d| d.get_temp::<ActiveM3eMenu>(mem_id)) else {
        return false;
    };
    if active.id != menu_id {
        return false;
    }

    let is_liked = liked_ids.contains(&track.id);
    let dl_status = downloads.status_of(track.id);
    let has_url = !track.permalink_url.trim().is_empty();

    #[derive(Clone, Copy)]
    enum MenuAct {
        PlayNext,
        Enqueue,
        ToggleLike,
        GoArtist,
        CopyUrl,
        OpenExternal,
        Download,
        CancelDownload,
        RemoveDownload,
        RevealDownload,
    }

    let mut entries: Vec<(&str, MenuAct, bool)> = vec![
        (i18n::tr(lang, "Phát tiếp theo", "Play next"), MenuAct::PlayNext, false),
        (i18n::tr(lang, "Thêm vào hàng đợi", "Add to queue"), MenuAct::Enqueue, false),
        (
            if is_liked {
                i18n::tr(lang, "Bỏ thích", "Unlike")
            } else {
                i18n::tr(lang, "Thích bài hát", "Like")
            },
            MenuAct::ToggleLike,
            false,
        ),
        (i18n::tr(lang, "Mở nghệ sĩ", "Go to artist"), MenuAct::GoArtist, false),
    ];
    if has_url {
        entries.push((
            i18n::tr(lang, "Sao chép liên kết", "Copy link"),
            MenuAct::CopyUrl,
            false,
        ));
        entries.push((
            i18n::tr(lang, "Mở trên SoundCloud", "Open on SoundCloud"),
            MenuAct::OpenExternal,
            false,
        ));
    }
    match dl_status {
        TrackDownloadStatus::NotDownloaded => entries.push((
            i18n::tr(lang, "Tải xuống", "Download"),
            MenuAct::Download,
            false,
        )),
        TrackDownloadStatus::Queued | TrackDownloadStatus::Downloading { .. } => entries.push((
            i18n::tr(lang, "Đang tải... (Hủy)", "Downloading... (Cancel)"),
            MenuAct::CancelDownload,
            false,
        )),
        TrackDownloadStatus::Downloaded => {
            entries.push((
                i18n::tr(lang, "Hiển thị trong Explorer", "Show in Explorer"),
                MenuAct::RevealDownload,
                false,
            ));
            entries.push((
                i18n::tr(lang, "Xóa bản tải", "Remove download"),
                MenuAct::RemoveDownload,
                true,
            ));
        }
    }

    let screen = ctx.screen_rect();
    let menu_w = 216.0_f32;
    let approx_h = entries.len() as f32 * 34.0 + 16.0;
    let x = active
        .pos
        .x
        .clamp(screen.left() + 8.0, (screen.right() - menu_w - 8.0).max(screen.left() + 8.0));
    let y = if active.pos.y + approx_h > screen.bottom() - 8.0 {
        (active.pos.y - approx_h).max(screen.top() + 8.0)
    } else {
        active.pos.y.max(screen.top() + 8.0)
    };

    let mut close_menu = ctx.input(|i| i.key_pressed(egui::Key::Escape));
    let item_r = concentric_corner_radius(16.0, 6.0);
    let menu_bounds = Rect::from_min_size(pos2(x, y), vec2(menu_w, approx_h));
    let area_resp = M3eLayer::PopoverAndMenu
        .area_with(menu_id.with("m3e_popup"))
        .movable(false)
        .fade_in(false)
        .fixed_pos(pos2(x, y))
        .default_size(vec2(menu_w, approx_h))
        .constrain_to(menu_bounds)
        .show(ctx, |ui| {
            ui.set_min_width(menu_w);
            ui.set_max_width(menu_w);
            Frame::new()
                .fill(palette.surface_container_highest)
                .corner_radius(CornerRadius::same(16))
                .stroke(Stroke::NONE)
                .inner_margin(Margin::same(6))
                .show(ui, |ui| {
                    ui.set_width(menu_w - 12.0);
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for (label, act, is_danger) in entries {
                        let (item_rect, item_resp) = ui.allocate_exact_size(
                            vec2(ui.available_width(), 32.0),
                            Sense::click(),
                        );
                        let item_resp = item_resp.on_hover_cursor(CursorIcon::PointingHand);
                        let fg = if is_danger {
                            palette.error
                        } else {
                            palette.on_surface
                        };
                        if item_resp.hovered() {
                            ui.painter().rect_filled(
                                item_rect,
                                item_r,
                                unorm_tint(fg, 0.10),
                            );
                        }
                        ui.painter().text(
                            pos2(item_rect.left() + 10.0, item_rect.center().y),
                            Align2::LEFT_CENTER,
                            label,
                            font_medium(ui.ctx(), 12.5),
                            fg,
                        );
                        if item_resp.clicked() {
                            match act {
                                MenuAct::PlayNext => actions.play_next = Some(track.clone()),
                                MenuAct::Enqueue => actions.enqueue = Some(track.clone()),
                                MenuAct::ToggleLike => actions.toggle_like = Some(track.clone()),
                                MenuAct::GoArtist => {
                                    actions.open_artist_by_name = Some((
                                        track.artist.clone(),
                                        track.permalink_url.clone(),
                                    ));
                                }
                                MenuAct::CopyUrl => {
                                    actions.copy_url = Some(track.permalink_url.clone());
                                }
                                MenuAct::OpenExternal => {
                                    *open_external_url = Some(track.permalink_url.clone());
                                }
                                MenuAct::Download => actions.download_track = Some(track.clone()),
                                MenuAct::CancelDownload => actions.cancel_download = Some(track.id),
                                MenuAct::RemoveDownload => actions.remove_download = Some(track.id),
                                MenuAct::RevealDownload => actions.reveal_download = Some(track.id),
                            }
                            close_menu = true;
                        }
                    }
                });
        });

    if !close_menu {
        let popup_rect = area_resp.response.rect;
        let outside = ctx.input(|i| {
            let pressed = i.pointer.primary_pressed() || i.pointer.secondary_pressed();
            pressed
                && i.pointer
                    .interact_pos()
                    .is_some_and(|p| !popup_rect.contains(p) && !trigger_resp.rect.contains(p))
        });
        if outside {
            close_menu = true;
        }
    }
    if close_menu {
        ctx.data_mut(|d| d.remove::<ActiveM3eMenu>(mem_id));
    }
    true
}

fn m3e_page_scroll(
    ui: &mut Ui,
    id: &str,
    reset_scroll: bool,
    background: Color32,
    bar_style: M3ePlayerBarStyle,
    add_contents: impl FnOnce(&mut Ui),
) {
    let floating = is_floating_player_bar(bar_style);
    let bottom_spacer = if floating {
        playbar_reserved_bottom_height(bar_style) + 12.0
    } else {
        0.0
    };
    ui.add_space(PLAYBAR_CONTENT_GAP_PX);
    let clip_margin = ui.visuals().clip_rect_margin;
    ui.visuals_mut().clip_rect_margin = 0.0;
    let scroll = m3e_vertical_scroll(ui, id, reset_scroll, |ui| {
        add_contents(ui);
        if bottom_spacer > 0.0 {
            ui.add_space(bottom_spacer);
        }
    });
    ui.visuals_mut().clip_rect_margin = clip_margin;
    // Floating playbars run full-bleed with zero opaque bottom fade seam.
    if !floating {
        paint_scroll_edge_fades(
            ui.painter(),
            scroll.inner_rect,
            background,
            30.0,
            false,
            scroll.state.offset.y + scroll.inner_rect.height() < scroll.content_size.y - 1.0,
        );
    }
}
fn m3e_page_content_margin(ui: &mut Ui, add_contents: impl FnOnce(&mut Ui)) {
    Frame::new()
        .inner_margin(Margin::symmetric(22, 0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add_contents(ui);
        });
}

type FontAtlas = egui::epaint::mutex::Mutex<egui::epaint::TextureAtlas>;

pub(super) struct CachedGalley<K> {
    entry: Option<(Weak<FontAtlas>, K, Arc<egui::Galley>)>,
}

impl<K> Default for CachedGalley<K> {
    fn default() -> Self {
        Self { entry: None }
    }
}

impl<K> CachedGalley<K> {
    pub(super) fn layout(
        &mut self,
        ui: &Ui,
        is_current: impl FnOnce(&K, &str) -> bool,
        layout: impl FnOnce() -> (K, egui::text::LayoutJob),
    ) -> Arc<egui::Galley> {
        // Galleys contain atlas coordinates. DPI changes, font updates, and a full atlas
        // can replace the atlas even when the text and font ID stay the same.
        let atlas = ui.fonts(|fonts| Arc::downgrade(&fonts.texture_atlas()));
        if let Some((previous_atlas, key, galley)) = &self.entry {
            if previous_atlas.ptr_eq(&atlas) && is_current(key, &galley.job.text) {
                return Arc::clone(galley);
            }
        }
        let (key, job) = layout();
        let galley = ui.painter().layout_job(job);
        self.entry = Some((atlas, key, Arc::clone(&galley)));
        galley
    }
}

pub(super) type CountedLabel = CachedGalley<(&'static str, usize, FontId, Color32)>;

impl CountedLabel {
    pub(super) fn counted(
        &mut self,
        ui: &Ui,
        label: &'static str,
        count: usize,
        font: FontId,
        color: Color32,
    ) -> Arc<egui::Galley> {
        let key = (label, count, font, color);
        self.layout(
            ui,
            |previous, _| previous == &key,
            || {
                let job = egui::text::LayoutJob::simple(
                    format!("{label} ({count})"),
                    key.2.clone(),
                    color,
                    f32::INFINITY,
                );
                (key.clone(), job)
            },
        )
    }
}

#[derive(Default)]
struct HomeRenderCache {
    mixed_shelves: Vec<HomeMixedShelf>,
    recent: Vec<(PlayHistoryEntry, Track)>,
}

#[derive(Default)]
struct HomeMixedShelf {
    id: String,
    source: Option<(AppLanguage, String)>,
    title: String,
}

impl HomeMixedShelf {
    fn update(&mut self, index: usize, title: &str, lang: AppLanguage) {
        if self.id.is_empty() {
            self.id = format!("m3e_home_mix_{index}");
        }
        if self
            .source
            .as_ref()
            .is_none_or(|(old_lang, old)| *old_lang != lang || old != title)
        {
            self.title = i18n::localize_soundcloud_shelf_title(title, lang);
            self.source = Some((lang, title.to_owned()));
        }
    }
}

fn unique_shelf_items<'a, T, const N: usize>(
    mut items: impl Iterator<Item = &'a T>,
    id: impl Fn(&T) -> u64,
) -> Option<([&'a T; N], usize)> {
    if N == 0 {
        return None;
    }
    let first = items.next()?;
    let mut unique = [first; N];
    let mut len = 0;
    for item in std::iter::once(first).chain(items) {
        let item_id = id(item);
        if !unique[..len].iter().any(|previous| id(previous) == item_id) {
            unique[len] = item;
            len += 1;
            if len == N {
                break;
            }
        }
    }
    Some((unique, len))
}

#[allow(clippy::too_many_arguments)]
fn render_m3e_mixed_selection_card(
    ui: &mut egui::Ui,
    since: Option<f64>,
    arrive_idx: usize,
    shelf: &bong::models::MixedSelection,
    cached: &HomeMixedShelf,
    palette: &M3ePalette,
    card_r: CornerRadius,
    motion: bong::config::M3eMotionPreset,
    dt: f32,
    classic: &ClassicShell,
    queue_open: bool,
    reset_scroll: bool,
    hover_tiles: &mut HashMap<u64, HoverMorphTileState>,
    artwork: &mut ArtworkCache,
    actions: &mut ViewsActions,
) -> bool {
    let mut hover_repaint = false;
    crate::ui::arrive::item(ui, since, arrive_idx, crate::ui::arrive::RISE, |ui| {
        Frame::new()
            .fill(unorm_tint(palette.surface_container_low, 0.90))
            .corner_radius(card_r)
            .inner_margin(Margin::same(18))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                render_m3e_shelf_header(ui, palette, &classic.theme, &cached.title, &cached.id);
                ui.add_space(10.0);
                hover_repaint |= render_m3e_playlist_shelf(
                    ui,
                    &cached.id,
                    &classic.theme,
                    &shelf.playlists,
                    palette,
                    motion,
                    dt,
                    classic.appearance.m3e.backdrop_seed,
                    queue_open,
                    reset_scroll,
                    hover_tiles,
                    artwork,
                    actions,
                );
            });
    });
    hover_repaint
}

fn home_time_greeting(hour: u8, lang: AppLanguage) -> &'static str {
    let key = match hour {
        5..=11 => M3eTextKey::GoodMorning,
        12..=17 => M3eTextKey::GoodAfternoon,
        18..=21 => M3eTextKey::GoodEvening,
        _ => M3eTextKey::GoodNight,
    };
    i18n::m3e_text(lang, key)
}

pub(crate) fn resolve_home_greeting_name<'a>(
    account: &'a crate::ui::state::AccountUiState,
    m3e: &'a bong::config::M3eConfig,
    lang: AppLanguage,
) -> &'a str {
    if account.is_signed_in() {
        if let Some(name) = account
            .profile
            .as_ref()
            .map(|p| p.display_name().trim())
            .filter(|s| !s.is_empty())
        {
            return name;
        }
    }
    m3e.resolved_guest_display_name(lang)
}

#[cfg(test)]
pub(crate) fn home_shelf_order_keys(
    is_signed_in: bool,
    has_more_like: bool,
    has_recent: bool,
    has_quick_picks: bool,
    has_singles: bool,
    remaining_count: usize,
) -> Vec<&'static str> {
    let mut keys = Vec::new();
    if is_signed_in && has_more_like {
        keys.push("more_of_what_you_like");
    }
    if has_recent {
        keys.push("recent");
    }
    if has_quick_picks {
        keys.push("quick_picks");
    }
    if has_singles {
        keys.push("single_tracks");
    }
    keys.extend(std::iter::repeat_n("mixed_selection", remaining_count));
    keys
}

#[allow(clippy::too_many_arguments)]
fn render_home_tab(
    ui: &mut egui::Ui,
    palette: &M3ePalette,
    lang: AppLanguage,
    is_dark: bool,
    card_r: CornerRadius,
    motion: bong::config::M3eMotionPreset,
    dt: f32,
    classic: &ClassicShell,
    queue_open: bool,
    reset_scroll: bool,
    hover_tiles: &mut HashMap<u64, HoverMorphTileState>,
    shuffle_hover: &mut Spring1D,
    cache: &mut HomeRenderCache,
    input: &mut ClassicFrameInput<'_>,
    actions: &mut ViewsActions,
    open_external_url: &mut Option<String>,
) -> (bool, Option<std::time::Duration>) {
    let mut hover_repaint = false;
    let is_signed_in = input.account.is_signed_in();
    let local_dt = bong::db::local_now();
    let coarse_clock = (input.window_visible && !input.window_minimized)
        .then(|| std::time::Duration::from_secs((60 - local_dt.second.min(59)).max(1) as u64));
    let greeting_name = resolve_home_greeting_name(input.account, &classic.appearance.m3e, lang);
    let greeting_line = format!("{}, {greeting_name}", home_time_greeting(local_dt.hour, lang));
    let (hour, minute) = (local_dt.hour, local_dt.minute);
    let hero_clock_and_date = match lang {
        AppLanguage::Vi => {
            const WD: [&str; 7] = [
                "Chủ nhật",
                "Thứ hai",
                "Thứ ba",
                "Thứ tư",
                "Thứ năm",
                "Thứ sáu",
                "Thứ bảy",
            ];
            let wd = WD[usize::from(local_dt.weekday.min(6))];
            format!("{hour:02}:{minute:02} · {wd}, {:02}/{:02}", local_dt.day, local_dt.month)
        }
        AppLanguage::En => {
            const WD: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
            const MON: [&str; 12] = [
                "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
            ];
            let wd = WD[usize::from(local_dt.weekday.min(6))];
            let mon = MON[usize::from(local_dt.month.saturating_sub(1).min(11))];
            format!("{hour:02}:{minute:02} · {wd}, {mon} {}", local_dt.day)
        }
    };

    let mixed_shelves = input
        .home_feed
        .mixed_selections
        .iter()
        .filter(|s| !s.playlists.is_empty())
        .enumerate();
    let is_personalized = |shelf: &bong::models::MixedSelection| {
        shelf.title.trim().eq_ignore_ascii_case("more of what you like")
    };
    for (idx, shelf) in mixed_shelves.clone() {
        if idx == cache.mixed_shelves.len() {
            cache.mixed_shelves.push(HomeMixedShelf::default());
        }
        cache.mixed_shelves[idx].update(idx, &shelf.title, lang);
    }
    let recent = unique_shelf_items::<_, 16>(input.history.iter(), |entry| entry.track_id);
    let recent_entries = recent.as_ref().map_or(&[][..], |(entries, len)| &entries[..*len]);
    if cache
        .recent
        .iter()
        .map(|(entry, _)| entry)
        .ne(recent_entries.iter().copied())
    {
        cache.recent.clear();
        cache.recent.extend(
            recent_entries
                .iter()
                .copied()
                .map(|entry| (entry.clone(), entry.to_track())),
        );
    }

    let qp_skip = if input.home_feed.quick_picks.len() > 6 {
        4
    } else {
        0
    };
    let singles = unique_shelf_items::<_, 12>(
        input.home_feed.quick_picks.iter().skip(qp_skip)
            .chain(input.liked_tracks)
            .chain(&input.home_feed.quick_picks),
        |track| track.id,
    );
    let single_tracks = singles.as_ref().map_or(&[][..], |(tracks, len)| &tracks[..*len]);

    let since = crate::ui::arrive::group(ui, "m3e_home_group");
    m3e_page_scroll(
        ui,
        "m3e_home_scroll",
        reset_scroll,
        palette.bg_base,
        classic.appearance.m3e.player_bar_style,
        |ui| {
        m3e_page_content_margin(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 16.0;

            // Expressive M3E Home Hero (`primary_container` tonal depth, unboxed metadata,
            // DisplayRound greeting, time-of-day emblem, 2.5D morph preview, and `primary` Shuffle CTA).
            crate::ui::arrive::item(ui, since, 0, crate::ui::arrive::RISE, |ui| {
                Frame::new()
                    .fill(palette.primary_container)
                    .corner_radius(card_r)
                    .inner_margin(Margin::symmetric(24, 22))
                    .show(ui, |ui| {
                        let hero_w = ui.available_width().max(280.0);
                        ui.set_width(hero_w);
                        let hero_content_h = 104.0_f32;
                        let inner_start = ui.cursor().min;
                        let hero_card_rect = Rect::from_min_size(
                            inner_start - vec2(24.0, 22.0),
                            vec2(hero_w + 48.0, hero_content_h + 44.0),
                        );
                        let hero_visible = ui.is_rect_visible(hero_card_rect);
                        if hero_visible {
                            shapes::paint_rounded_clipped_shape_rotated(
                                ui.painter(),
                                Rect::from_center_size(
                                    pos2(hero_card_rect.right() - 48.0, hero_card_rect.top() + 24.0),
                                    Vec2::splat(168.0),
                                ),
                                M3eShapeKind::SoftBurst,
                                0.0,
                                hero_card_rect,
                                card_r,
                                unorm_tint(palette.primary, 0.14),
                            );
                            shapes::paint_rounded_clipped_shape_rotated(
                                ui.painter(),
                                Rect::from_center_size(
                                    pos2(hero_card_rect.left() + 62.0, hero_card_rect.bottom() - 8.0),
                                    Vec2::splat(124.0),
                                ),
                                M3eShapeKind::Cookie9,
                                0.0,
                                hero_card_rect,
                                card_r,
                                unorm_tint(palette.on_primary_container, 0.05),
                            );
                        }

                        let show_collage = hero_w >= 720.0;
                        let mut preview_urls: Vec<Option<&str>> = Vec::with_capacity(3);
                        let mut seen_art_ids = HashSet::new();
                        for (id, url) in recent_entries
                            .iter()
                            .map(|h| (h.track_id, h.artwork_url.as_deref()))
                            .chain(
                                input
                                    .home_feed
                                    .quick_picks
                                    .iter()
                                    .map(|t| (t.id, t.artwork_url.as_deref())),
                            )
                            .chain(
                                input
                                    .liked_tracks
                                    .iter()
                                    .map(|t| (t.id, t.artwork_url.as_deref())),
                            )
                        {
                            if seen_art_ids.insert(id) {
                                preview_urls.push(url);
                                if preview_urls.len() >= 3 {
                                    break;
                                }
                            }
                        }

                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 16.0;
                            let cta_lbl = i18n::m3e_text(lang, M3eTextKey::PlayShuffleNow);
                            let cta_font = font_semibold(ui.ctx(), 13.5);
                            let cta_g = ui.painter().layout_no_wrap(
                                cta_lbl.to_string(),
                                cta_font.clone(),
                                palette.on_primary,
                            );
                            let cta_w = (cta_g.size().x + 56.0).max(128.0);
                            let collage_w = if show_collage { 152.0 } else { 0.0 };
                            let right_reserve =
                                cta_w + if show_collage { collage_w + 18.0 } else { 0.0 } + 16.0;
                            let left_w = (hero_w - right_reserve).max(180.0);

                            ui.allocate_ui_with_layout(
                                vec2(left_w, hero_content_h),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    ui.set_max_width(left_w);
                                    ui.spacing_mut().item_spacing.y = 6.0;
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 12.0;
                                        let (badge_r, _) =
                                            ui.allocate_exact_size(vec2(38.0, 38.0), Sense::hover());
                                        shapes::paint_time_of_day_emblem(
                                            ui.painter(),
                                            badge_r.center(),
                                            19.0,
                                            local_dt.hour,
                                            palette.primary,
                                            palette.on_primary_container,
                                        );
                                        ui.label(
                                            RichText::new(hero_clock_and_date)
                                                .font(controls::font_mono_bold(ui.ctx(), 12.0))
                                                .color(unorm_tint(
                                                    palette.on_primary_container,
                                                    0.86,
                                                )),
                                        );
                                    });
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(greeting_line)
                                                .font(font_display_round(ui.ctx(), 35.0))
                                                .color(palette.on_primary_container),
                                        )
                                        .truncate()
                                        .selectable(false),
                                    );
                                    ui.label(
                                        RichText::new(i18n::tr(
                                            lang,
                                            "Tuyển chọn nhanh & danh sách phát dành riêng cho bạn",
                                            "Curated mixes and quick picks tailored for you",
                                        ))
                                        .font(font_body(ui.ctx(), 14.5))
                                        .color(unorm_tint(palette.on_primary_container, 0.84)),
                                    );
                                },
                            );

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 18.0;

                                let (btn_rect, btn_resp) = ui
                                    .allocate_exact_size(vec2(cta_w, 42.0), Sense::click());
                                let btn_resp = btn_resp.on_hover_cursor(CursorIcon::PointingHand);
                                shuffle_hover.set_spec(FAST_SPATIAL);
                                shuffle_hover.set_target(if btn_resp.hovered() { 1.0 } else { 0.0 });
                                hover_repaint |= shuffle_hover.step(dt);
                                let morph_t = shuffle_hover.value.clamp(0.0, 1.0);
                                let corner_r = corner_u8(21.0 + (12.0 - 21.0) * morph_t);
                                ui.painter().rect_filled(
                                    btn_rect,
                                    corner_r,
                                    mix_rgb(
                                        palette.primary,
                                        palette.on_primary,
                                        m3e_state_layer_alpha(&btn_resp),
                                    ),
                                );
                                let content_w = 16.0 + 8.0 + cta_g.size().x;
                                let start_x = btn_rect.center().x - content_w * 0.5;
                                vector::paint_icon(
                                    ui.painter(),
                                    IconKey::Shuffle,
                                    pos2(
                                        start_x + 8.0,
                                        btn_rect.center().y + controls::icon_baseline_offset_y(13.5),
                                    ),
                                    16.0,
                                    palette.on_primary,
                                );
                                ui.painter().galley(
                                    pos2(
                                        start_x + 24.0,
                                        btn_rect.center().y - cta_g.size().y * 0.5,
                                    ),
                                    cta_g,
                                    palette.on_primary,
                                );
                                if btn_resp.clicked() {
                                    let shuffle_pool: Vec<Track> = if !input.home_feed.quick_picks.is_empty() {
                                        input.home_feed.quick_picks.clone()
                                    } else if !input.liked_tracks.is_empty() {
                                        input.liked_tracks.to_vec()
                                    } else {
                                        input.history.iter().map(PlayHistoryEntry::to_track).collect()
                                    };
                                    if !shuffle_pool.is_empty() {
                                        let idx = (ui.input(|i| i.time * 1000.0) as usize) % shuffle_pool.len();
                                        actions.set_queue_and_play = Some((shuffle_pool, idx));
                                    }
                                }

                                if show_collage && hero_visible {
                                    let (col_rect, _) =
                                        ui.allocate_exact_size(vec2(148.0, 68.0), Sense::hover());
                                    let kinds = [
                                        M3eShapeKind::Flower,
                                        M3eShapeKind::Cookie9,
                                        M3eShapeKind::Clover4,
                                    ];
                                    let dims = [50.0_f32, 58.0, 52.0];
                                    let offsets = [
                                        vec2(0.0, 9.0),
                                        vec2(44.0, 2.0),
                                        vec2(92.0, 10.0),
                                    ];
                                    let fallbacks = [
                                        palette.secondary_container,
                                        palette.tertiary_container,
                                        palette.surface_container_high,
                                    ];
                                    for idx in 0..3 {
                                        let tile_rect = Rect::from_min_size(
                                            col_rect.min + offsets[idx],
                                            Vec2::splat(dims[idx]),
                                        );
                                        shapes::paint_morphed_artwork(
                                            ui.painter(),
                                            tile_rect.translate(vec2(0.0, 4.0)),
                                            kinds[idx].polygon(),
                                            None,
                                            unorm_black(0.20),
                                            Color32::WHITE,
                                        );
                                        let tex_id = preview_urls
                                            .get(idx)
                                            .and_then(|u| *u)
                                            .and_then(|u| input.artwork.get_or_request(ui.ctx(), u));
                                        shapes::paint_morphed_artwork(
                                            ui.painter(),
                                            tile_rect,
                                            kinds[idx].polygon(),
                                            tex_id,
                                            fallbacks[idx],
                                            Color32::WHITE,
                                        );
                                        if tex_id.is_none() {
                                            vector::paint_icon(
                                                ui.painter(),
                                                IconKey::MusicNote,
                                                tile_rect.center(),
                                                18.0,
                                                palette.on_secondary_container,
                                            );
                                        }
                                    }
                                } else if show_collage {
                                    let _ = ui.allocate_exact_size(vec2(148.0, 68.0), Sense::hover());
                                }
                            });
                        });
                    });
            });

            let mut arrive_idx = 1usize;

            // 1. When signed in: `More of what you like`.
            if is_signed_in {
                for (s_idx, shelf) in mixed_shelves.clone().filter(|(_, shelf)| is_personalized(shelf)) {
                    hover_repaint |= render_m3e_mixed_selection_card(
                        ui,
                        since,
                        arrive_idx,
                        shelf,
                        &cache.mixed_shelves[s_idx],
                        palette,
                        card_r,
                        motion,
                        dt,
                        classic,
                        queue_open,
                        reset_scroll,
                        hover_tiles,
                        input.artwork,
                        actions,
                    );
                    arrive_idx += 1;
                }
            }

            // 2. Wave UI-2d insertion slot: Vibe Local Taste shelf

            // 3. Recent horizontal shelf (up to 16 deduplicated entries).
            if !cache.recent.is_empty() {
                crate::ui::arrive::item(ui, since, arrive_idx, crate::ui::arrive::RISE, |ui| {
                    Frame::new()
                        .fill(unorm_tint(palette.surface_container_low, 0.90))
                        .corner_radius(card_r)
                        .inner_margin(Margin::same(18))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            let shelf_id = "m3e_home_recent";
                            render_m3e_shelf_header(
                                ui,
                                palette,
                                &classic.theme,
                                i18n::tr(lang, "Nghe gần đây", "Recent"),
                                shelf_id,
                            );
                            ui.add_space(10.0);
                            let list_id = Id::new((shelf_id, "drag"));
                            SmoothShelf::new(shelf_id, &classic.theme)
                                .card_stride(SHELF_CARD_W + SHELF_CARD_GAP)
                                .reset(reset_scroll)
                                .drag_scroll(!queue_open)
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = SHELF_CARD_GAP;
                                        for (idx, (entry, track)) in cache.recent.iter().enumerate() {
                                            let (rep, out_opt) = render_m3e_shelf_card(
                                                ui,
                                                "m3e_home_recent_card",
                                                entry.track_id,
                                                idx,
                                                entry.track_id ^ 0x5E5E,
                                                entry.artwork_url.as_deref(),
                                                IconKey::MusicNote,
                                                &entry.title,
                                                &entry.artist,
                                                SHELF_CARD_W,
                                                SHELF_CARD_H,
                                                palette,
                                                motion,
                                                dt,
                                                shelf_hover_morph_shape(
                                                    shelf_id,
                                                    idx,
                                                    classic.appearance.m3e.backdrop_seed,
                                                ),
                                                hover_tiles,
                                                input.artwork,
                                                if queue_open {
                                                    Some((input.row_drag, list_id, idx, track))
                                                } else {
                                                    None
                                                },
                                                false,
                                            );
                                            hover_repaint |= rep;
                                            if let Some(card_out) = out_opt {
                                                let menu_active = render_m3e_track_context_menu(
                                                    ui.ctx(),
                                                    ui.id().with((
                                                        list_id,
                                                        "menu",
                                                        idx,
                                                        entry.track_id,
                                                    )),
                                                    &card_out.card_resp,
                                                    None,
                                                    track,
                                                    palette,
                                                    lang,
                                                    input.liked_ids,
                                                    input.downloads,
                                                    actions,
                                                    open_external_url,
                                                );
                                                if card_out.card_resp.clicked() && !menu_active {
                                                    actions.play_history_entry =
                                                        Some(entry.clone());
                                                }
                                            }
                                        }
                                    });
                                    if queue_open {
                                        crate::ui::row_drag::carry(
                                            ui,
                                            input.row_drag,
                                            list_id,
                                            &m3e_drag_theme(&classic.theme, palette, is_dark),
                                            input.artwork,
                                        );
                                    }
                                });
                        });
                });
                arrive_idx += 1;
            }

            // 4. Quick Picks single-row horizontal carousel (`SmoothShelfState`).
            if !input.home_feed.quick_picks.is_empty() {
                crate::ui::arrive::item(ui, since, arrive_idx, crate::ui::arrive::RISE, |ui| {
                    Frame::new()
                        .fill(unorm_tint(palette.surface_container_low, 0.90))
                        .corner_radius(card_r)
                        .inner_margin(Margin::same(18))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            let shelf_id = "m3e_home_quick_picks";
                            render_m3e_shelf_header(
                                ui,
                                palette,
                                &classic.theme,
                                i18n::tr(lang, "Gợi ý nhanh", "Quick Picks"),
                                shelf_id,
                            );
                            ui.add_space(10.0);
                            hover_repaint |= render_m3e_track_shelf(
                                ui,
                                shelf_id,
                                &classic.theme,
                                &input.home_feed.quick_picks,
                                palette,
                                lang,
                                is_dark,
                                motion,
                                dt,
                                classic.appearance.m3e.backdrop_seed,
                                queue_open,
                                reset_scroll,
                                hover_tiles,
                                input.liked_ids,
                                input.downloads,
                                input.artwork,
                                input.row_drag,
                                actions,
                                open_external_url,
                            );
                        });
                });
                arrive_idx += 1;
            }

            // 5. Interleaved Single Tracks (compact playable rows with click-to-play, context menu & drag-to-queue).
            if !single_tracks.is_empty() {
                crate::ui::arrive::item(ui, since, arrive_idx, crate::ui::arrive::RISE, |ui| {
                    Frame::new()
                        .fill(unorm_tint(palette.surface_container_low, 0.90))
                        .corner_radius(card_r)
                        .inner_margin(Margin::same(18))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(
                                RichText::new(i18n::m3e_text(lang, M3eTextKey::HomeSingles))
                                    .font(font_semibold(ui.ctx(), 17.0))
                                    .color(palette.on_surface),
                            );
                            ui.add_space(10.0);
                            render_home_single_tracks_grid(
                                ui,
                                single_tracks,
                                input.state.active_track.as_ref().map(|t| t.id),
                                palette,
                                lang,
                                is_dark,
                                queue_open,
                                input.liked_ids,
                                input.downloads,
                                &classic.theme,
                                input.artwork,
                                input.row_drag,
                                actions,
                                open_external_url,
                            );
                        });
                });
                arrive_idx += 1;
            }

            // 6. Remaining Mixed Selections (`Similar`, `Artists to watch out for`, `Trending by genre`, ...).
            for (s_idx, shelf) in mixed_shelves.filter(|(_, shelf)| !is_personalized(shelf)) {
                hover_repaint |= render_m3e_mixed_selection_card(
                    ui,
                    since,
                    arrive_idx,
                    shelf,
                    &cache.mixed_shelves[s_idx],
                    palette,
                    card_r,
                    motion,
                    dt,
                    classic,
                    queue_open,
                    reset_scroll,
                    hover_tiles,
                    input.artwork,
                    actions,
                );
                arrive_idx += 1;
            }

            if arrive_idx == 1 {
                Frame::new()
                    .fill(unorm_tint(palette.surface_container_low, 0.88))
                    .corner_radius(card_r)
                    .inner_margin(Margin::same(24))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(
                            RichText::new(i18n::m3e_text(lang, M3eTextKey::NoTracksYet))
                                .font(font_body(ui.ctx(), 14.0))
                                .color(palette.on_surface_variant),
                        );
                    });
            }
        });
    });
    (hover_repaint, coarse_clock)
}

#[allow(clippy::too_many_arguments)]
fn render_home_single_tracks_grid(
    ui: &mut egui::Ui,
    tracks: &[&Track],
    active_track_id: Option<u64>,
    palette: &M3ePalette,
    lang: AppLanguage,
    is_dark: bool,
    queue_open: bool,
    liked_ids: &HashSet<u64>,
    downloads: &crate::ui::state::DownloadsUiState,
    theme: &crate::ui::classic::theme::BongTheme,
    artwork: &mut ArtworkCache,
    row_drag: &mut Option<crate::ui::row_drag::RowDrag>,
    actions: &mut ViewsActions,
    open_external_url: &mut Option<String>,
) {
    let list_id = Id::new("m3e_home_singles_drag");
    let avail_w = ui.available_width().max(240.0);
    let two_cols = avail_w >= 640.0 && tracks.len() > 1;
    let gap = 12.0;
    let step = if two_cols { 2 } else { 1 };

    for pair_start in (0..tracks.len()).step_by(step) {
        let (row_rect, _) = ui.allocate_exact_size(vec2(avail_w, 54.0), Sense::hover());
        if !ui.is_rect_visible(row_rect) {
            continue;
        }
        let cells: [Option<Rect>; 2] = if two_cols {
            let (l, r) = split_two_column_row(row_rect, gap);
            [Some(l), Some(r)]
        } else {
            [Some(row_rect), None]
        };

        for (col, maybe_cell) in cells.into_iter().enumerate() {
            let Some(cell_rect) = maybe_cell else {
                continue;
            };
            let idx = pair_start + col;
            if idx >= tracks.len() {
                break;
            }
            let track = tracks[idx];
            crate::ui::classic::queue::child_no_advance(
                ui,
                UiBuilder::new()
                    .id_salt(("m3e_home_single_cell", idx, track.id))
                    .max_rect(cell_rect),
                |ui| {
                    ui.set_clip_rect(cell_rect.intersect(ui.clip_rect()));
                    if queue_open {
                        crate::ui::row_drag::grip_rect(
                            ui, row_drag, list_id, idx, track, cell_rect,
                        );
                    }
                    let resp = ui
                        .interact(
                            cell_rect,
                            ui.id().with(("m3e_home_single_click", idx, track.id)),
                            Sense::click(),
                        )
                        .on_hover_cursor(CursorIcon::PointingHand);
                    let is_active = active_track_id == Some(track.id);
                    let bg = if is_active {
                        palette.secondary_container
                    } else if resp.hovered() {
                        unorm_tint(palette.on_surface, 0.08)
                    } else {
                        unorm_tint(palette.surface_container, 0.65)
                    };
                    ui.painter()
                        .rect_filled(cell_rect, CornerRadius::same(14), bg);

                    let thumb_rect = Rect::from_center_size(
                        pos2(cell_rect.left() + 26.0, cell_rect.center().y),
                        vec2(38.0, 38.0),
                    );
                    paint_simple_thumb(
                        ui,
                        thumb_rect,
                        track.artwork_url.as_deref(),
                        artwork,
                        palette,
                    );

                    let dur_color = if is_active {
                        palette.on_secondary_container
                    } else {
                        palette.on_surface_variant
                    };
                    let dur_g = ui.painter().layout_no_wrap(
                        format_duration_ms(track.duration_ms),
                        controls::font_mono_bold(ui.ctx(), 11.0),
                        dur_color,
                    );
                    let dur_x =
                        (cell_rect.right() - 12.0 - dur_g.size().x).max(thumb_rect.right() + 24.0);
                    ui.painter().galley(
                        pos2(dur_x, cell_rect.center().y - dur_g.size().y * 0.5),
                        dur_g,
                        dur_color,
                    );

                    let text_rect = Rect::from_min_max(
                        pos2(thumb_rect.right() + 10.0, cell_rect.top() + 7.0),
                        pos2((dur_x - 8.0).max(thumb_rect.right() + 20.0), cell_rect.bottom() - 7.0),
                    );
                    let mut artist_clicked = false;
                    crate::ui::classic::queue::child_no_advance(
                        ui,
                        UiBuilder::new()
                            .id_salt(("m3e_home_single_txt", idx, track.id))
                            .max_rect(text_rect)
                            .layout(Layout::top_down(Align::LEFT)),
                        |ui| {
                            ui.set_clip_rect(text_rect.intersect(ui.clip_rect()));
                            ui.spacing_mut().item_spacing.y = 1.0;
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&track.title)
                                        .font(font_semibold(ui.ctx(), 13.0))
                                        .color(if is_active {
                                            palette.on_secondary_container
                                        } else {
                                            palette.on_surface
                                        }),
                                )
                                .truncate()
                                .selectable(false),
                            );
                            let link_col = palette.primary;
                            let art_hovered = ui.rect_contains_pointer(text_rect);
                            let art_col = if art_hovered || is_active {
                                link_col
                            } else {
                                dur_color
                            };
                            let art_resp = controls::render_artist_link(
                                ui,
                                &track.artist,
                                art_col,
                                link_col,
                                is_active,
                                1.0,
                            );
                            if art_resp.clicked() {
                                actions.open_artist_by_name =
                                    Some((track.artist.clone(), track.permalink_url.clone()));
                                artist_clicked = true;
                            }
                        },
                    );
                    let menu_active = render_m3e_track_context_menu(
                        ui.ctx(),
                        ui.id().with((list_id, "menu", idx, track.id)),
                        &resp,
                        None,
                        track,
                        palette,
                        lang,
                        liked_ids,
                        downloads,
                        actions,
                        open_external_url,
                    );
                    if resp.clicked() && !artist_clicked && !menu_active {
                        let queue = tracks.iter().copied().cloned().collect();
                        actions.set_queue_and_play = Some((queue, idx));
                    }
                },
            );
        }
        ui.add_space(6.0);
    }
    if queue_open {
        crate::ui::row_drag::carry(
            ui,
            row_drag,
            list_id,
            &m3e_drag_theme(theme, palette, is_dark),
            artwork,
        );
    }
}

fn render_m3e_shelf_header(
    ui: &mut egui::Ui,
    palette: &M3ePalette,
    theme: &crate::ui::classic::theme::BongTheme,
    title: &str,
    shelf_id: &str,
) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(title)
                .font(font_display_tall(ui.ctx(), 19.0))
                .color(palette.on_surface),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            shelf::render_shelf_steppers(ui, theme, shelf_id);
        });
    });
}

fn shelf_hover_morph_shape(shelf_salt: &str, row_idx: usize, seed: u64) -> M3eShapeKind {
    let salt_hash = shelf_salt
        .bytes()
        .fold(seed, |acc, b| acc.wrapping_mul(31).wrapping_add(u64::from(b)));
    shapes::seeded_official_shape(salt_hash, row_idx)
}

struct ShelfCardOutput {
    art_resp: egui::Response,
    text_resp: egui::Response,
    card_resp: egui::Response,
}

#[allow(clippy::too_many_arguments)]
fn render_m3e_shelf_card(
    ui: &mut egui::Ui,
    salt_tag: &str,
    item_id: u64,
    idx: usize,
    tile_key: u64,
    artwork_url: Option<&str>,
    fallback_icon: IconKey,
    title: &str,
    subtitle: &str,
    card_w: f32,
    row_h: f32,
    palette: &M3ePalette,
    motion: bong::config::M3eMotionPreset,
    dt: f32,
    hover_target: M3eShapeKind,
    hover_tiles: &mut HashMap<u64, HoverMorphTileState>,
    artwork: &mut ArtworkCache,
    drag_source: Option<(&mut Option<crate::ui::row_drag::RowDrag>, Id, usize, &Track)>,
    plays_playlist: bool,
) -> (bool, Option<ShelfCardOutput>) {
    let mut needs_repaint = false;
    let mut card_out = None;
    ui.allocate_ui_with_layout(
        vec2(card_w, row_h),
        Layout::top_down(Align::LEFT),
        |ui| {
            ui.set_min_size(vec2(card_w, row_h));
            ui.set_max_size(vec2(card_w, row_h));
            let cell_rect = ui.max_rect();
            if !ui.is_rect_visible(cell_rect) {
                return;
            }
            ui.set_clip_rect(cell_rect.intersect(ui.clip_rect()));

            if let Some((drag, list_id, drag_idx, track)) = drag_source {
                crate::ui::row_drag::grip_rect(ui, drag, list_id, drag_idx, track, cell_rect);
            }

            let art_dim = (card_w - 10.0).max(40.0);
            let art_rect = Rect::from_min_size(
                pos2(cell_rect.left() + 5.0, cell_rect.top() + 5.0),
                Vec2::splat(art_dim),
            );
            let text_rect = Rect::from_min_max(
                pos2(cell_rect.left() + 4.0, art_rect.bottom() + 6.0),
                pos2(cell_rect.right() - 4.0, cell_rect.bottom()),
            );

            let art_resp = ui
                .interact(
                    art_rect,
                    ui.id().with((salt_tag, "art", item_id, idx)),
                    Sense::click(),
                )
                .on_hover_cursor(CursorIcon::PointingHand);
            let text_resp = ui
                .interact(
                    text_rect,
                    ui.id().with((salt_tag, "txt", item_id, idx)),
                    Sense::click(),
                )
                .on_hover_cursor(CursorIcon::PointingHand);
            let hovered = if plays_playlist {
                art_resp.hovered()
            } else {
                art_resp.hovered() || text_resp.hovered()
            };
            let st = hover_tiles.entry(tile_key).or_default();
            needs_repaint |= st.step(hovered, motion, dt);

            let tex_id = artwork_url.and_then(|u| artwork.get_or_request(ui.ctx(), u));
            paint_hover_morph_tile(
                ui.painter(),
                art_rect,
                M3eShapeKind::Squircle,
                hover_target,
                st.hover_spring.value,
                tex_id,
                palette.secondary_container,
                palette,
            );
            if tex_id.is_none() && st.hover_spring.value < 0.2 {
                vector::paint_icon(
                    ui.painter(),
                    fallback_icon,
                    art_rect.center(),
                    22.0,
                    palette.on_secondary_container,
                );
            }

            ui.scope_builder(
                UiBuilder::new()
                    .id_salt((salt_tag, "cap", item_id, idx))
                    .max_rect(text_rect)
                    .layout(Layout::top_down(Align::LEFT)),
                |ui| {
                    ui.set_clip_rect(text_rect.intersect(ui.clip_rect()));
                    ui.set_max_width(text_rect.width());
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.add(
                        egui::Label::new(
                            RichText::new(title)
                                .font(font_semibold(ui.ctx(), 13.0))
                                .color(palette.on_surface),
                        )
                        .truncate()
                        .selectable(false),
                    );
                    ui.add(
                        egui::Label::new(
                            RichText::new(subtitle)
                                .font(font_body(ui.ctx(), 11.5))
                                .color(palette.on_surface_variant),
                        )
                        .truncate()
                        .selectable(false),
                    );
                },
            );
            let card_resp = art_resp.union(text_resp.clone());
            card_out = Some(ShelfCardOutput {
                art_resp,
                text_resp,
                card_resp,
            });
        },
    );
    (needs_repaint, card_out)
}

#[allow(clippy::too_many_arguments)]
fn render_m3e_track_shelf(
    ui: &mut egui::Ui,
    shelf_id: &str,
    theme: &crate::ui::classic::theme::BongTheme,
    tracks: &[Track],
    palette: &M3ePalette,
    lang: AppLanguage,
    is_dark: bool,
    motion: bong::config::M3eMotionPreset,
    dt: f32,
    decor_seed: u64,
    queue_open: bool,
    reset_scroll: bool,
    hover_tiles: &mut HashMap<u64, HoverMorphTileState>,
    liked_ids: &HashSet<u64>,
    downloads: &crate::ui::state::DownloadsUiState,
    artwork: &mut ArtworkCache,
    row_drag: &mut Option<crate::ui::row_drag::RowDrag>,
    actions: &mut ViewsActions,
    open_external_url: &mut Option<String>,
) -> bool {
    let mut needs_repaint = false;
    let card_w = SHELF_CARD_W;
    let gap = SHELF_CARD_GAP;
    let row_h = SHELF_CARD_H;
    let list_id = Id::new((shelf_id, "drag"));

    SmoothShelf::new(shelf_id, theme)
        .card_stride(card_w + gap)
        .reset(reset_scroll)
        .drag_scroll(!queue_open)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (idx, track) in tracks.iter().take(24).enumerate() {
                    let (rep, out_opt) = render_m3e_shelf_card(
                        ui,
                        "m3e_home_track",
                        track.id,
                        idx,
                        track.id ^ 0xA5A5,
                        track.artwork_url.as_deref(),
                        IconKey::MusicNote,
                        &track.title,
                        &track.artist,
                        card_w,
                        row_h,
                        palette,
                        motion,
                        dt,
                        shelf_hover_morph_shape(shelf_id, idx, decor_seed),
                        hover_tiles,
                        artwork,
                        if queue_open {
                            Some((row_drag, list_id, idx, track))
                        } else {
                            None
                        },
                        false,
                    );
                    needs_repaint |= rep;
                    if let Some(card_out) = out_opt {
                        let menu_active = render_m3e_track_context_menu(
                            ui.ctx(),
                            ui.id().with((list_id, "menu", idx, track.id)),
                            &card_out.card_resp,
                            None,
                            track,
                            palette,
                            lang,
                            liked_ids,
                            downloads,
                            actions,
                            open_external_url,
                        );
                        if card_out.card_resp.clicked() && !menu_active {
                            actions.set_queue_and_play = Some((tracks.to_vec(), idx));
                        }
                    }
                }
            });
            if queue_open {
                crate::ui::row_drag::carry(
                    ui,
                    row_drag,
                    list_id,
                    &m3e_drag_theme(theme, palette, is_dark),
                    artwork,
                );
            }
        });
    needs_repaint
}

#[allow(clippy::too_many_arguments)]
fn render_m3e_playlist_shelf(
    ui: &mut egui::Ui,
    shelf_id: &str,
    theme: &crate::ui::classic::theme::BongTheme,
    playlists: &[PlaylistSummary],
    palette: &M3ePalette,
    motion: bong::config::M3eMotionPreset,
    dt: f32,
    decor_seed: u64,
    queue_open: bool,
    reset_scroll: bool,
    hover_tiles: &mut HashMap<u64, HoverMorphTileState>,
    artwork: &mut ArtworkCache,
    actions: &mut ViewsActions,
) -> bool {
    let mut needs_repaint = false;
    let card_w = SHELF_CARD_W;
    let gap = SHELF_CARD_GAP;
    let row_h = SHELF_CARD_H;

    SmoothShelf::new(shelf_id, theme)
        .card_stride(card_w + gap)
        .reset(reset_scroll)
        .drag_scroll(!queue_open)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (idx, pl) in playlists.iter().take(24).enumerate() {
                    let (rep, out_opt) = render_m3e_shelf_card(
                        ui,
                        "m3e_home_pl",
                        pl.id,
                        idx,
                        pl.id ^ 0x5A5A,
                        pl.artwork_url.as_deref(),
                        IconKey::Library,
                        &pl.title,
                        &pl.creator,
                        card_w,
                        row_h,
                        palette,
                        motion,
                        dt,
                        shelf_hover_morph_shape(shelf_id, idx, decor_seed),
                        hover_tiles,
                        artwork,
                        None,
                        true,
                    );
                    needs_repaint |= rep;
                    if let Some(card_out) = out_opt {
                        if card_out.art_resp.clicked() {
                            actions.play_playlist = Some(pl.clone());
                        } else if card_out.text_resp.clicked() {
                            actions.open_playlist_detail = Some(pl.clone());
                        }
                    }
                }
            });
        });
    needs_repaint
}

#[allow(clippy::too_many_arguments)]
fn render_explore_tab(
    ui: &mut egui::Ui,
    palette: &M3ePalette,
    lang: AppLanguage,
    is_dark: bool,
    card_r: CornerRadius,
    motion: bong::config::M3eMotionPreset,
    classic: &ClassicShell,
    queue_open: bool,
    reset_scroll: bool,
    kind_group: &mut DynamicButtonGroupState,
    genre_group: &mut DynamicButtonGroupState,
    input: &mut ClassicFrameInput<'_>,
    actions: &mut ViewsActions,
    open_external_url: &mut Option<String>,
) -> bool {
    let mut needs_repaint = false;
    m3e_page_scroll(
        ui,
        "m3e_explore_scroll",
        reset_scroll,
        palette.bg_base,
        classic.appearance.m3e.player_bar_style,
        |ui| {
        m3e_page_content_margin(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 14.0;

            // Keep top filter header & genre chips 100% stationary during partial loading/switching.
            Frame::new()
                .fill(unorm_tint(palette.surface_container_low, 0.90))
                .corner_radius(card_r)
                .inner_margin(Margin::same(18))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let kind_opts = [
                        (ChartKind::Top, i18n::chart_kind_label(lang, ChartKind::Top)),
                        (
                            ChartKind::Trending,
                            i18n::chart_kind_label(lang, ChartKind::Trending),
                        ),
                    ];
                    let (picked_kind, kind_rep) = m3e_connected_button_group(
                        ui,
                        "m3e_explore_kind_group",
                        &kind_opts,
                        input.explore_state.kind,
                        40.0,
                        palette,
                        motion,
                        kind_group,
                    );
                    needs_repaint |= kind_rep;
                    if let Some(kind) = picked_kind {
                        actions.select_explore_kind = Some(kind);
                    }

                    ui.add_space(10.0);
                    let genre_opts: [(&str, &str); EXPLORE_GENRES.len()] =
                        std::array::from_fn(|i| {
                            let genre = &EXPLORE_GENRES[i];
                            (genre.id, i18n::explore_genre_label(lang, genre))
                        });
                    let (picked_genre, genre_rep) = m3e_filter_chips(
                        ui,
                        "m3e_explore_genre_group",
                        &genre_opts,
                        input.explore_state.selected_genre_id,
                        palette,
                        motion,
                        genre_group,
                    );
                    needs_repaint |= genre_rep;
                    if let Some(genre_id) = picked_genre.filter(|id| *id != input.explore_state.selected_genre_id) {
                        actions.select_explore_genre = Some(genre_id);
                    }
                });

            let tracks = input.explore_state.current_tracks();
            let explore_loading = input.explore_state.is_loading_current() && tracks.is_empty();
            let content_since = crate::ui::arrive::group(
                ui,
                (
                    "m3e_explore_content",
                    input.explore_state.kind,
                    input.explore_state.selected_genre_id,
                    !tracks.is_empty(),
                ),
            );
            let stable_min_h = (ui.available_height() - 16.0).clamp(260.0, 420.0);
            Frame::new()
                .fill(unorm_tint(palette.surface_container_low, 0.90))
                .corner_radius(card_r)
                .inner_margin(Margin::same(18))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.set_min_height(stable_min_h);
                    let active_genre_lbl = EXPLORE_GENRES
                        .iter()
                        .find(|g| g.id == input.explore_state.selected_genre_id)
                        .map(|g| i18n::explore_genre_label(lang, g))
                        .unwrap_or(input.explore_state.selected_genre_id);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        ui.label(
                            RichText::new(i18n::chart_kind_label(lang, input.explore_state.kind))
                                .font(font_display_round(ui.ctx(), 20.0))
                                .color(palette.on_surface),
                        );
                        ui.label(
                            RichText::new(format!("· {active_genre_lbl}"))
                                .font(font_body(ui.ctx(), 14.0))
                                .color(palette.on_surface_variant),
                        );
                    });
                    ui.add_space(6.0);
                    if explore_loading {
                        render_two_column_track_skeleton(ui, palette);
                        return;
                    }
                    if tracks.is_empty() {
                        ui.label(
                            RichText::new(i18n::m3e_text(lang, M3eTextKey::NoTracksYet))
                                .font(font_body(ui.ctx(), 14.0))
                                .color(palette.on_surface_variant),
                        );
                        return;
                    }

                    crate::ui::arrive::item(ui, content_since, 0, crate::ui::arrive::RISE, |ui| {
                        // 2-column numbered chart rows: Explicit Rect Allocation + Strict Clip + Row Dissolve.
                        let gap = 14.0;
                        let avail_w = ui.available_width().max(260.0);
                        let list_id = Id::new("m3e_explore_drag");
                        for pair_start in (0..tracks.len()).step_by(2) {
                            let (full_row_rect, _) =
                                ui.allocate_exact_size(vec2(avail_w, 60.0), Sense::hover());
                            if !ui.is_rect_visible(full_row_rect) {
                                ui.add_space(6.0);
                                continue;
                            }
                            let (left_rect, right_rect) =
                                split_two_column_row(full_row_rect, gap);
                            for (col, cell_rect) in [left_rect, right_rect].into_iter().enumerate() {
                                let idx = pair_start + col;
                                if idx >= tracks.len() {
                                    break;
                                }
                                let track = &tracks[idx];
                                crate::ui::classic::queue::child_no_advance(
                                    ui,
                                    UiBuilder::new()
                                        .id_salt(("m3e_explore_cell", idx))
                                        .max_rect(cell_rect),
                                    |ui| {
                                        ui.set_clip_rect(cell_rect.intersect(ui.clip_rect()));
                                        if queue_open {
                                            crate::ui::row_drag::grip_rect(
                                                ui,
                                                input.row_drag,
                                                list_id,
                                                idx,
                                                track,
                                                cell_rect,
                                            );
                                        }
                                        let resp = ui
                                            .interact(
                                                cell_rect,
                                                ui.id().with(("m3e_explore_click", idx)),
                                                Sense::click(),
                                            )
                                            .on_hover_cursor(CursorIcon::PointingHand);
                                        let is_active = input
                                            .state
                                            .active_track
                                            .as_ref()
                                            .is_some_and(|t| t.id == track.id);
                                        if is_active || resp.hovered() {
                                            let bg = if is_active {
                                                palette.secondary_container
                                            } else {
                                                unorm_tint(palette.on_surface, 0.08)
                                            };
                                            ui.painter().rect_filled(
                                                cell_rect,
                                                CornerRadius::same(14),
                                                bg,
                                            );
                                        }

                                        ui.painter().text(
                                            pos2(cell_rect.left() + 18.0, cell_rect.center().y),
                                            Align2::CENTER_CENTER,
                                            format!("{:02}", idx + 1),
                                            font_display(ui.ctx(), 17.0),
                                            palette.tertiary,
                                        );
                                        let thumb_rect = Rect::from_center_size(
                                            pos2(cell_rect.left() + 56.0, cell_rect.center().y),
                                            vec2(42.0, 42.0),
                                        );
                                        paint_simple_thumb(
                                            ui,
                                            thumb_rect,
                                            track.artwork_url.as_deref(),
                                            input.artwork,
                                            palette,
                                        );

                                        let chip_txt = format_duration_ms(track.duration_ms);
                                        let chip_fg = palette.on_primary_container;
                                        let chip_g = ui.painter().layout_no_wrap(
                                            chip_txt,
                                            font_mono_bold(ui.ctx(), 10.5),
                                            chip_fg,
                                        );
                                        let chip_w = chip_g.size().x + 14.0;
                                        let chip_rect = Rect::from_center_size(
                                            pos2(
                                                (cell_rect.right() - chip_w * 0.5 - 8.0)
                                                    .max(thumb_rect.right() + chip_w * 0.5 + 16.0),
                                                cell_rect.center().y,
                                            ),
                                            vec2(chip_w, 22.0),
                                        );
                                        ui.painter().rect_filled(
                                            chip_rect,
                                            CornerRadius::same(11),
                                            palette.primary_container,
                                        );
                                        ui.painter().galley(
                                            chip_rect.center() - chip_g.size() * 0.5,
                                            chip_g,
                                            chip_fg,
                                        );

                                        let text_left = thumb_rect.right() + 10.0;
                                        let text_right =
                                            (chip_rect.left() - 8.0).max(text_left + 12.0);
                                        let text_rect = Rect::from_min_max(
                                            pos2(text_left, cell_rect.top() + 6.0),
                                            pos2(text_right, cell_rect.bottom() - 6.0),
                                        );
                                        let mut artist_clicked = false;
                                        crate::ui::classic::queue::child_no_advance(
                                            ui,
                                            UiBuilder::new()
                                                .id_salt(("m3e_explore_row", idx))
                                                .max_rect(text_rect)
                                                .layout(Layout::top_down(Align::LEFT)),
                                            |ui| {
                                                ui.set_clip_rect(
                                                    text_rect.intersect(ui.clip_rect()),
                                                );
                                                ui.spacing_mut().item_spacing.y = 2.0;
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(&track.title)
                                                            .font(font_semibold(
                                                                ui.ctx(),
                                                                13.0,
                                                            ))
                                                            .color(palette.on_surface),
                                                    )
                                                    .truncate(),
                                                );
                                                let link_col = palette.primary;
                                                let art_col = if ui.rect_contains_pointer(text_rect)
                                                    || is_active
                                                {
                                                    link_col
                                                } else {
                                                    palette.on_surface_variant
                                                };
                                                let art_resp = controls::render_artist_link(
                                                    ui,
                                                    &track.artist,
                                                    art_col,
                                                    link_col,
                                                    is_active,
                                                    1.0,
                                                );
                                                if art_resp.clicked() {
                                                    actions.open_artist_by_name = Some((
                                                        track.artist.clone(),
                                                        track.permalink_url.clone(),
                                                    ));
                                                    artist_clicked = true;
                                                }
                                            },
                                        );
                                        let menu_active = render_m3e_track_context_menu(
                                            ui.ctx(),
                                            ui.id().with((
                                                list_id,
                                                "menu",
                                                idx,
                                                track.id,
                                            )),
                                            &resp,
                                            None,
                                            track,
                                            palette,
                                            lang,
                                            input.liked_ids,
                                            input.downloads,
                                            actions,
                                            open_external_url,
                                        );
                                        if resp.clicked() && !artist_clicked && !menu_active {
                                            actions.set_queue_and_play =
                                                Some((tracks.to_vec(), idx));
                                        }
                                    },
                                );
                            }
                            ui.add_space(6.0);
                        }
                        if queue_open {
                            crate::ui::row_drag::carry(
                                ui,
                                input.row_drag,
                                list_id,
                                &m3e_drag_theme(&classic.theme, palette, is_dark),
                                input.artwork,
                            );
                        }

                        if input
                            .explore_state
                            .current_page()
                            .is_some_and(|p| p.next_href.is_some())
                        {
                            ui.add_space(8.0);
                            if m3e_pill_action_button(
                                ui,
                                i18n::tr(lang, "Tải thêm", "Load more"),
                                false,
                                palette.primary,
                                palette.on_primary,
                                palette.surface_container_high,
                                palette.on_surface,
                                34.0,
                            )
                            .clicked()
                            {
                                actions.load_more_explore = true;
                            }
                        }
                    });
            });
        });
    });
    needs_repaint
}

fn dismiss_search_suggestions(search: &mut SearchBarState) {
    search.suggestions.clear();
    search.suggestions_open = false;
    search.suggestion_selected = None;
    search.pending_suggest_query = None;
    search.last_typed_at = None;
    // Invalidate results already on their way back from the worker.
    search.suggest_gen = search.suggest_gen.wrapping_add(1);
}

fn render_search_pill(
    ui: &mut egui::Ui,
    search_rect: Rect,
    palette: &M3ePalette,
    lang: AppLanguage,
    [island_fill, search_bg]: [Color32; 2],
    search: &mut SearchBarState,
    edit_id: Id,
) -> (Rect, Option<String>) {
    const CONTENT_INSET: f32 = 12.0;
    const ICON_WIDTH: f32 = 16.0;
    const CLEAR_WIDTH: f32 = 16.0;
    const GAP: f32 = 6.0;

    let ctx = ui.ctx().clone();
    let ime_event = ctx.input(|i| {
        i.events
            .iter()
            .any(|event| matches!(event, egui::Event::Ime(_)))
    });
    let key = |key| ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, key));
    if std::mem::take(&mut search.focus_requested) {
        ctx.memory_mut(|m| m.request_focus(edit_id));
    }
    if ctx.memory(|m| m.has_focus(edit_id)) && !ime_event {
        if key(egui::Key::Escape) {
            dismiss_search_suggestions(search);
            ctx.memory_mut(|m| m.surrender_focus(edit_id));
        } else if search.suggestions_open && !search.suggestions.is_empty() {
            let len = search.suggestions.len();
            if key(egui::Key::ArrowDown) {
                search.suggestion_selected =
                    Some(search.suggestion_selected.map_or(0, |i| (i + 1) % len));
            } else if key(egui::Key::ArrowUp) {
                search.suggestion_selected = Some(
                    search
                        .suggestion_selected
                        .map_or(len - 1, |i| (i + len - 1) % len),
                );
            }
        }
    }
    let enter = !ime_event && ctx.memory(|m| m.has_focus(edit_id)) && key(egui::Key::Enter);

    ui.set_min_size(search_rect.size());
    let inner_rect = search_rect.shrink(TOP_PILL_INSET);
    ui.painter().rect_filled(search_rect, CornerRadius::same(21), island_fill);
    ui.painter().rect_filled(inner_rect, CornerRadius::same(17), search_bg);

    let icon = Rect::from_center_size(
        pos2(inner_rect.left() + CONTENT_INSET + ICON_WIDTH * 0.5, inner_rect.center().y),
        vec2(ICON_WIDTH, 22.0),
    );
    let clear = Rect::from_center_size(
        pos2(inner_rect.right() - CONTENT_INSET - CLEAR_WIDTH * 0.5, inner_rect.center().y),
        vec2(CLEAR_WIDTH, 22.0),
    );
    // Register the pill first so the text edit and Clear button receive their own clicks.
    let pill = ui
        .interact(
            inner_rect,
            edit_id.with("pill"),
            Sense::click() - Sense::focusable_noninteractive(),
        )
        .on_hover_cursor(CursorIcon::Text);
    vector::paint_icon(ui.painter(), IconKey::Search, icon.center(), 14.0, palette.on_surface_variant);

    let font = font_body(&ctx, 12.5);
    let galley_h = ctx.fonts(|fonts| fonts.row_height(&font));
    let edit_rect = Rect::from_min_size(
        pos2(
            icon.right() + GAP,
            inner_rect.top() + ((inner_rect.height() - galley_h) * 0.5).round(),
        ),
        vec2((clear.left() - GAP - icon.right() - GAP).max(0.0), galley_h),
    );
    let response = ui.put(
        edit_rect,
        TextEdit::singleline(&mut search.query_input)
            .id(edit_id)
            .hint_text(i18n::m3e_text(lang, M3eTextKey::GlobalSearchHint))
            .font(font)
            .frame(false)
            .margin(Margin::ZERO)
            .desired_width(edit_rect.width())
            .return_key(None),
    );
    if pill.clicked()
        && pill.interact_pointer_pos().is_some_and(|pos| {
            search.query_input.is_empty() || !clear.contains(pos)
        })
    {
        ctx.memory_mut(|m| m.request_focus(edit_id));
    }
    if response.has_focus() {
        ctx.memory_mut(|m| {
            m.set_focus_lock_filter(
                edit_id,
                egui::EventFilter {
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    escape: true,
                    ..Default::default()
                },
            )
        });
    }
    if response.changed() {
        dismiss_search_suggestions(search);
        let query = search.query_input.trim();
        if query.len() >= 2 && !looks_like_soundcloud_url(query) {
            search.pending_suggest_query = Some(query.to_owned());
            search.last_typed_at = Some(Instant::now());
        }
    }
    if !search.query_input.is_empty() {
        let button = ui.interact(clear, edit_id.with("clear"), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        vector::paint_icon(ui.painter(), IconKey::Close, clear.center(), 10.0, palette.on_surface_variant);
        if button.clicked() {
            search.query_input.clear();
            dismiss_search_suggestions(search);
            response.request_focus();
        }
    }
    let query = search.query_input.trim();
    let submitted = (enter && !query.is_empty()).then(|| {
        search
            .suggestion_selected
            .filter(|_| search.suggestions_open)
            .and_then(|i| search.suggestions.get(i).cloned())
            .unwrap_or_else(|| query.to_owned())
    });
    (search_rect, submitted)
}

fn render_search_suggestions(
    ctx: &egui::Context,
    palette: &M3ePalette,
    pill: Rect,
    search: &mut SearchBarState,
    labels: &mut Vec<CachedGalley<(FontId, Color32, f32)>>,
) -> Option<String> {
    let width = pill.width();
    let background = if ctx.style().visuals.dark_mode {
        palette.surface_container_highest
    } else {
        palette.surface_container_lowest
    };
    labels.resize_with(search.suggestions.len(), CachedGalley::default);
    let popup = M3eLayer::PopoverAndMenu
        .area_with(Id::new("m3e_search_suggestions"))
        .fixed_pos(pill.left_bottom() + vec2(0.0, 5.0))
        .default_size(vec2(width, 0.0))
        .movable(false)
        .fade_in(false)
        .show(ctx, |ui| {
            Frame::new()
                .fill(background)
                .stroke(Stroke::NONE)
                .corner_radius(CornerRadius::same(18))
                .inner_margin(Margin::same(6))
                .show(ui, |ui| {
                    let mut chosen = None;
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for (i, (suggestion, label)) in search.suggestions.iter().zip(labels).enumerate() {
                        let (row, response) =
                            ui.allocate_exact_size(vec2(width - 12.0, 32.0), Sense::click());
                        let response = response.on_hover_cursor(CursorIcon::PointingHand);
                        let selected = search.suggestion_selected == Some(i);
                        let (font, fg, icon_fg) = if selected {
                            ui.painter().rect_filled(row, 12.0, palette.secondary_container);
                            (
                                font_medium(ctx, 12.5),
                                palette.on_secondary_container,
                                palette.on_secondary_container,
                            )
                        } else {
                            if response.hovered() {
                                let hover = crate::ui::color::mix_rgb(background, palette.on_surface, 0.08);
                                ui.painter().rect_filled(row, 12.0, hover);
                            }
                            (font_body(ctx, 12.5), palette.on_surface, palette.on_surface_variant)
                        };
                        vector::paint_icon(
                            ui.painter(),
                            IconKey::Search,
                            pos2(row.left() + 18.0, row.center().y),
                            14.0,
                            icon_fg,
                        );
                        let text_width = (row.width() - 46.0).max(0.0);
                        let key = (font, fg, text_width);
                        let galley = label.layout(
                            ui,
                            |previous, text| previous == &key && text == suggestion,
                            || {
                                let mut job = egui::text::LayoutJob::simple_singleline(
                                    suggestion.clone(), key.0.clone(), fg,
                                );
                                job.wrap = egui::text::TextWrapping::truncate_at_width(text_width);
                                (key.clone(), job)
                            },
                        );
                        ui.painter().galley(
                            pos2(row.left() + 36.0, row.center().y - galley.size().y * 0.5),
                            galley,
                            fg,
                        );
                        if response.clicked() {
                            chosen = Some(suggestion.clone());
                        }
                    }
                    chosen
                })
                .inner
        });
    if ctx.input(|i| {
        i.pointer.any_pressed()
            && i.pointer
                .interact_pos()
                .is_some_and(|p| !pill.contains(p) && !popup.response.rect.contains(p))
    }) {
        dismiss_search_suggestions(search);
    }
    popup.inner
}

#[allow(clippy::too_many_arguments)]
fn render_search_tab(
    ui: &mut egui::Ui,
    palette: &M3ePalette,
    lang: AppLanguage,
    is_dark: bool,
    card_r: CornerRadius,
    decor_morph: Option<(u64, f32)>,
    classic: &mut ClassicShell,
    queue_open: bool,
    reset_scroll: bool,
    tab_group: &mut DynamicButtonGroupState,
    input: &mut ClassicFrameInput<'_>,
    actions: &mut ViewsActions,
    open_external_url: &mut Option<String>,
) -> bool {
    let since = crate::ui::arrive::group(ui, "m3e_search_group");
    let mut needs_repaint = false;

    m3e_page_scroll(
        ui,
        "m3e_search_scroll",
        reset_scroll,
        palette.bg_base,
        classic.appearance.m3e.player_bar_style,
        |ui| {
        m3e_page_content_margin(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 14.0;

            let tab_opts = SearchTab::ALL.map(|tab| (tab, i18n::search_tab_label(lang, tab)));
            let (picked_tab, tab_rep) = m3e_stationary_pill_tabs(
                ui,
                "m3e_search_tabs",
                &tab_opts,
                input.search_state.active_tab,
                36.0,
                palette,
                classic.appearance.m3e.motion_preset,
                tab_group,
            );
            needs_repaint |= tab_rep;
            if let Some(tab) = picked_tab {
                actions.select_search_tab = Some(tab);
            }

            let top = input
                .search_state
                .results
                .top_track
                .as_ref()
                .or_else(|| input.search_state.results.tracks.first());

            if let Some(top_track) = top {
                crate::ui::arrive::item(ui, since, 1, crate::ui::arrive::RISE, |ui| {
                    let top_list_id = Id::new("m3e_search_top_drag");
                    let m3e_cfg = &classic.appearance.m3e;
                    let decor_enabled =
                        m3e_cfg.block_decor_level != bong::config::M3eBlockDecorLevel::Off;
                    let card = Frame::new()
                        .fill(palette.primary_container)
                        .corner_radius(card_r)
                        .inner_margin(Margin::same(18))
                        .show(ui, |ui| {
                            // Reserve a watermark slot between the frame fill and the content.
                            let decor_slot =
                                decor_enabled.then(|| ui.painter().add(egui::Shape::Noop));
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                let (icon, _) =
                                    ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                                vector::paint_icon(
                                    ui.painter(),
                                    IconKey::Search,
                                    icon.center(),
                                    13.0,
                                    palette.primary,
                                );
                                ui.label(
                                    RichText::new(i18n::m3e_text(lang, M3eTextKey::TopResult))
                                        .font(font_medium(ui.ctx(), 12.0))
                                        .color(palette.on_primary_container),
                                );
                            });
                            ui.add_space(8.0);
                            let (row, _) = ui.allocate_exact_size(
                                vec2(ui.available_width(), 64.0),
                                Sense::hover(),
                            );
                            let mut play_ui = ui.new_child(
                                UiBuilder::new()
                                    .id_salt("play")
                                    .max_rect(row)
                                    .layout(Layout::right_to_left(Align::Center)),
                            );
                            let (play_rect, play) =
                                play_ui.allocate_exact_size(vec2(48.0, 48.0), Sense::click());
                            let play = play.on_hover_cursor(CursorIcon::PointingHand);
                            let play_bg = mix_rgb(
                                palette.primary,
                                palette.on_primary,
                                m3e_state_layer_alpha(&play),
                            );
                            ui.painter().rect_filled(play_rect, CornerRadius::same(24), play_bg);
                            vector::paint_icon(
                                ui.painter(),
                                IconKey::Play,
                                play_rect.center() + vec2(1.0, 0.0),
                                22.0,
                                palette.on_primary,
                            );
                            if play.hovered() {
                                controls::m3e_upward_tooltip(
                                    ui.ctx(),
                                    play_rect,
                                    i18n::tr(lang, "Phát ngay", "Play"),
                                    palette,
                                );
                            }
                            let cover = Rect::from_min_size(row.min, vec2(64.0, 64.0));
                            paint_simple_thumb(
                                ui,
                                cover,
                                top_track.artwork_url.as_deref(),
                                input.artwork,
                                palette,
                            );
                            let text_rect = Rect::from_min_max(
                                pos2(cover.right() + 12.0, row.top()),
                                pos2(play.rect.left() - 16.0, row.bottom()),
                            );
                            if text_rect.is_positive() {
                                let mut text = ui.new_child(
                                    UiBuilder::new()
                                        .id_salt("text")
                                        .max_rect(text_rect)
                                        .layout(Layout::top_down(Align::LEFT)),
                                );
                                text.set_clip_rect(text_rect.intersect(ui.clip_rect()));
                                text.spacing_mut().item_spacing.y = 4.0;
                                text.add(
                                    egui::Label::new(
                                        RichText::new(&top_track.title)
                                            .font(font_display(ui.ctx(), 20.0))
                                            .color(palette.on_primary_container),
                                    )
                                    .truncate()
                                    .selectable(false),
                                );
                                text.add(
                                    egui::Label::new(
                                        RichText::new(&top_track.artist)
                                            .font(font_body(ui.ctx(), 13.5))
                                            .color(unorm_tint(palette.on_primary_container, 0.85)),
                                    )
                                    .truncate()
                                    .selectable(false),
                                );
                            }
                            (play, decor_slot)
                        });
                    let (play, decor_slot) = card.inner;
                    if let Some(decor_slot) = decor_slot {
                        let layer = ui.layer_id();
                        let decor_index = ui.ctx().graphics_mut(|g| g.entry(layer).next_idx());
                        // Painted in the text ink color so the watermark never lowers contrast.
                        bento::paint_seeded_block_decor(
                            ui.painter(),
                            card.response.rect,
                            card_r,
                            m3e_cfg.block_decor_level,
                            "search_top_result",
                            decor_morph.map(|(ps, _)| ps),
                            m3e_cfg.block_decor_seed,
                            decor_morph.map_or(1.0, |(_, t)| t),
                            palette.on_primary_container,
                            0.08,
                            is_dark,
                        );
                        // The decor helper emits at most one clipped mesh. Move it into the
                        // reserved slot now that the frame's final bounds are known.
                        ui.ctx().graphics_mut(|g| {
                            let list = g.entry(layer);
                            let mut decor = None;
                            list.mutate_shape(decor_index, |entry| {
                                decor = Some((
                                    entry.clip_rect,
                                    std::mem::replace(&mut entry.shape, egui::Shape::Noop),
                                ));
                            });
                            if let Some((clip_rect, shape)) = decor {
                                list.set(decor_slot, clip_rect, shape);
                            }
                        });
                    }
                    let mut body_rect = card.response.rect;
                    body_rect.max.x = play.rect.left() - 8.0;
                    let card_resp = ui
                        .interact(body_rect, top_list_id.with("body"), Sense::click())
                        .on_hover_cursor(CursorIcon::PointingHand);
                    if queue_open {
                        crate::ui::row_drag::grip_rect(
                            ui,
                            input.row_drag,
                            top_list_id,
                            0,
                            top_track,
                            body_rect,
                        );
                        crate::ui::row_drag::carry(
                            ui,
                            input.row_drag,
                            top_list_id,
                            &m3e_drag_theme(&classic.theme, palette, is_dark),
                            input.artwork,
                        );
                    }
                    let menu_active = render_m3e_track_context_menu(
                        ui.ctx(),
                        ui.id().with(("m3e_top_result_menu", top_track.id)),
                        &card_resp,
                        None,
                        top_track,
                        palette,
                        lang,
                        input.liked_ids,
                        input.downloads,
                        actions,
                        open_external_url,
                    );
                    if play.clicked() || (card_resp.clicked() && !play.hovered() && !menu_active) {
                        actions.set_queue_and_play = Some((vec![top_track.clone()], 0));
                    }
                });
            }

            let results = &input.search_state.results;
            let tracks = &results.tracks;
            let playlists = &results.playlists;
            let artists = &results.artists;

            crate::ui::arrive::item(ui, since, 2, crate::ui::arrive::RISE, |ui| {
                Frame::new()
                    .fill(unorm_tint(palette.surface_container_low, 0.90))
                    .corner_radius(card_r)
                    .inner_margin(Margin::same(18))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        let show_tracks = matches!(
                            input.search_state.active_tab,
                            SearchTab::All | SearchTab::Tracks
                        );
                        let show_playlists = matches!(
                            input.search_state.active_tab,
                            SearchTab::All | SearchTab::Playlists
                        );
                        let show_artists = matches!(
                            input.search_state.active_tab,
                            SearchTab::All | SearchTab::Artists
                        );

                        if show_tracks && !tracks.is_empty() {
                            render_spacious_track_rows(
                                ui,
                                tracks,
                                input.state.active_track.as_ref().map(|t| t.id),
                                palette,
                                lang,
                                is_dark,
                                queue_open,
                                input.liked_ids,
                                input.downloads,
                                &classic.theme,
                                input.artwork,
                                input.row_drag,
                                actions,
                                open_external_url,
                                "m3e_search_tracks",
                                None,
                            );
                        }
                        if show_playlists && !playlists.is_empty() {
                            ui.add_space(8.0);
                            render_playlist_rows(
                                ui,
                                playlists,
                                palette,
                                input.artwork,
                                actions,
                                "m3e_search_pl",
                                None,
                            );
                        }
                        if show_artists && !artists.is_empty() {
                            ui.add_space(8.0);
                            render_artist_rows(
                                ui,
                                artists,
                                palette,
                                input.artwork,
                                actions,
                                "m3e_search_art",
                                None,
                            );
                        }
                        if tracks.is_empty() && playlists.is_empty() && artists.is_empty() {
                            ui.label(
                                RichText::new(i18n::tr(
                                    lang,
                                    "Nhập từ khóa để tìm nhạc trên SoundCloud",
                                    "Type a query to search SoundCloud",
                                ))
                                .font(font_body(ui.ctx(), 14.0))
                                .color(palette.on_surface_variant),
                            );
                        }
                        if input.search_state.active_next_href().is_some() {
                            ui.add_space(8.0);
                            if m3e_pill_action_button(
                                ui,
                                i18n::tr(lang, "Tải thêm", "Load more"),
                                false,
                                palette.primary,
                                palette.on_primary,
                                palette.surface_container_high,
                                palette.on_surface,
                                34.0,
                            )
                            .clicked()
                            {
                                actions.load_more_search = Some(input.search_state.active_tab);
                            }
                        }
                    });
            });
        });
    });
    needs_repaint
}

#[derive(Default)]
struct LibraryTracks {
    history: Vec<PlayHistoryEntry>,
    history_tracks: Vec<Track>,
    downloads: Vec<DownloadedTrack>,
    downloaded_tracks: Vec<Track>,
}

impl LibraryTracks {
    fn history(&mut self, entries: &[PlayHistoryEntry]) -> &[Track] {
        if self.history != entries {
            self.history.clear();
            self.history.extend_from_slice(entries);
            self.history_tracks.clear();
            self.history_tracks
                .extend(entries.iter().map(PlayHistoryEntry::to_track));
        }
        &self.history_tracks
    }

    fn downloads(&mut self, entries: &[DownloadedTrack]) -> &[Track] {
        if self.downloads != entries {
            self.downloads.clear();
            self.downloads.extend_from_slice(entries);
            self.downloaded_tracks.clear();
            self.downloaded_tracks
                .extend(entries.iter().map(DownloadedTrack::to_track));
        }
        &self.downloaded_tracks
    }
}

#[allow(clippy::too_many_arguments)]
fn render_library_tab(
    ui: &mut egui::Ui,
    palette: &M3ePalette,
    lang: AppLanguage,
    is_dark: bool,
    card_r: CornerRadius,
    classic: &mut ClassicShell,
    queue_open: bool,
    reset_scroll: bool,
    tab_group: &mut DynamicButtonGroupState,
    library_tracks: &mut LibraryTracks,
    input: &mut ClassicFrameInput<'_>,
    actions: &mut ViewsActions,
    open_external_url: &mut Option<String>,
) -> bool {
    let mut needs_repaint = false;
    m3e_page_scroll(
        ui,
        "m3e_library_scroll",
        reset_scroll,
        palette.bg_base,
        classic.appearance.m3e.player_bar_style,
        |ui| {
        m3e_page_content_margin(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 14.0;

            let subtabs = [
                (LibrarySubTab::Liked, i18n::tr(lang, "Đã thích", "Liked")),
                (LibrarySubTab::History, i18n::tr(lang, "Lịch sử", "History")),
                (
                    LibrarySubTab::Downloads,
                    i18n::tr(lang, "Đã tải xuống", "Downloads"),
                ),
                (LibrarySubTab::Playlists, "Playlist"),
                (
                    LibrarySubTab::Followings,
                    i18n::tr(lang, "Đang theo dõi", "Following"),
                ),
            ];

            // Top sub-tab pills remain 100% stationary when switching Library tabs.
            let (picked_sub, sub_rep) = m3e_stationary_pill_tabs(
                ui,
                "m3e_library_tabs",
                &subtabs,
                classic.library_subtab,
                36.0,
                palette,
                classic.appearance.m3e.motion_preset,
                tab_group,
            );
            needs_repaint |= sub_rep;
            if let Some(sub) = picked_sub {
                if classic.library_subtab != sub {
                    classic.library_subtab = sub;
                }
                actions.switch_library_subtab = Some(sub);
            }

            let has_items = match classic.library_subtab {
                LibrarySubTab::Liked => !input.liked_tracks.is_empty(),
                LibrarySubTab::History => !input.history.is_empty(),
                LibrarySubTab::Downloads => !input.downloads.items.is_empty(),
                LibrarySubTab::Playlists => !input.account.playlists.items.is_empty(),
                LibrarySubTab::Followings => !input.account.followings.items.is_empty(),
            };
            let content_since = crate::ui::arrive::group(
                ui,
                (
                    "m3e_library_content",
                    std::mem::discriminant(&classic.library_subtab),
                    has_items,
                ),
            );
            let stable_min_h = (ui.available_height() - 16.0).clamp(260.0, 420.0);
            Frame::new()
                .fill(unorm_tint(palette.surface_container_low, 0.90))
                .corner_radius(card_r)
                .inner_margin(Margin::same(18))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.set_min_height(stable_min_h);

                    let tracks_for_play_all = match classic.library_subtab {
                        LibrarySubTab::Liked => input.liked_tracks,
                        LibrarySubTab::History => library_tracks.history(input.history),
                        LibrarySubTab::Downloads => library_tracks.downloads(&input.downloads.items),
                        LibrarySubTab::Playlists | LibrarySubTab::Followings => &[],
                    };

                    ui.horizontal(|ui| {
                        let title = subtabs
                            .iter()
                            .find(|(s, _)| *s == classic.library_subtab)
                            .map_or("Library", |(_, l)| *l);
                        let sub_count = match classic.library_subtab {
                            LibrarySubTab::Liked => input.liked_tracks.len(),
                            LibrarySubTab::History => input.history.len(),
                            LibrarySubTab::Downloads => input.downloads.items.len(),
                            LibrarySubTab::Playlists => input.account.playlists.items.len(),
                            LibrarySubTab::Followings => input.account.followings.items.len(),
                        };
                        ui.label(
                            RichText::new(title)
                                .font(font_display_tall(ui.ctx(), 22.0))
                                .color(palette.on_surface),
                        );
                        ui.label(
                            RichText::new(format!(
                                "{sub_count} {}",
                                i18n::tr(lang, "mục", "items")
                            ))
                            .font(font_body(ui.ctx(), 13.5))
                            .color(palette.on_surface_variant),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if !tracks_for_play_all.is_empty()
                                && m3e_pill_action_button(
                                    ui,
                                    i18n::m3e_text(lang, M3eTextKey::PlayAll),
                                    true,
                                    palette.primary,
                                    palette.on_primary,
                                    palette.primary,
                                    palette.on_primary,
                                    34.0,
                                )
                                .clicked()
                            {
                                actions.set_queue_and_play =
                                    Some((tracks_for_play_all.to_vec(), 0));
                            }
                        });
                    });
                    ui.add_space(10.0);
                    let rows_since = content_since;

                        match classic.library_subtab {
                            LibrarySubTab::Liked
                            | LibrarySubTab::History
                            | LibrarySubTab::Downloads => {
                                if tracks_for_play_all.is_empty() {
                                    ui.label(
                                        RichText::new(i18n::m3e_text(
                                            lang,
                                            M3eTextKey::NoTracksYet,
                                        ))
                                        .font(font_body(ui.ctx(), 14.0))
                                        .color(palette.on_surface_variant),
                                    );
                                } else {
                                    render_spacious_track_rows(
                                        ui,
                                        tracks_for_play_all,
                                        input.state.active_track.as_ref().map(|t| t.id),
                                        palette,
                                        lang,
                                        is_dark,
                                        queue_open,
                                        input.liked_ids,
                                        input.downloads,
                                        &classic.theme,
                                        input.artwork,
                                        input.row_drag,
                                        actions,
                                        open_external_url,
                                        "m3e_lib_tracks",
                                        rows_since,
                                    );
                                }
                            }
                            LibrarySubTab::Playlists => {
                                let pls = &input.account.playlists.items;
                                if pls.is_empty() {
                                    ui.label(
                                        RichText::new(if input.account.playlists.loading {
                                            i18n::tr(lang, "Đang tải...", "Loading...")
                                        } else {
                                            i18n::m3e_text(lang, M3eTextKey::NoTracksYet)
                                        })
                                        .font(font_body(ui.ctx(), 14.0))
                                        .color(palette.on_surface_variant),
                                    );
                                } else {
                                    render_playlist_rows(
                                        ui,
                                        pls,
                                        palette,
                                        input.artwork,
                                        actions,
                                        "m3e_lib_pl",
                                        rows_since,
                                    );
                                }
                            }
                            LibrarySubTab::Followings => {
                                let arts = &input.account.followings.items;
                                if arts.is_empty() {
                                    ui.label(
                                        RichText::new(if input.account.followings.loading {
                                            i18n::tr(lang, "Đang tải...", "Loading...")
                                        } else {
                                            i18n::m3e_text(lang, M3eTextKey::NoTracksYet)
                                        })
                                        .font(font_body(ui.ctx(), 14.0))
                                        .color(palette.on_surface_variant),
                                    );
                                } else {
                                    render_artist_rows(
                                        ui,
                                        arts,
                                        palette,
                                        input.artwork,
                                        actions,
                                        "m3e_lib_art",
                                        rows_since,
                                    );
                                }
                            }
                        }
                    });
        });
    });
    needs_repaint
}

#[allow(clippy::too_many_arguments)]
fn render_playlist_detail_view(
    ui: &mut egui::Ui,
    palette: &M3ePalette,
    lang: AppLanguage,
    is_dark: bool,
    card_r: CornerRadius,
    page: &crate::ui::state::PlaylistPageState,
    classic: &ClassicShell,
    input: &mut ClassicFrameInput<'_>,
    queue_open: bool,
    reset_scroll: bool,
    actions: &mut ViewsActions,
    open_external_url: &mut Option<String>,
) {
    let since = crate::ui::arrive::group(ui, ("m3e_pl_detail", page.playlist.id));
    m3e_page_scroll(
        ui,
        "m3e_pl_detail_scroll",
        reset_scroll,
        palette.bg_base,
        classic.appearance.m3e.player_bar_style,
        |ui| {
        m3e_page_content_margin(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 14.0;

            crate::ui::arrive::item(ui, since, 0, crate::ui::arrive::RISE, |ui| {
                Frame::new()
                    .fill(palette.primary_container)
                    .corner_radius(card_r)
                    .inner_margin(Margin::same(20))
                    .show(ui, |ui| {
                        let header_w = ui.available_width().max(120.0);
                        ui.set_width(header_w);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 12.0;
                            if render_m3e_header_back_button(ui, palette, lang).clicked() {
                                actions.close_playlist_page = true;
                            }
                            let play_all_lbl = i18n::m3e_text(lang, M3eTextKey::PlayAll);
                            let play_all_w = if page.tracks.is_empty() {
                                0.0
                            } else {
                                let g = ui.painter().layout_no_wrap(
                                    play_all_lbl.to_string(),
                                    font_semibold(ui.ctx(), 13.5),
                                    palette.on_tertiary,
                                );
                                (g.size().x + 36.0).max(88.0) + 12.0
                            };
                            let text_w = (header_w - 36.0 - 12.0 - play_all_w).max(60.0);
                            ui.allocate_ui_with_layout(
                                vec2(text_w, 46.0),
                                Layout::top_down(Align::LEFT),
                                |ui| {
                                    ui.set_max_width(text_w);
                                    ui.spacing_mut().item_spacing.y = 2.0;
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&page.playlist.title)
                                                .font(font_display(ui.ctx(), 22.0))
                                                .color(palette.on_primary_container),
                                        )
                                        .truncate()
                                        .selectable(false),
                                    );
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(format!(
                                                "{} · {} {}",
                                                page.playlist.creator,
                                                page.tracks.len(),
                                                i18n::tr(lang, "bài hát", "tracks")
                                            ))
                                            .font(font_body(ui.ctx(), 13.0))
                                            .color(unorm_tint(
                                                palette.on_primary_container,
                                                0.85,
                                            )),
                                        )
                                        .truncate()
                                        .selectable(false),
                                    );
                                },
                            );
                            if !page.tracks.is_empty() {
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if m3e_pill_action_button(
                                        ui,
                                        play_all_lbl,
                                        true,
                                        palette.primary,
                                        palette.on_primary,
                                        palette.primary,
                                        palette.on_primary,
                                        36.0,
                                    )
                                    .clicked()
                                    {
                                        actions.set_queue_and_play = Some((page.tracks.clone(), 0));
                                    }
                                });
                            }
                        });
                    });
            });

            crate::ui::arrive::item(ui, since, 1, crate::ui::arrive::RISE, |ui| {
                Frame::new()
                    .fill(unorm_tint(palette.surface_container_low, 0.90))
                    .corner_radius(card_r)
                    .inner_margin(Margin::same(18))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        render_spacious_track_rows(
                            ui,
                            &page.tracks,
                            input.state.active_track.as_ref().map(|t| t.id),
                            palette,
                            lang,
                            is_dark,
                            queue_open,
                            input.liked_ids,
                            input.downloads,
                            &classic.theme,
                            input.artwork,
                            input.row_drag,
                            actions,
                            open_external_url,
                            "m3e_pl_tracks",
                            None,
                        );
                    });
            });
        });
    });
}

#[allow(clippy::too_many_arguments)]
fn render_artist_detail_view(
    ui: &mut egui::Ui,
    palette: &M3ePalette,
    lang: AppLanguage,
    is_dark: bool,
    card_r: CornerRadius,
    page: &crate::ui::state::ArtistPageState,
    classic: &ClassicShell,
    input: &mut ClassicFrameInput<'_>,
    queue_open: bool,
    reset_scroll: bool,
    actions: &mut ViewsActions,
    open_external_url: &mut Option<String>,
) {
    let since = crate::ui::arrive::group(ui, ("m3e_art_detail", page.artist.id));
    m3e_page_scroll(
        ui,
        "m3e_art_detail_scroll",
        reset_scroll,
        palette.bg_base,
        classic.appearance.m3e.player_bar_style,
        |ui| {
        m3e_page_content_margin(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 14.0;

            crate::ui::arrive::item(ui, since, 0, crate::ui::arrive::RISE, |ui| {
                Frame::new()
                    .fill(palette.primary_container)
                    .corner_radius(card_r)
                    .inner_margin(Margin::same(20))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        let header_w = ui.available_width().max(120.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 12.0;
                            if render_m3e_header_back_button(ui, palette, lang).clicked() {
                                actions.close_artist_page = true;
                            }
                            let text_w = (header_w - 36.0 - 12.0).max(60.0);
                            ui.allocate_ui_with_layout(
                                vec2(text_w, 46.0),
                                Layout::top_down(Align::LEFT),
                                |ui| {
                                    ui.set_max_width(text_w);
                                    ui.spacing_mut().item_spacing.y = 2.0;
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&page.artist.username)
                                                .font(font_display(ui.ctx(), 22.0))
                                                .color(palette.on_primary_container),
                                        )
                                        .truncate()
                                        .selectable(false),
                                    );
                                    if let Some(bio) = &page.bio {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(bio.lines().next().unwrap_or(""))
                                                    .font(font_body(ui.ctx(), 12.5))
                                                    .color(unorm_tint(
                                                        palette.on_primary_container,
                                                        0.85,
                                                    )),
                                            )
                                            .truncate()
                                            .selectable(false),
                                        );
                                    }
                                },
                            );
                        });
                    });
            });

            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                for tab in ArtistSubTab::ALL {
                    let active = page.active_tab == tab;
                    if m3e_pill_action_button(
                        ui,
                        i18n::artist_subtab_label(lang, tab),
                        active,
                        palette.primary,
                        palette.on_primary,
                        palette.surface_container_high,
                        palette.on_surface,
                        32.0,
                    )
                    .clicked()
                    {
                        actions.select_artist_tab = Some(tab);
                    }
                }
            });

            let has_art_items = if page.active_tab == ArtistSubTab::Playlists {
                !page.playlists.items.is_empty()
            } else {
                !page.active_tracks().is_empty()
            };
            let content_since = crate::ui::arrive::group(
                ui,
                (
                    "m3e_art_content",
                    page.artist.id,
                    std::mem::discriminant(&page.active_tab),
                    has_art_items,
                ),
            );
            Frame::new()
                .fill(unorm_tint(palette.surface_container_low, 0.90))
                .corner_radius(card_r)
                .inner_margin(Margin::same(18))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    if page.active_tab == ArtistSubTab::Playlists {
                        render_playlist_rows(
                            ui,
                            &page.playlists.items,
                            palette,
                            input.artwork,
                            actions,
                            "m3e_art_pl",
                            content_since,
                        );
                    } else {
                        let tracks = page.active_tracks();
                        render_spacious_track_rows(
                            ui,
                            tracks,
                            input.state.active_track.as_ref().map(|t| t.id),
                            palette,
                            lang,
                            is_dark,
                            queue_open,
                            input.liked_ids,
                            input.downloads,
                            &classic.theme,
                            input.artwork,
                            input.row_drag,
                            actions,
                            open_external_url,
                            "m3e_art_tracks",
                            content_since,
                        );
                    }
                });
        });
    });
}

#[allow(clippy::too_many_arguments)]
fn render_spacious_track_rows(
    ui: &mut egui::Ui,
    tracks: &[Track],
    active_track_id: Option<u64>,
    palette: &M3ePalette,
    lang: AppLanguage,
    is_dark: bool,
    queue_open: bool,
    liked_ids: &HashSet<u64>,
    downloads: &crate::ui::state::DownloadsUiState,
    theme: &crate::ui::classic::theme::BongTheme,
    artwork: &mut ArtworkCache,
    row_drag: &mut Option<crate::ui::row_drag::RowDrag>,
    actions: &mut ViewsActions,
    open_external_url: &mut Option<String>,
    id_salt: &str,
    rows_since: Option<f64>,
) {
    ui.spacing_mut().item_spacing.y = 6.0;
    let list_id = Id::new((id_salt, "drag"));
    for (idx, track) in tracks.iter().enumerate() {
        let is_active = active_track_id == Some(track.id);
        let row_w = ui.available_width().max(60.0);
        crate::ui::arrive::item(ui, rows_since, idx, crate::ui::arrive::RISE, |ui| {
        if queue_open {
            crate::ui::row_drag::grip(ui, row_drag, list_id, idx, track, 56.0);
        }
        let (row_rect, resp) = ui.allocate_exact_size(vec2(row_w, 56.0), Sense::click());
        let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
        if !ui.is_rect_visible(row_rect) {
            return;
        }
        let bg = if is_active {
            palette.secondary_container
        } else if resp.hovered() {
            unorm_tint(palette.on_surface, 0.08)
        } else {
            Color32::TRANSPARENT
        };
        if bg != Color32::TRANSPARENT {
            ui.painter()
                .rect_filled(row_rect, CornerRadius::same(14), bg);
        }
        let thumb_rect = Rect::from_center_size(
            pos2(row_rect.left() + 26.0, row_rect.center().y),
            vec2(40.0, 40.0),
        );
        paint_simple_thumb(
            ui,
            thumb_rect,
            track.artwork_url.as_deref(),
            artwork,
            palette,
        );

        let dur_col = palette.on_surface_variant;
        let dur_g = ui.painter().layout_no_wrap(
            format_duration_ms(track.duration_ms),
            font_mono_bold(ui.ctx(), 11.5),
            dur_col,
        );
        let dur_x = (row_rect.right() - 12.0 - dur_g.size().x).max(thumb_rect.right() + 40.0);
        ui.painter().galley(
            pos2(dur_x, row_rect.center().y - dur_g.size().y * 0.5),
            dur_g,
            dur_col,
        );

        let is_liked = liked_ids.contains(&track.id);
        let mut like_clicked = false;
        let show_heart = is_liked || resp.hovered();
        let heart_left = if show_heart {
            let hr = Rect::from_center_size(
                pos2((dur_x - 20.0).max(thumb_rect.right() + 24.0), row_rect.center().y),
                vec2(26.0, 26.0),
            );
            let h_resp = ui
                .interact(hr, ui.id().with((id_salt, "like", idx)), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            if h_resp.hovered() {
                ui.painter().circle_filled(
                    hr.center(),
                    13.0,
                    unorm_tint(palette.on_surface, 0.08),
                );
            }
            vector::paint_icon(
                ui.painter(),
                if is_liked {
                    IconKey::HeartFilled
                } else {
                    IconKey::HeartOutline
                },
                hr.center(),
                13.5,
                if is_liked {
                    palette.primary
                } else {
                    palette.on_surface_variant
                },
            );
            if h_resp.clicked() {
                actions.toggle_like = Some(track.clone());
                like_clicked = true;
            }
            hr.left() - 6.0
        } else {
            dur_x - 10.0
        };

        let text_rect = Rect::from_min_max(
            pos2(thumb_rect.right() + 12.0, row_rect.top() + 6.0),
            pos2(
                heart_left.max(thumb_rect.right() + 24.0),
                row_rect.bottom() - 6.0,
            ),
        );
        let mut artist_clicked = false;
        crate::ui::classic::queue::child_no_advance(
            ui,
            UiBuilder::new()
                .id_salt((id_salt, idx))
                .max_rect(text_rect)
                .layout(Layout::top_down(Align::LEFT)),
            |ui| {
                ui.set_clip_rect(text_rect.intersect(ui.clip_rect()));
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.add(
                    egui::Label::new(
                        RichText::new(&track.title)
                            .font(font_semibold(ui.ctx(), 13.0))
                            .color(if is_active {
                                palette.on_secondary_container
                            } else {
                                palette.on_surface
                            }),
                    )
                    .truncate()
                    .selectable(false),
                );
                let link_col = palette.primary;
                let art_col = if ui.rect_contains_pointer(text_rect) || is_active {
                    link_col
                } else {
                    palette.on_surface_variant
                };
                let art_resp = controls::render_artist_link(
                    ui,
                    &track.artist,
                    art_col,
                    link_col,
                    is_active,
                    1.0,
                );
                if art_resp.clicked() {
                    actions.open_artist_by_name =
                        Some((track.artist.clone(), track.permalink_url.clone()));
                    artist_clicked = true;
                }
            },
        );
        let menu_active = render_m3e_track_context_menu(
            ui.ctx(),
            ui.id().with((list_id, "menu", idx, track.id)),
            &resp,
            None,
            track,
            palette,
            lang,
            liked_ids,
            downloads,
            actions,
            open_external_url,
        );
        if resp.clicked() && !artist_clicked && !like_clicked && !menu_active {
            actions.set_queue_and_play = Some((tracks.to_vec(), idx));
        }
        });
    }
    if queue_open {
        crate::ui::row_drag::carry(
            ui,
            row_drag,
            list_id,
            &m3e_drag_theme(theme, palette, is_dark),
            artwork,
        );
    }
}

fn render_m3e_header_back_button(
    ui: &mut egui::Ui,
    palette: &M3ePalette,
    lang: AppLanguage,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let alpha = 0.14 + 0.86 * m3e_state_layer_alpha(&resp);
    ui.painter().circle_filled(
        rect.center(),
        rect.height() * 0.5,
        unorm_tint(palette.on_primary_container, alpha),
    );
    vector::paint_icon(
        ui.painter(),
        IconKey::BackArrow,
        rect.center(),
        18.0,
        palette.on_primary_container,
    );
    resp.on_hover_text(i18n::tr(lang, "Quay lại", "Back"))
}

fn render_playlist_rows(
    ui: &mut egui::Ui,
    playlists: &[PlaylistSummary],
    palette: &M3ePalette,
    artwork: &mut ArtworkCache,
    actions: &mut ViewsActions,
    id_salt: &str,
    rows_since: Option<f64>,
) {
    ui.spacing_mut().item_spacing.y = 4.0;
    for (idx, pl) in playlists.iter().enumerate() {
        crate::ui::arrive::item(ui, rows_since, idx, crate::ui::arrive::RISE, |ui| {
        let row_w = ui.available_width().max(60.0);
        let (row_rect, row_hover_resp) = ui.allocate_exact_size(vec2(row_w, 56.0), Sense::hover());
        if !ui.is_rect_visible(row_rect) {
            return;
        }
        let thumb_rect = Rect::from_center_size(
            pos2(row_rect.left() + 26.0, row_rect.center().y),
            vec2(40.0, 40.0),
        );
        let text_rect = Rect::from_min_max(
            pos2(thumb_rect.right() + 12.0, row_rect.top() + 6.0),
            pos2(row_rect.right() - 12.0, row_rect.bottom() - 6.0),
        );
        let thumb_resp = ui
            .interact(
                thumb_rect,
                ui.id().with((id_salt, "art", idx, pl.id)),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand);
        let text_resp = ui
            .interact(
                text_rect,
                ui.id().with((id_salt, "txt", idx, pl.id)),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand);
        if thumb_resp.clicked() {
            actions.play_playlist = Some(pl.clone());
        } else if text_resp.clicked() {
            actions.open_playlist_detail = Some(pl.clone());
        }
        if row_hover_resp.hovered() || thumb_resp.hovered() || text_resp.hovered() {
            ui.painter().rect_filled(
                row_rect,
                CornerRadius::same(14),
                unorm_tint(palette.on_surface, 0.08),
            );
        }
        paint_simple_thumb(ui, thumb_rect, pl.artwork_url.as_deref(), artwork, palette);
        if thumb_resp.hovered() {
            ui.painter()
                .rect_filled(thumb_rect, CornerRadius::same(10), unorm_black(0.45));
            vector::paint_icon(
                ui.painter(),
                IconKey::Play,
                thumb_rect.center() + vec2(1.0, 0.0),
                16.0,
                Color32::WHITE,
            );
        }
        crate::ui::classic::queue::child_no_advance(
            ui,
            UiBuilder::new()
                .id_salt((id_salt, idx))
                .max_rect(text_rect)
                .layout(Layout::top_down(Align::LEFT)),
            |ui| {
                ui.set_clip_rect(text_rect.intersect(ui.clip_rect()));
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.add(
                    egui::Label::new(
                        RichText::new(&pl.title)
                            .font(font_semibold(ui.ctx(), 13.0))
                            .color(palette.on_surface),
                    )
                    .truncate()
                    .selectable(false),
                );
                ui.add(
                    egui::Label::new(
                        RichText::new(&pl.creator)
                            .font(font_body(ui.ctx(), 11.5))
                            .color(palette.on_surface_variant),
                    )
                    .truncate()
                    .selectable(false),
                );
            },
        );
        });
    }
}

fn render_artist_rows(
    ui: &mut egui::Ui,
    artists: &[ArtistSummary],
    palette: &M3ePalette,
    artwork: &mut ArtworkCache,
    actions: &mut ViewsActions,
    id_salt: &str,
    rows_since: Option<f64>,
) {
    ui.spacing_mut().item_spacing.y = 4.0;
    for (idx, art) in artists.iter().enumerate() {
        crate::ui::arrive::item(ui, rows_since, idx, crate::ui::arrive::RISE, |ui| {
        let row_w = ui.available_width().max(60.0);
        let (row_rect, resp) = ui.allocate_exact_size(vec2(row_w, 56.0), Sense::click());
        let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
        if resp.clicked() {
            actions.open_artist_detail = Some(art.clone());
        }
        if !ui.is_rect_visible(row_rect) {
            return;
        }
        if resp.hovered() {
            ui.painter().rect_filled(
                row_rect,
                CornerRadius::same(14),
                unorm_tint(palette.on_surface, 0.08),
            );
        }
        let thumb_rect = Rect::from_center_size(
            pos2(row_rect.left() + 26.0, row_rect.center().y),
            vec2(40.0, 40.0),
        );
        paint_simple_thumb(ui, thumb_rect, art.avatar_url.as_deref(), artwork, palette);
        let text_rect = Rect::from_min_max(
            pos2(thumb_rect.right() + 12.0, row_rect.top() + 6.0),
            pos2(row_rect.right() - 12.0, row_rect.bottom() - 6.0),
        );
        crate::ui::classic::queue::child_no_advance(
            ui,
            UiBuilder::new()
                .id_salt((id_salt, idx))
                .max_rect(text_rect)
                .layout(Layout::left_to_right(Align::Center)),
            |ui| {
                ui.set_clip_rect(text_rect.intersect(ui.clip_rect()));
                ui.add(
                    egui::Label::new(
                        RichText::new(&art.username)
                            .font(font_semibold(ui.ctx(), 13.5))
                            .color(palette.on_surface),
                    )
                    .truncate(),
                );
            },
        );
        });
    }
}

fn paint_simple_thumb(
    ui: &mut egui::Ui,
    rect: Rect,
    url: Option<&str>,
    artwork: &mut ArtworkCache,
    palette: &M3ePalette,
) {
    let rounding = CornerRadius::same(10);
    let tex_id = url.and_then(|u| artwork.get_or_request(ui.ctx(), u));
    if let Some(id) = tex_id {
        egui::Image::from_texture(egui::load::SizedTexture::new(id, rect.size()))
            .corner_radius(rounding)
            .paint_at(ui, rect);
    } else {
        ui.painter().rect_filled(rect, rounding, palette.surface_container_highest);
        vector::paint_icon(
            ui.painter(),
            IconKey::MusicNote,
            rect.center(),
            16.0,
            palette.on_surface_variant,
        );
    }
}

pub(super) fn card_corner_radius(config: &bong::config::M3eConfig) -> CornerRadius {
    let r = if config.card_radius_px.is_finite() {
        config
            .card_radius_px
            .clamp(M3E_CARD_RADIUS_MIN, M3E_CARD_RADIUS_MAX)
    } else {
        28.0
    };
    CornerRadius::same(r.round() as u8)
}

fn is_m3e_page_initial_loading(dest: M3eDestination, input: &ClassicFrameInput<'_>) -> bool {
    if let Some(p) = input.playlist_page {
        (p.is_initial_loading || p.is_hydrating_more) && p.tracks.is_empty()
    } else if let Some(p) = input.artist_page {
        (p.is_profile_loading || p.top_tracks.loading) && p.top_tracks.items.is_empty()
    } else {
        match dest {
            M3eDestination::Bento | M3eDestination::Settings => false,
            M3eDestination::Home => {
                input.home_feed.is_loading
                    && input.home_feed.quick_picks.is_empty()
                    && input.home_feed.mixed_selections.is_empty()
            }
            M3eDestination::Explore => {
                input.explore_state.is_loading_current()
                    && input.explore_state.current_tracks().is_empty()
            }
            M3eDestination::Search => {
                (input.is_searching || input.search_state.is_loading_any())
                    && input.search_state.results.tracks.is_empty()
                    && input.search_state.results.playlists.is_empty()
                    && input.search_state.results.artists.is_empty()
            }
            M3eDestination::Library => {
                input.account.is_busy()
                    && input.liked_tracks.is_empty()
                    && input.history.is_empty()
            }
        }
    }
}

fn is_m3e_background_loading(dest: M3eDestination, input: &ClassicFrameInput<'_>) -> bool {
    if let Some(p) = input.playlist_page {
        p.is_loading_any() && !p.tracks.is_empty()
    } else if let Some(p) = input.artist_page {
        p.is_loading_any() && !p.top_tracks.items.is_empty()
    } else {
        match dest {
            M3eDestination::Bento | M3eDestination::Settings => false,
            M3eDestination::Home => {
                input.home_feed.is_loading
                    && (!input.home_feed.quick_picks.is_empty()
                        || !input.home_feed.mixed_selections.is_empty())
            }
            M3eDestination::Explore => {
                input.explore_state.is_loading_any()
                    && !input.explore_state.current_tracks().is_empty()
            }
            M3eDestination::Search => {
                (input.is_searching || input.search_state.is_loading_any())
                    && (!input.search_state.results.tracks.is_empty()
                        || !input.search_state.results.playlists.is_empty()
                        || !input.search_state.results.artists.is_empty())
            }
            M3eDestination::Library => {
                input.account.is_busy()
                    && (!input.liked_tracks.is_empty() || !input.history.is_empty())
            }
        }
    }
}

fn render_two_column_track_skeleton(ui: &mut egui::Ui, palette: &M3ePalette) {
    let w = ui.available_width().max(260.0);
    ui.spacing_mut().item_spacing.y = 8.0;
    for _ in 0..5 {
        let (full_row_rect, _) = ui.allocate_exact_size(vec2(w, 60.0), Sense::hover());
        let (left_r, right_r) = split_two_column_row(full_row_rect, 14.0);
        for cell in [left_r, right_r] {
            let thumb_r = Rect::from_center_size(
                pos2(cell.left() + 26.0, cell.center().y),
                vec2(42.0, 42.0),
            );
            controls::m3e_skeleton_rect(
                ui,
                thumb_r,
                CornerRadius::same(10),
                true,
                palette,
            );

            let chip_r = Rect::from_center_size(
                pos2((cell.right() - 32.0).max(thumb_r.right() + 38.0), cell.center().y),
                vec2(48.0, 22.0),
            );
            controls::m3e_skeleton_rect(
                ui,
                chip_r,
                CornerRadius::same(11),
                true,
                palette,
            );

            let text_left = thumb_r.right() + 12.0;
            let max_tw = (chip_r.left() - text_left - 8.0).max(40.0);
            controls::m3e_skeleton_rect(
                ui,
                Rect::from_min_size(
                    pos2(text_left, cell.center().y - 14.0),
                    vec2((max_tw * 0.72).max(36.0), 13.0),
                ),
                CornerRadius::same(6),
                true,
                palette,
            );
            controls::m3e_skeleton_rect(
                ui,
                Rect::from_min_size(
                    pos2(text_left, cell.center().y + 4.0),
                    vec2((max_tw * 0.46).max(28.0), 10.0),
                ),
                CornerRadius::same(5),
                true,
                palette,
            );
        }
    }
}

pub fn render_m3e_loading_skeleton(
    ui: &mut egui::Ui,
    kind: M3eSkeletonKind,
    palette: &M3ePalette,
    card_r: CornerRadius,
) {
    let card_rect = ui.available_rect_before_wrap();
    Frame::new()
        .fill(unorm_tint(palette.surface_container_low, 0.90))
        .corner_radius(card_r)
        .inner_margin(Margin::same(24))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let w = ui.available_width().max(240.0);

            match kind {
                M3eSkeletonKind::Home => {
                    let (banner_r, _) = ui.allocate_exact_size(vec2(w, 92.0), Sense::hover());
                    controls::m3e_skeleton_rect(ui, banner_r, card_r, true, palette);
                    ui.add_space(18.0);

                    let gap = SHELF_CARD_GAP;
                    let card_w = SHELF_CARD_W;
                    let card_h = SHELF_CARD_H;
                    let count = ((w + gap) / (card_w + gap)).floor().max(1.0) as usize;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        for _ in 0..count {
                            let (c_rect, _) =
                                ui.allocate_exact_size(vec2(card_w, card_h), Sense::hover());
                            let art_dim = (card_w - 10.0).max(40.0);
                            let art_rect = Rect::from_min_size(
                                pos2(c_rect.left() + 5.0, c_rect.top() + 5.0),
                                Vec2::splat(art_dim),
                            );
                            controls::m3e_skeleton_rect(
                                ui,
                                art_rect,
                                CornerRadius::same(20),
                                true,
                                palette,
                            );
                            let t1 = Rect::from_min_size(
                                pos2(c_rect.left() + 5.0, art_rect.bottom() + 8.0),
                                vec2(art_dim * 0.82, 13.0),
                            );
                            let t2 = Rect::from_min_size(
                                pos2(c_rect.left() + 5.0, t1.bottom() + 6.0),
                                vec2(art_dim * 0.56, 11.0),
                            );
                            controls::m3e_skeleton_rect(ui, t1, CornerRadius::same(6), true, palette);
                            controls::m3e_skeleton_rect(ui, t2, CornerRadius::same(5), true, palette);
                        }
                    });
                }
                M3eSkeletonKind::Explore | M3eSkeletonKind::Charts => {
                    render_two_column_track_skeleton(ui, palette);
                }
                M3eSkeletonKind::Library => {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        for pill_w in [74.0, 78.0, 96.0, 76.0, 90.0] {
                            let (pr, _) = ui.allocate_exact_size(vec2(pill_w, 34.0), Sense::hover());
                            controls::m3e_skeleton_rect(ui, pr, CornerRadius::same(17), true, palette);
                        }
                    });
                    ui.add_space(16.0);
                    ui.spacing_mut().item_spacing.y = 6.0;
                    for _ in 0..6 {
                        let (row_rect, _) = ui.allocate_exact_size(vec2(w, 56.0), Sense::hover());
                        let thumb_r = Rect::from_center_size(
                            pos2(row_rect.left() + 26.0, row_rect.center().y),
                            vec2(40.0, 40.0),
                        );
                        controls::m3e_skeleton_rect(
                            ui,
                            thumb_r,
                            CornerRadius::same(10),
                            true,
                            palette,
                        );
                        let dur_r = Rect::from_center_size(
                            pos2(row_rect.right() - 28.0, row_rect.center().y),
                            vec2(44.0, 12.0),
                        );
                        controls::m3e_skeleton_rect(ui, dur_r, CornerRadius::same(6), true, palette);
                        let text_left = thumb_r.right() + 12.0;
                        let title_w = (w * 0.42).clamp(90.0, 280.0);
                        let sub_w = (w * 0.24).clamp(60.0, 170.0);
                        controls::m3e_skeleton_rect(
                            ui,
                            Rect::from_min_size(
                                pos2(text_left, row_rect.center().y - 14.0),
                                vec2(title_w, 13.0),
                            ),
                            CornerRadius::same(6),
                            true,
                            palette,
                        );
                        controls::m3e_skeleton_rect(
                            ui,
                            Rect::from_min_size(
                                pos2(text_left, row_rect.center().y + 4.0),
                                vec2(sub_w, 10.0),
                            ),
                            CornerRadius::same(5),
                            true,
                            palette,
                        );
                    }
                }
            }
        });

    if card_rect.is_positive() {
        controls::m3e_buffer_loader(
            ui.painter(),
            card_rect.center(),
            48.0,
            true,
            ui.input(|i| i.time),
            palette,
        );
    }
}

fn map_wallpaper_error(err: &WallpaperError) -> M3eTextKey {
    match err {
        WallpaperError::EmptyPath | WallpaperError::UnsafePath | WallpaperError::NotRegularFile => {
            M3eTextKey::WallpaperErrInvalidPath
        }
        WallpaperError::UnsupportedExtension(_) => M3eTextKey::WallpaperErrUnsupportedFormat,
        WallpaperError::TooLarge { .. } => M3eTextKey::WallpaperErrTooLarge,
        WallpaperError::Io(_) | WallpaperError::Decode(_) => M3eTextKey::WallpaperErrLoadFailed,
    }
}

fn aspect_fill_uv(viewport: Vec2, tex_size: Vec2) -> Rect {
    if !viewport.x.is_finite()
        || !viewport.y.is_finite()
        || !tex_size.x.is_finite()
        || !tex_size.y.is_finite()
        || viewport.x <= 0.0
        || viewport.y <= 0.0
        || tex_size.x <= 0.0
        || tex_size.y <= 0.0
    {
        return Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    }
    let view_aspect = viewport.x / viewport.y;
    let tex_aspect = tex_size.x / tex_size.y;
    if tex_aspect > view_aspect {
        let u_span = (view_aspect / tex_aspect).clamp(0.0, 1.0);
        let u0 = (1.0 - u_span) * 0.5;
        Rect::from_min_max(pos2(u0, 0.0), pos2(u0 + u_span, 1.0))
    } else {
        let v_span = (tex_aspect / view_aspect).clamp(0.0, 1.0);
        let v0 = (1.0 - v_span) * 0.5;
        Rect::from_min_max(pos2(0.0, v0), pos2(1.0, v0 + v_span))
    }
}

fn has_m3e_fonts(ctx: &egui::Context) -> bool {
    ctx.fonts(|f| {
        f.families()
            .iter()
            .any(|fam| *fam == FontFamily::Name("m3e_display".into()))
    })
}

fn has_custom_fonts(ctx: &egui::Context) -> bool {
    ctx.fonts(|f| {
        f.families()
            .iter()
            .any(|fam| *fam == FontFamily::Name("bold".into()))
    })
}

pub(super) fn font_display(ctx: &egui::Context, size: f32) -> FontId {
    if has_m3e_fonts(ctx) {
        m3e_display(size)
    } else if has_custom_fonts(ctx) {
        bold(size)
    } else {
        FontId::new(size, FontFamily::Proportional)
    }
}

pub(super) fn font_display_round(ctx: &egui::Context, size: f32) -> FontId {
    if ctx.fonts(|f| {
        f.families()
            .iter()
            .any(|fam| *fam == FontFamily::Name("m3e_display_round".into()))
    }) {
        m3e_display_round(size)
    } else {
        font_display(ctx, size)
    }
}

pub(super) fn font_semibold(ctx: &egui::Context, size: f32) -> FontId {
    if has_m3e_fonts(ctx) {
        m3e_semibold(size)
    } else if has_custom_fonts(ctx) {
        bold(size)
    } else {
        FontId::new(size, FontFamily::Proportional)
    }
}

pub(super) fn font_medium(ctx: &egui::Context, size: f32) -> FontId {
    if has_m3e_fonts(ctx) {
        m3e_medium(size)
    } else if has_custom_fonts(ctx) {
        medium(size)
    } else {
        FontId::new(size, FontFamily::Proportional)
    }
}

pub(super) fn font_body(ctx: &egui::Context, size: f32) -> FontId {
    if has_m3e_fonts(ctx) {
        m3e_body(size)
    } else if has_custom_fonts(ctx) {
        regular(size)
    } else {
        FontId::new(size, FontFamily::Proportional)
    }
}

fn apply_m3e_style(ctx: &egui::Context, palette: &M3ePalette, is_dark: bool) {
    let mut style = (*ctx.style()).clone();
    style.visuals = if is_dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    style.visuals.dark_mode = is_dark;
    style.visuals.panel_fill = Color32::TRANSPARENT;
    style.visuals.window_fill = palette.surface_container;
    style.visuals.extreme_bg_color = palette.surface_container_low;
    style.visuals.faint_bg_color = palette.surface_container_high;
    style.visuals.code_bg_color = palette.surface_container_high;
    style.visuals.override_text_color = Some(palette.on_surface);
    style.visuals.error_fg_color = palette.error;
    style.visuals.warn_fg_color = palette.primary;

    style.visuals.window_shadow = egui::epaint::Shadow::NONE;
    style.visuals.popup_shadow = egui::epaint::Shadow::NONE;
    style.visuals.window_stroke = Stroke::NONE;
    style.visuals.window_corner_radius = CornerRadius::same(22);
    style.visuals.menu_corner_radius = CornerRadius::same(16);
    style.visuals.slider_trailing_fill = true;

    style.visuals.selection.bg_fill = unorm_tint(palette.primary, 0.28);
    style.visuals.selection.stroke = Stroke::NONE;

    let scroll_handle = palette.on_surface_variant;
    let w = &mut style.visuals.widgets;
    w.noninteractive.bg_fill = palette.surface_container;
    w.noninteractive.weak_bg_fill = palette.surface_container_low;
    w.noninteractive.bg_stroke = Stroke::NONE;
    w.noninteractive.fg_stroke = Stroke::new(1.0_f32, scroll_handle);
    w.noninteractive.corner_radius = CornerRadius::same(16);

    w.inactive.bg_fill = palette.surface_container_high;
    w.inactive.weak_bg_fill = palette.surface_container;
    w.inactive.bg_stroke = Stroke::NONE;
    w.inactive.fg_stroke = Stroke::new(1.0_f32, scroll_handle);
    w.inactive.corner_radius = CornerRadius::same(16);

    w.hovered.bg_fill = palette.secondary_container;
    w.hovered.weak_bg_fill = palette.secondary_container;
    w.hovered.bg_stroke = Stroke::NONE;
    w.hovered.fg_stroke = Stroke::new(1.0_f32, scroll_handle);
    w.hovered.corner_radius = CornerRadius::same(16);
    w.hovered.expansion = 0.0;

    w.active.bg_fill = palette.primary_container;
    w.active.weak_bg_fill = palette.primary_container;
    w.active.bg_stroke = Stroke::NONE;
    w.active.fg_stroke = Stroke::new(1.0_f32, scroll_handle);
    w.active.corner_radius = CornerRadius::same(16);
    w.active.expansion = 0.0;

    w.open.bg_fill = palette.secondary_container;
    w.open.weak_bg_fill = palette.secondary_container;
    w.open.bg_stroke = Stroke::NONE;
    w.open.fg_stroke = Stroke::new(1.0_f32, scroll_handle);

    style.spacing.item_spacing = vec2(10.0, 8.0);
    style.spacing.button_padding = vec2(12.0, 7.0);
    style.spacing.slider_rail_height = 4.0;
    style.interaction.selectable_labels = false;

    let mut scroll = egui::style::ScrollStyle::floating();
    scroll.bar_width = 11.0;
    scroll.floating_width = 6.0;
    scroll.floating_allocated_width = 0.0;
    scroll.handle_min_length = 28.0;
    scroll.bar_inner_margin = 2.0;
    scroll.bar_outer_margin = 2.0;
    scroll.dormant_handle_opacity = 0.0;
    scroll.active_handle_opacity = 0.58;
    scroll.interact_handle_opacity = 0.90;
    scroll.dormant_background_opacity = 0.0;
    scroll.active_background_opacity = 0.0;
    scroll.interact_background_opacity = 0.0;
    scroll.foreground_color = true;
    style.spacing.scroll = scroll;

    style
        .text_styles
        .insert(egui::TextStyle::Heading, font_display(ctx, 20.0));
    style
        .text_styles
        .insert(egui::TextStyle::Body, font_body(ctx, 14.0));
    style
        .text_styles
        .insert(egui::TextStyle::Button, font_medium(ctx, 13.5));
    style
        .text_styles
        .insert(egui::TextStyle::Small, font_body(ctx, 12.0));
    style.text_styles.insert(
        egui::TextStyle::Monospace,
        font_mono_bold(ctx, 12.5),
    );

    ctx.set_style(style);
}

fn merge_player_actions(a: PlayerBarActions, b: PlayerBarActions) -> PlayerBarActions {
    PlayerBarActions {
        toggle_pause: a.toggle_pause || b.toggle_pause,
        prev: a.prev || b.prev,
        next: a.next || b.next,
        toggle_shuffle: a.toggle_shuffle || b.toggle_shuffle,
        cycle_repeat: a.cycle_repeat || b.cycle_repeat,
        seek_commit_ms: b.seek_commit_ms.or(a.seek_commit_ms),
        seek_preview_ms: b.seek_preview_ms.or(a.seek_preview_ms),
        set_volume: b.set_volume.or(a.set_volume),
        toggle_like_track: b.toggle_like_track.or(a.toggle_like_track),
        open_artist: b.open_artist.or(a.open_artist),
        copy_url: b.copy_url.or(a.copy_url),
        open_external_url: b.open_external_url.or(a.open_external_url),
        toggle_queue_drawer: a.toggle_queue_drawer || b.toggle_queue_drawer,
        toggle_now_playing: a.toggle_now_playing || b.toggle_now_playing,
        toggle_mini_player: a.toggle_mini_player || b.toggle_mini_player,
        download_track: b.download_track.or(a.download_track),
        cancel_download: b.cancel_download.or(a.cancel_download),
        remove_download: b.remove_download.or(a.remove_download),
        reveal_download: b.reveal_download.or(a.reveal_download),
    }
}

fn merge_views_actions(a: ViewsActions, b: ViewsActions) -> ViewsActions {
    ViewsActions {
        set_queue_and_play: b.set_queue_and_play.or(a.set_queue_and_play),
        play_next: b.play_next.or(a.play_next),
        enqueue: b.enqueue.or(a.enqueue),
        copy_url: b.copy_url.or(a.copy_url),
        toggle_like: b.toggle_like.or(a.toggle_like),
        play_queue_index: b.play_queue_index.or(a.play_queue_index),
        remove_queue_index: b.remove_queue_index.or(a.remove_queue_index),
        reorder_queue: b.reorder_queue.or(a.reorder_queue),
        insert_queue_at: b.insert_queue_at.or(a.insert_queue_at),
        clear_queue: a.clear_queue || b.clear_queue,
        clear_cache: a.clear_cache || b.clear_cache,
        play_history_entry: b.play_history_entry.or(a.play_history_entry),
        refresh_history: a.refresh_history || b.refresh_history,
        switch_library_subtab: b.switch_library_subtab.or(a.switch_library_subtab),
        select_explore_vibe: b.select_explore_vibe.or(a.select_explore_vibe),
        select_explore_kind: b.select_explore_kind.or(a.select_explore_kind),
        select_explore_genre: b.select_explore_genre.or(a.select_explore_genre),
        load_more_explore: a.load_more_explore || b.load_more_explore,
        select_search_tab: b.select_search_tab.or(a.select_search_tab),
        load_more_search: b.load_more_search.or(a.load_more_search),
        select_artist_tab: b.select_artist_tab.or(a.select_artist_tab),
        load_more_artist_tab: b.load_more_artist_tab.or(a.load_more_artist_tab),
        clear_error: a.clear_error || b.clear_error,
        set_crossfade_ms: b.set_crossfade_ms.or(a.set_crossfade_ms),
        set_crossfade_style: b.set_crossfade_style.or(a.set_crossfade_style),
        set_volume: b.set_volume.or(a.set_volume),
        set_auto_radio_enabled: b.set_auto_radio_enabled.or(a.set_auto_radio_enabled),
        set_instant_pause: b.set_instant_pause.or(a.set_instant_pause),
        save_dsp_config: a.save_dsp_config || b.save_dsp_config,
        go_search: a.go_search || b.go_search,
        open_artist_detail: b.open_artist_detail.or(a.open_artist_detail),
        open_artist_by_name: b.open_artist_by_name.or(a.open_artist_by_name),
        open_playlist_detail: b.open_playlist_detail.or(a.open_playlist_detail),
        play_playlist: b.play_playlist.or(a.play_playlist),
        close_playlist_page: a.close_playlist_page || b.close_playlist_page,
        close_search_detail: a.close_search_detail || b.close_search_detail,
        close_artist_page: a.close_artist_page || b.close_artist_page,
        enqueue_all: b.enqueue_all.or(a.enqueue_all),
        reload_page: a.reload_page || b.reload_page,
        toggle_pause: a.toggle_pause || b.toggle_pause,
        prev: a.prev || b.prev,
        next: a.next || b.next,
        download_track: b.download_track.or(a.download_track),
        cancel_download: b.cancel_download.or(a.cancel_download),
        cancel_all_downloads: a.cancel_all_downloads || b.cancel_all_downloads,
        remove_download: b.remove_download.or(a.remove_download),
        reveal_download: b.reveal_download.or(a.reveal_download),
        download_playlist_tracks: b.download_playlist_tracks.or(a.download_playlist_tracks),
        open_downloads_dir: a.open_downloads_dir || b.open_downloads_dir,
        clear_all_downloads: a.clear_all_downloads || b.clear_all_downloads,
        start_signin_webview: a.start_signin_webview || b.start_signin_webview,
        submit_manual_token: b.submit_manual_token.or(a.submit_manual_token),
        sign_out: a.sign_out || b.sign_out,
        sync_account: a.sync_account || b.sync_account,
        open_my_profile: a.open_my_profile || b.open_my_profile,
        toggle_feed_reposts: a.toggle_feed_reposts || b.toggle_feed_reposts,
        load_more_feed: a.load_more_feed || b.load_more_feed,
        load_more_my_likes: a.load_more_my_likes || b.load_more_my_likes,
        load_more_my_playlists: a.load_more_my_playlists || b.load_more_my_playlists,
        load_more_my_followings: a.load_more_my_followings || b.load_more_my_followings,
    }
}

#[cfg(test)]
mod tests {
    use crate::ui::state::WindowActions;
    use std::collections::HashSet;
    use std::sync::Arc;

    use bong::audio::AudioState;
    use bong::models::{CrossfadeStyle, PlaylistSummary, RepeatMode};
    use egui::Shape;

    use super::*;
    use crate::cache;
    use crate::ui::artwork::ArtworkCache;
    use crate::ui::classic::theme::ThemePreset;
    use crate::ui::seek_wheel::SeekWheel;
    use crate::ui::m3e::bento::WIDGET_UP_NEXT;
    use crate::ui::state::{
        AccountUiState, DownloadsUiState, ExploreState, FeedState, HomeFeedState, PlaylistPageState,
        SearchState,
    };
    use crate::ui::volume_wheel::VolumeWheel;
    use crate::ui::wallpaper::WallpaperBackdrop;

    #[test]
    fn cached_galley_reuses_layout_until_text_or_atlas_changes() {
        let ctx = egui::Context::default();
        let mut cache = CachedGalley::<()>::default();
        let mut layouts = 0;
        let mut paint = |label: &str| {
            let mut galley = None;
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    galley = Some(cache.layout(ui, |_, text| text == label, || {
                        layouts += 1;
                        let job = egui::text::LayoutJob::simple_singleline(
                            label.to_owned(), FontId::proportional(12.0), Color32::WHITE,
                        );
                        ((), job)
                    }));
                });
            });
            galley.unwrap()
        };

        let first = paint("Queue (2)");
        assert!(Arc::ptr_eq(&first, &paint("Queue (2)")));
        let changed = paint("Queue (3)");
        assert_eq!(changed.job.text, "Queue (3)");
        ctx.set_pixels_per_point(1.5);
        let scaled = paint("Queue (3)");
        assert_eq!(scaled.job.text, changed.job.text);
        assert!(!Arc::ptr_eq(&changed, &scaled));
        assert_eq!(layouts, 3);
    }

    #[test]
    fn home_shelf_selection_keeps_first_occurrences_and_original_ids() {
        let tracks = [
            sample_track(1, "First"),
            sample_track(1, "Duplicate"),
            sample_track(2, "Second"),
            sample_track(3, "Beyond the limit"),
        ];
        let (unique, count) = unique_shelf_items::<_, 2>(tracks.iter(), |t| t.id).unwrap();
        assert_eq!(count, 2);
        assert!(std::ptr::eq(unique[0], &tracks[0]));
        assert!(std::ptr::eq(unique[1], &tracks[2]));

        let mut shelf = HomeMixedShelf::default();
        shelf.update(3, "More of what you like", AppLanguage::Vi);
        assert_eq!(shelf.id, "m3e_home_mix_3");
        assert_eq!(shelf.title, "Có thể bạn sẽ thích");
        shelf.update(3, "More of what you like", AppLanguage::En);
        assert_eq!(shelf.title, "More of what you like");
        shelf.update(3, "Custom shelf", AppLanguage::En);
        assert_eq!(shelf.title, "Custom shelf");
        assert_eq!(shelf.id, "m3e_home_mix_3");
    }

    #[test]
    fn library_history_projection_includes_metadata_updates() {
        let track = sample_track(1, "Original");
        let mut entries = [PlayHistoryEntry {
            id: 1,
            track_id: track.id,
            title: track.title,
            artist: track.artist,
            duration_ms: track.duration_ms,
            permalink_url: track.permalink_url,
            artwork_url: track.artwork_url,
            waveform_url: track.waveform_url,
            transcodings: track.transcodings,
            played_at: 0,
        }];
        let mut cache = LibraryTracks::default();
        let first_title = cache.history(&entries)[0].title.as_ptr();
        assert_eq!(cache.history(&entries)[0].title.as_ptr(), first_title);
        entries[0].title = "Updated".to_owned();
        assert_eq!(cache.history(&entries)[0], entries[0].to_track());
        assert!(cache.history(&[]).is_empty());
    }

    fn sample_audio_state() -> AudioState {
        AudioState {
            is_playing: false,
            is_buffering: false,
            is_crossfading: false,
            next_ready: false,
            position_ms: 0,
            duration_ms: 0,
            active_track: None,
            loading_track: None,
            queue: Arc::from([]),
            queue_index: None,
            crossfade_ms: 2500,
            crossfade_style: CrossfadeStyle::Smooth,
            repeat_mode: RepeatMode::Off,
            shuffle_enabled: false,
            volume: 0.8,
            auto_radio_enabled: false,
            instant_pause: false,
            generation_id: 0,
            confirmed_generation_id: 0,
            active_voices: 0,
            active_stream_preset: None,
            last_error: None,
        }
    }

    fn collect_rendered_text(shapes: &[egui::epaint::ClippedShape]) -> String {
        fn walk(shape: &Shape, acc: &mut String) {
            match shape {
                Shape::Text(t) => {
                    acc.push_str(&t.galley.job.text);
                    acc.push('\n');
                }
                Shape::Vec(v) => {
                    for s in v {
                        walk(s, acc);
                    }
                }
                _ => {}
            }
        }
        let mut out = String::new();
        for cs in shapes {
            walk(&cs.shape, &mut out);
        }
        out
    }

    #[test]
    fn palette_memo_cache_skips_recompute_when_inputs_unchanged_and_updates_on_change() {
        let mut cache = PaletteMemoCache::new();
        assert_eq!(cache.recompute_count(), 0);

        let k1 = PaletteCacheKey {
            seed: DEFAULT_M3E_SEED,
            preset: None,
            scheme: M3eColorScheme::Expressive,
            contrast: M3eContrast::Standard,
            is_dark: true,
        };
        let p1 = *cache.get_or_update(k1);
        assert_eq!(cache.recompute_count(), 1);
        assert_eq!(*cache.current(), p1);

        let p1_again = *cache.get_or_update(k1);
        assert_eq!(cache.recompute_count(), 1);
        assert_eq!(p1_again, p1);

        let k2 = PaletteCacheKey {
            seed: [0x44, 0x88, 0xEE],
            ..k1
        };
        let p2 = *cache.get_or_update(k2);
        assert_eq!(cache.recompute_count(), 2);
        assert_ne!(p2.primary, p1.primary);

        let k3 = PaletteCacheKey {
            preset: Some(M3eColorPreset::Coral),
            ..k2
        };
        let _ = cache.get_or_update(k3);
        assert_eq!(cache.recompute_count(), 3);
    }

    #[test]
    fn m3e_shell_idle_state_has_no_sidebar_no_audio_telemetry_and_zero_repaint() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let mut shell = M3eShellState::default();
        let mut classic = ClassicShell::new(None);
        classic.appearance.ui_family = UiFamily::M3eExpressive;

        let state = sample_audio_state();
        let mut account = AccountUiState::default();
        let feed_state = FeedState::default();
        let liked_ids = HashSet::new();
        let home_feed = HomeFeedState::default();
        let explore_state = ExploreState::default();
        let search_state = SearchState::default();
        let mut wp_backdrop = WallpaperBackdrop::default();
        let mut row_drag = None;
        let mut volume_wheel = VolumeWheel::default();
        let mut seek_wheel = SeekWheel::default();
        let mut cache_storage = cache::Storage::default();
        let data_dir = PathBuf::from(".");
        let mut downloads = DownloadsUiState::default();

        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let raw_input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0))),
            ..Default::default()
        };

        let out = ctx.run(raw_input, |ctx| {
            let frame_out = shell.render_frame(
                ctx,
                &mut classic,
                ClassicFrameInput {
                    state: &state,
                    audio_level: 0.0,
                    account: &mut account,
                    feed_state: &feed_state,
                    liked_ids: &liked_ids,
                    liked_tracks: &[],
                    history: &[],
                    home_feed: &home_feed,
                    np_related_tracks: &[],
                    np_artist_tracks: &[],
                    np_related_loading: false,
                    explore_state: &explore_state,
                    search_state: &search_state,
                    artist_page: None,
                    playlist_page: None,
                    is_searching: false,
                    status_msg: "",
                    error_msg: None,
                    has_dismissable_error: false,
                    ram: Default::default(),
                    gpu_adapter_name: "Test GPU",
                    window_maximized: false,
                    window_fullscreen: false,
                    window_visible: true,
                    window_minimized: false,
                    theme_preset: ThemePreset::M3eTonal,
                    wallpaper_path: None,
                    wallpaper_backdrop: &mut wp_backdrop,
                    artwork: &mut artwork,
                    row_drag: &mut row_drag,
                    volume_wheel: &mut volume_wheel,
                    seek_wheel: &mut seek_wheel,
                    cache_storage: &mut cache_storage,
                    data_dir: &data_dir,
                    downloads: &mut downloads,
                },
            );
            assert!(frame_out.debounce_repaint.is_none());
        });

        assert!(!shell.needs_repaint());
        assert!(!out.shapes.iter().any(|cs| matches!(cs.shape, Shape::Callback(_))));
        let text = collect_rendered_text(&out.shapes);
        assert!(text.contains("Vibe"));
        assert!(text.contains("Tìm nhanh..."));
        assert!(!text.contains("Audio Telemetry"));
        assert!(!text.contains("Thông số âm thanh"));
    }

    #[test]
    fn top_right_action_island_order_and_grid_helpers_are_exact() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let mut shell = M3eShellState::default();
        let mut classic = ClassicShell::new(None);
        classic.appearance.ui_family = UiFamily::M3eExpressive;

        let state = sample_audio_state();
        let mut account = AccountUiState::default();
        let feed_state = FeedState::default();
        let liked_ids = HashSet::new();
        let home_feed = HomeFeedState::default();
        let explore_state = ExploreState::default();
        let search_state = SearchState::default();
        let mut wp_backdrop = WallpaperBackdrop::default();
        let mut row_drag = None;
        let mut volume_wheel = VolumeWheel::default();
        let mut seek_wheel = SeekWheel::default();
        let mut cache_storage = cache::Storage::default();
        let data_dir = PathBuf::from(".");
        let mut downloads = DownloadsUiState::default();

        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));

        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                let _ = shell.render_frame(
                    ctx,
                    &mut classic,
                    ClassicFrameInput {
                        state: &state,
                        audio_level: 0.0,
                        account: &mut account,
                        feed_state: &feed_state,
                        liked_ids: &liked_ids,
                        liked_tracks: &[],
                        history: &[],
                        home_feed: &home_feed,
                        np_related_tracks: &[],
                        np_artist_tracks: &[],
                        np_related_loading: false,
                        explore_state: &explore_state,
                        search_state: &search_state,
                        artist_page: None,
                        playlist_page: None,
                        is_searching: false,
                        status_msg: "",
                        error_msg: None,
                        has_dismissable_error: false,
                        ram: Default::default(),
                        gpu_adapter_name: "Test GPU",
                        window_maximized: false,
                        window_fullscreen: false,
                        window_visible: true,
                        window_minimized: false,
                        theme_preset: ThemePreset::M3eTonal,
                        wallpaper_path: None,
                        wallpaper_backdrop: &mut wp_backdrop,
                        artwork: &mut artwork,
                        row_drag: &mut row_drag,
                        volume_wheel: &mut volume_wheel,
                        seek_wheel: &mut seek_wheel,
                        cache_storage: &mut cache_storage,
                        data_dir: &data_dir,
                        downloads: &mut downloads,
                    },
                );
            },
        );

        let edit_x = shell.last_edit_btn_rect.expect("Edit & Pin icon button rendered").left();
        let studio_x = shell.last_studio_btn_rect.expect("M3E Studio icon button rendered").left();
        assert!(
            edit_x < studio_x,
            "Edit & Pin ({edit_x}) must appear left of M3E Studio ({studio_x})"
        );

        // Verify the window glyphs and exact left-to-right click order.
        let right_island = shell.last_right_island_rect();
        let close_x = right_island.right() - 26.0;
        let max_btn_x = close_x - 38.0;
        let min_btn_x = max_btn_x - 38.0;
        let fs_btn_x = min_btn_x - 38.0;
        assert!(studio_x + 40.0 < fs_btn_x);
        for x in [fs_btn_x, min_btn_x, max_btn_x, close_x] {
            let center = pos2(x, right_island.center().y);
            assert!(out.shapes.iter().any(|entry| {
                let bounds = entry.shape.visual_bounding_rect();
                bounds.center().distance(center) < 1.5 && (6.0..=20.0).contains(&bounds.width())
            }), "expected window control glyph at {center:?}");
        }

        let mut click_at = |x: f32| -> WindowActions {
            let mut acc = WindowActions::default();
            let pos = pos2(x, right_island.center().y);
            for pressed in [true, false] {
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        events: vec![
                            egui::Event::PointerMoved(pos),
                            egui::Event::PointerButton {
                                pos,
                                button: egui::PointerButton::Primary,
                                pressed,
                                modifiers: egui::Modifiers::NONE,
                            },
                        ],
                        ..Default::default()
                    },
                    |ctx| {
                        let fout = shell.render_frame(
                            ctx,
                            &mut classic,
                            ClassicFrameInput {
                                state: &state,
                                audio_level: 0.0,
                                account: &mut account,
                                feed_state: &feed_state,
                                liked_ids: &liked_ids,
                                liked_tracks: &[],
                                history: &[],
                                home_feed: &home_feed,
                                np_related_tracks: &[],
                                np_artist_tracks: &[],
                                np_related_loading: false,
                                explore_state: &explore_state,
                                search_state: &search_state,
                                artist_page: None,
                                playlist_page: None,
                                is_searching: false,
                                status_msg: "",
                                error_msg: None,
                                has_dismissable_error: false,
                                ram: Default::default(),
                                gpu_adapter_name: "Test GPU",
                                window_maximized: false,
                                window_fullscreen: false,
                                window_visible: true,
                                window_minimized: false,
                                theme_preset: ThemePreset::M3eTonal,
                                wallpaper_path: None,
                                wallpaper_backdrop: &mut wp_backdrop,
                                artwork: &mut artwork,
                                row_drag: &mut row_drag,
                                volume_wheel: &mut volume_wheel,
                                seek_wheel: &mut seek_wheel,
                                cache_storage: &mut cache_storage,
                                data_dir: &data_dir,
                                downloads: &mut downloads,
                            },
                        );
                        acc.toggle_fullscreen |= fout.win_actions.toggle_fullscreen;
                        acc.minimize |= fout.win_actions.minimize;
                        acc.toggle_maximize |= fout.win_actions.toggle_maximize;
                        acc.close |= fout.win_actions.close;
                    },
                );
            }
            acc
        };
        assert!(click_at(fs_btn_x).toggle_fullscreen, "slot 1 must be Fullscreen");
        assert!(click_at(min_btn_x).minimize, "slot 2 must be Minimize");
        assert!(click_at(max_btn_x).toggle_maximize, "slot 3 must be Maximize");
        assert!(click_at(close_x).close, "slot 4 (rightmost) must be Close");

        // Explore 2-column split check across widths.
        for w in [500.0_f32, 900.0, 1280.0, 1920.0] {
            let row = Rect::from_min_size(pos2(20.0, 100.0), vec2(w, 58.0));
            let (l, r) = split_two_column_row(row, 14.0);
            assert!(
                l.right() < r.left(),
                "Explore 2-col rects overlapped at w={w}: l.right={} vs r.left={}",
                l.right(),
                r.left()
            );
        }

        // Home responsive grid calculation check.
        for w in [320.0_f32, 640.0, 960.0, 1280.0, 1800.0] {
            let row = Rect::from_min_size(Pos2::ZERO, vec2(w, 60.0));
            let (l, r) = split_two_column_row(row, 14.0);
            assert!(
                l.right() < r.left(),
                "Explore 2-col rects overlapped at w={w}: l.right={} vs r.left={}",
                l.right(),
                r.left()
            );
        }
    }

    #[test]
    fn zen_fullscreen_hides_top_bar_and_settles_idle_when_paused() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let mut shell = M3eShellState::default();
        let mut classic = ClassicShell::new(None);
        classic.appearance.ui_family = UiFamily::M3eExpressive;

        let state = sample_audio_state();
        let mut account = AccountUiState::default();
        let feed_state = FeedState::default();
        let liked_ids = HashSet::new();
        let home_feed = HomeFeedState::default();
        let explore_state = ExploreState::default();
        let search_state = SearchState::default();
        let mut wp_backdrop = WallpaperBackdrop::default();
        let mut row_drag = None;
        let mut volume_wheel = VolumeWheel::default();
        let mut seek_wheel = SeekWheel::default();
        let mut cache_storage = cache::Storage::default();
        let data_dir = PathBuf::from(".");
        let mut downloads = DownloadsUiState::default();

        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0))),
                ..Default::default()
            },
            |ctx| {
                let _ = shell.render_frame(
                    ctx,
                    &mut classic,
                    ClassicFrameInput {
                        state: &state,
                        audio_level: 0.0,
                        account: &mut account,
                        feed_state: &feed_state,
                        liked_ids: &liked_ids,
                        liked_tracks: &[],
                        history: &[],
                        home_feed: &home_feed,
                        np_related_tracks: &[],
                        np_artist_tracks: &[],
                        np_related_loading: false,
                        explore_state: &explore_state,
                        search_state: &search_state,
                        artist_page: None,
                        playlist_page: None,
                        is_searching: false,
                        status_msg: "",
                        error_msg: None,
                        has_dismissable_error: false,
                        ram: Default::default(),
                        gpu_adapter_name: "Test GPU",
                        window_maximized: false,
                        window_fullscreen: true,
                        window_visible: true,
                        window_minimized: false,
                        theme_preset: ThemePreset::M3eTonal,
                        wallpaper_path: None,
                        wallpaper_backdrop: &mut wp_backdrop,
                        artwork: &mut artwork,
                        row_drag: &mut row_drag,
                        volume_wheel: &mut volume_wheel,
                        seek_wheel: &mut seek_wheel,
                        cache_storage: &mut cache_storage,
                        data_dir: &data_dir,
                        downloads: &mut downloads,
                    },
                );
            },
        );
        assert!(!shell.needs_repaint());
        let text = collect_rendered_text(&out.shapes);
        assert!(!text.contains("M3E Studio"));
        assert!(!text.contains("Sửa & Ghim"));
        assert!(text.contains("Chưa phát bài nào"));
    }

    #[test]
    fn mini_dock_open_morph_disc_closes_detail_page_and_returns_to_now_playing() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let mut shell = M3eShellState {
            destination: M3eDestination::Home,
            ..Default::default()
        };
        let mut classic = ClassicShell::new(None);
        classic.appearance.ui_family = UiFamily::M3eExpressive;

        let state = sample_audio_state();
        let mut account = AccountUiState::default();
        let feed_state = FeedState::default();
        let liked_ids = HashSet::new();
        let home_feed = HomeFeedState::default();
        let explore_state = ExploreState::default();
        let search_state = SearchState::default();
        let mut wp_backdrop = WallpaperBackdrop::default();
        let mut row_drag = None;
        let mut volume_wheel = VolumeWheel::default();
        let mut seek_wheel = SeekWheel::default();
        let mut cache_storage = cache::Storage::default();
        let data_dir = PathBuf::from(".");
        let mut downloads = DownloadsUiState::default();
        let playlist_page = PlaylistPageState {
            playlist: PlaylistSummary {
                id: 99,
                system_urn: None,
                title: "Detail Mix".to_string(),
                creator: "Tester".to_string(),
                artwork_url: None,
                permalink_url: String::new(),
                track_count: 0,
                is_album: false,
            },
            slots: Vec::new(),
            tracks: Vec::new(),
            hydrated_map: HashMap::new(),
            total_expected: 0,
            hydrated_count: 0,
            is_initial_loading: false,
            is_hydrating_more: false,
            error_msg: None,
            previous_nav: NavDestination::Home,
            request_gen: 1,
        };

        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));

        // Warm up 1 frame so `install_m3e_fonts` takes effect, then locate "Vibe" top nav pill button.
        let mut run_pl_frame = |events: Vec<egui::Event>| {
            let mut close_out = false;
            let mut nav_rect = Rect::NOTHING;
            let full = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    let fout = shell.render_frame(
                        ctx,
                        &mut classic,
                        ClassicFrameInput {
                            state: &state,
                            audio_level: 0.0,
                            account: &mut account,
                            feed_state: &feed_state,
                            liked_ids: &liked_ids,
                            liked_tracks: &[],
                            history: &[],
                            home_feed: &home_feed,
                            np_related_tracks: &[],
                            np_artist_tracks: &[],
                            np_related_loading: false,
                            explore_state: &explore_state,
                            search_state: &search_state,
                            artist_page: None,
                            playlist_page: Some(&playlist_page),
                            is_searching: false,
                            status_msg: "",
                            error_msg: None,
                            has_dismissable_error: false,
                            ram: Default::default(),
                            gpu_adapter_name: "Test GPU",
                            window_maximized: false,
                            window_fullscreen: false,
                            window_visible: true,
                            window_minimized: false,
                            theme_preset: ThemePreset::M3eTonal,
                            wallpaper_path: None,
                            wallpaper_backdrop: &mut wp_backdrop,
                            artwork: &mut artwork,
                            row_drag: &mut row_drag,
                            volume_wheel: &mut volume_wheel,
                            seek_wheel: &mut seek_wheel,
                            cache_storage: &mut cache_storage,
                            data_dir: &data_dir,
                            downloads: &mut downloads,
                        },
                    );
                    close_out = fout.view_actions.close_playlist_page;
                    nav_rect = shell.last_nav_pill_rect();
                },
            );
            (full, close_out, nav_rect)
        };

        let _ = run_pl_frame(Vec::new());
        let (_out, _, nav_rect) = run_pl_frame(Vec::new());
        // Vibe is the first (collapsed icon-only) tab inside the nav pill when a detail page is open.
        let click_at = pos2(nav_rect.left() + 5.0 + 19.0, nav_rect.center().y);

        let mut close_pl = false;
        let _ = run_pl_frame(vec![egui::Event::PointerMoved(click_at)]);
        for pressed in [true, false] {
            let (_, closed, _) = run_pl_frame(vec![
                egui::Event::PointerMoved(click_at),
                egui::Event::PointerButton {
                    pos: click_at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
            close_pl |= closed;
        }
        assert!(close_pl, "clicking Vibe nav tab must close open playlist detail page");
        assert_eq!(shell.destination, M3eDestination::Bento);
    }

    #[test]
    fn release_wallpaper_buffers_drops_buffers_preserving_seed() {
        let mut shell = M3eShellState::default();
        let wp = LoadedWallpaper {
            rgba: vec![30, 180, 120, 255, 30, 180, 120, 255, 30, 180, 120, 255, 30, 180, 120, 255],
            width: 2,
            height: 2,
            dominant_seed: [30, 180, 120],
        };
        shell
            .wallpaper_state
            .set_loaded(r"C:\Wallpapers\forest.png".to_string(), wp);
        let prev_gen = shell.wallpaper_gen;
        shell.release_wallpaper_buffers();
        assert!(!shell.wallpaper_state.has_buffers());
        assert_eq!(shell.wallpaper_gen, prev_gen.wrapping_add(1));
        assert_eq!(shell.wallpaper_state.dominant_seed(), Some([30, 180, 120]));
    }

    #[test]
    fn resolve_seed_handles_preset_and_monochrome() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let mut shell = M3eShellState::default();
        let mut classic = ClassicShell::new(None);
        classic.appearance.m3e.seed_source = M3eSeedSource::Preset;
        classic.appearance.m3e.color_preset = M3eColorPreset::Rose;
        assert_eq!(
            shell.resolve_seed(&classic, None, None, &artwork),
            M3eColorPreset::Rose.seed_rgb()
        );
    }

    fn sample_track(id: u64, title: &str) -> bong::models::Track {
        bong::models::Track {
            id,
            title: title.to_string(),
            artist: format!("Artist {id}"),
            duration_ms: 180_000,
            artwork_url: None,
            waveform_url: None,
            permalink_url: format!("https://soundcloud.com/test/track-{id}"),
            transcodings: Vec::new(),
        }
    }

    struct TestShellHarness {
        _rt: tokio::runtime::Runtime,
        artwork: ArtworkCache,
        shell: M3eShellState,
        classic: ClassicShell,
        state: AudioState,
        account: AccountUiState,
        feed_state: FeedState,
        liked_ids: HashSet<u64>,
        home_feed: HomeFeedState,
        np_related_tracks: Vec<Track>,
        explore_state: ExploreState,
        search_state: SearchState,
        playlist_page: Option<PlaylistPageState>,
        history: Vec<bong::models::PlayHistoryEntry>,
        wp_backdrop: WallpaperBackdrop,
        row_drag: Option<crate::ui::row_drag::RowDrag>,
        volume_wheel: VolumeWheel,
        seek_wheel: SeekWheel,
        cache_storage: cache::Storage,
        data_dir: PathBuf,
        downloads: DownloadsUiState,
    }

    impl TestShellHarness {
        fn new(dest: M3eDestination) -> Self {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("tokio rt");
            let artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
            let shell = M3eShellState {
                destination: dest,
                ..Default::default()
            };
            let mut classic = ClassicShell::new(None);
            classic.appearance.ui_family = UiFamily::M3eExpressive;
            Self {
                _rt: rt,
                artwork,
                shell,
                classic,
                state: sample_audio_state(),
                account: AccountUiState::default(),
                feed_state: FeedState::default(),
                liked_ids: HashSet::new(),
                home_feed: HomeFeedState::default(),
                np_related_tracks: Vec::new(),
                explore_state: ExploreState::default(),
                search_state: SearchState::default(),
                playlist_page: None,
                history: Vec::new(),
                wp_backdrop: WallpaperBackdrop::default(),
                row_drag: None,
                volume_wheel: VolumeWheel::default(),
                seek_wheel: SeekWheel::default(),
                cache_storage: cache::Storage::default(),
                data_dir: PathBuf::from("."),
                downloads: DownloadsUiState::default(),
            }
        }

        fn step(
            &mut self,
            ctx: &egui::Context,
            screen: Rect,
            time: f64,
            events: Vec<egui::Event>,
            window_maximized: bool,
        ) -> (egui::FullOutput, ClassicFrameOutput) {
            self.step_with_window(ctx, screen, time, events, window_maximized, false)
        }

        fn step_with_window(
            &mut self,
            ctx: &egui::Context,
            screen: Rect,
            time: f64,
            events: Vec<egui::Event>,
            window_maximized: bool,
            window_fullscreen: bool,
        ) -> (egui::FullOutput, ClassicFrameOutput) {
            let mut frame_out = ClassicFrameOutput::default();
            let full = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    let mut esc_toggle_fullscreen = false;
                    let _ = self.shell.handle_escape(
                        ctx,
                        &mut self.account,
                        window_fullscreen,
                        &mut esc_toggle_fullscreen,
                    );
                    frame_out = self.shell.render_frame(
                        ctx,
                        &mut self.classic,
                        ClassicFrameInput {
                            state: &self.state,
                            audio_level: 0.0,
                            account: &mut self.account,
                            feed_state: &self.feed_state,
                            liked_ids: &self.liked_ids,
                            liked_tracks: &[],
                            history: &self.history,
                            home_feed: &self.home_feed,
                            np_related_tracks: &self.np_related_tracks,
                            np_artist_tracks: &[],
                            np_related_loading: false,
                            explore_state: &self.explore_state,
                            search_state: &self.search_state,
                            artist_page: None,
                            playlist_page: self.playlist_page.as_ref(),
                            is_searching: false,
                            status_msg: "",
                            error_msg: None,
                            has_dismissable_error: false,
                            ram: Default::default(),
                            gpu_adapter_name: "Test GPU",
                            window_maximized,
                            window_fullscreen,
                            window_visible: true,
                            window_minimized: false,
                            theme_preset: ThemePreset::M3eTonal,
                            wallpaper_path: None,
                            wallpaper_backdrop: &mut self.wp_backdrop,
                            artwork: &mut self.artwork,
                            row_drag: &mut self.row_drag,
                            volume_wheel: &mut self.volume_wheel,
                            seek_wheel: &mut self.seek_wheel,
                            cache_storage: &mut self.cache_storage,
                            data_dir: &self.data_dir,
                            downloads: &mut self.downloads,
                        },
                    );
                    frame_out.win_actions.toggle_fullscreen |= esc_toggle_fullscreen;
                },
            );
            (full, frame_out)
        }

        fn click(
            &mut self,
            ctx: &egui::Context,
            screen: Rect,
            pos: Pos2,
            time_base: f64,
        ) -> WindowActions {
            let mut acc = WindowActions::default();
            for (idx, pressed) in [true, false].into_iter().enumerate() {
                let (_, fout) = self.step(
                    ctx,
                    screen,
                    time_base + idx as f64 * 0.016,
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    false,
                );
                acc.close |= fout.win_actions.close;
                acc.minimize |= fout.win_actions.minimize;
                acc.toggle_maximize |= fout.win_actions.toggle_maximize;
                acc.toggle_fullscreen |= fout.win_actions.toggle_fullscreen;
                acc.toggle_mini_player |= fout.win_actions.toggle_mini_player;
            }
            acc
        }
    }

    #[test]
    fn edit_trigger_collapses_outside_vibe_and_settles() {
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));
        let mut h = TestShellHarness::new(M3eDestination::Bento);
        let mut time = 0.016;
        h.step(&ctx, screen, time, Vec::new(), false);
        assert!(h.shell.last_edit_btn_rect.is_some_and(|rect| rect.width() >= 30.0));

        for dest in [
            M3eDestination::Home, M3eDestination::Explore, M3eDestination::Library,
            M3eDestination::Search, M3eDestination::Settings,
        ] {
            h.shell.destination = dest;
            time += 0.016;
            h.step(&ctx, screen, time, Vec::new(), false);
            assert!(h.shell.last_edit_btn_rect.is_none(), "{dest:?} must have no edit hit target");
            if dest == M3eDestination::Home {
                let reveal = h.shell.vibe_edit_spring.unwrap().value;
                assert!((0.0..1.0).contains(&reveal));
            }
            for _ in 0..45 {
                time += 0.016;
                h.step(&ctx, screen, time, Vec::new(), false);
            }
            let spring = h.shell.vibe_edit_spring.unwrap();
            assert!(spring.is_settled());
            assert_eq!(action_island::slot_width(spring.value), 0.0);
        }

        h.shell.destination = M3eDestination::Bento;
        for _ in 0..45 {
            time += 0.016;
            h.step(&ctx, screen, time, Vec::new(), false);
        }
        assert!(h.shell.last_edit_btn_rect.is_some_and(|rect| rect.width() >= 30.0));

        h.shell.toggle_focus();
        for _ in 0..70 {
            time += 0.016;
            h.step(&ctx, screen, time, Vec::new(), false);
        }
        assert!(h.shell.last_edit_btn_rect.is_none());
        assert_eq!(action_island::slot_width(h.shell.vibe_edit_spring.unwrap().value), 0.0);
        assert!(!h.shell.needs_repaint());
    }

    #[test]
    fn window_chrome_keeps_one_anchored_action_island_through_focus() {
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));
        let mut h = TestShellHarness::new(M3eDestination::Bento);
        let mut time = 0.016;
        h.step(&ctx, screen, time, Vec::new(), false);
        time += 0.016;
        h.step(&ctx, screen, time, Vec::new(), false);
        let anchor = h.shell.last_right_island_rect();
        let studio = h.shell.last_studio_btn_rect.unwrap();
        let randomize = h.shell.last_randomize_btn_rect.unwrap();

        for focus in [true, false] {
            h.shell.toggle_focus();
            for _ in 0..110 {
                time += 0.016;
                let (frame, _) = h.step(&ctx, screen, time, Vec::new(), false);
                let island = h.shell.last_right_island_rect();
                let islands = frame
                    .shapes
                    .iter()
                    .filter(|entry| {
                        matches!(&entry.shape,
                            Shape::Rect(shape)
                                if shape.rect.right() == anchor.right()
                                && shape.rect.height() == action_island::HEIGHT
                                && shape.corner_radius.ne == 21
                        )
                    })
                    .count();
                assert_eq!(islands, 1);
                assert_eq!(
                    (island.right(), island.top()),
                    (anchor.right(), anchor.top())
                );
                assert_eq!(h.shell.last_studio_btn_rect, Some(studio));
                assert_eq!(h.shell.last_randomize_btn_rect, Some(randomize));
                assert_eq!(
                    ctx.layer_id_at(studio.center()),
                    Some(M3eLayer::WindowChrome.layer_id())
                );
            }

            for (spring, visible) in [
                (h.shell.avatar_spring, !focus),
                (h.shell.vibe_edit_spring, !focus),
                (h.shell.settings_spring, !focus),
                (h.shell.mini_player_spring, focus),
            ] {
                let mut spring = spring.unwrap();
                assert_eq!(spring.spec, PANEL_SLIDE);
                assert_eq!(spring.value, f32::from(visible));
                assert!(!spring.step(0.016));
            }
            assert!(!h.shell.needs_repaint());
            if focus {
                let mini = h.shell.last_mini_btn_rect.unwrap().center();
                time += 0.016;
                assert!(h.click(&ctx, screen, mini, time).toggle_mini_player);
                time += 0.016;
            }
        }
    }

    #[test]
    fn quick_randomize_in_main_edit_and_focus_uses_current_sync_mode() {
        use bong::config::{BlockDecorMode, PlayerSurfaceBgMode};

        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));
        let mut h = TestShellHarness::new(M3eDestination::Bento);
        h.step(&ctx, screen, 0.016, Vec::new(), false);
        let main = h.shell.last_randomize_btn_rect.expect("Main quick randomize");
        let studio = h.shell.last_studio_btn_rect.expect("Main Studio button");
        assert_eq!(main.left() - studio.right(), action_island::GAP);

        h.click(&ctx, screen, main.center(), 0.04);
        let cfg = &h.classic.appearance.m3e;
        assert_eq!((cfg.backdrop_seed, cfg.block_decor_seed), (1, 0));
        assert_eq!(cfg.block_decor_mode, BlockDecorMode::Default);

        h.shell.bento_state.edit_mode = true;
        h.classic.appearance.m3e.sync_decor_random = true;
        h.step(&ctx, screen, 0.08, Vec::new(), false);
        let edit = h.shell.last_randomize_btn_rect.expect("Edit quick randomize");
        h.click(&ctx, screen, edit.center(), 0.10);
        let cfg = &h.classic.appearance.m3e;
        assert_eq!((cfg.backdrop_seed, cfg.block_decor_seed), (2, 1));
        assert_eq!(cfg.block_decor_mode, BlockDecorMode::Default);
        h.shell.bento_state.exit_edit_mode();

        h.shell.toggle_focus();
        h.shell.toggle_settings();
        let mut time = 0.12;
        for _ in 0..70 {
            time += 0.016;
            h.step(&ctx, screen, time, Vec::new(), false);
        }
        let focus_randomize = h.shell.last_randomize_btn_rect.expect("Focus randomize").center();
        assert_eq!(ctx.layer_id_at(focus_randomize), Some(M3eLayer::WindowChrome.layer_id()));
        time += 0.016;
        h.click(&ctx, screen, focus_randomize, time);
        let cfg = &h.classic.appearance.m3e;
        assert_eq!((cfg.backdrop_seed, cfg.block_decor_seed), (3, 2));
        assert_eq!(cfg.focus_bg_mode, PlayerSurfaceBgMode::AppBackdrop);
        assert_eq!(cfg.block_decor_mode, BlockDecorMode::Default);

        h.classic.appearance.m3e.sync_decor_random = false;
        time += 0.048;
        h.click(&ctx, screen, focus_randomize, time);
        assert_eq!(h.classic.appearance.m3e.backdrop_seed, 4);
        assert_eq!(h.classic.appearance.m3e.block_decor_seed, 2);
    }

    #[test]
    fn top_bar_studio_and_settings_open_separate_destinations() {
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));
        let mut h = TestShellHarness::new(M3eDestination::Home);
        h.shell.toggle_queue_drawer();
        let _ = h.step(&ctx, screen, 0.0, Vec::new(), false);
        let studio = h.shell.last_studio_btn_rect.expect("studio icon button rect").center();
        let settings = h.shell.last_settings_btn_rect.expect("settings icon button rect").center();
        assert!(settings.x < studio.x, "contextual Settings sits before fixed Studio");
        assert_eq!(studio.y, settings.y);
        h.click(&ctx, screen, studio, 0.05);
        assert!(h.shell.is_settings_open());
        assert!(!h.shell.is_queue_open());
        assert_eq!(h.shell.destination, M3eDestination::Home);
        h.click(&ctx, screen, settings, 0.1);
        assert!(!h.shell.is_settings_open());
        assert_eq!(h.shell.destination, M3eDestination::Settings);
        assert!(!h.shell.toggle_full_settings(false));
        assert_eq!(h.shell.destination, M3eDestination::Home);
        assert!(h.shell.toggle_full_settings(false));
        assert_eq!(h.shell.destination, M3eDestination::Settings);
        h.shell.toggle_focus();
        assert!(h.shell.toggle_full_settings(false));
        assert!(!h.shell.is_focus_open());
        assert_eq!(h.shell.destination, M3eDestination::Settings);
        assert!(h.shell.toggle_full_settings(true));
        assert_eq!(h.shell.destination, M3eDestination::Settings);
        assert!(!h.shell.toggle_full_settings(false));
        assert_eq!(h.shell.destination, M3eDestination::Home);
    }

    #[test]
    fn drawers_do_not_overlap_top_chrome_or_mini_dock_and_are_mutually_exclusive() {
        let mut h = TestShellHarness::new(M3eDestination::Home);
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));

        // Open M3E Studio -> Queue must stay closed; drawer bounded between TOP_BAR_H & mini-dock.
        h.shell.toggle_settings();
        assert!(h.shell.is_settings_open() && !h.shell.is_queue_open());
        let mut t = 0.0;
        for _ in 0..80 {
            t += 0.016;
            let _ = h.step(&ctx, screen, t, Vec::new(), false);
        }
        let settings_rect = h
            .shell
            .last_settings_drawer_rect()
            .expect("settings drawer rect must be recorded");
        assert!(settings_rect.top() >= TOP_BAR_H - 0.5);
        assert!(settings_rect.bottom() <= screen.bottom() - SHARED_PLAYER_BAR_H + 0.5);
        if let Some(bar_rect) = h.shell.last_mini_dock_rect() {
            assert!(
                bar_rect.top() - settings_rect.bottom() >= 7.5,
                "M3E Studio drawer must leave 8px gap above Playbar (bar_top={}, drawer_bottom={})",
                bar_rect.top(),
                settings_rect.bottom()
            );
        }

        // Close & Minimize buttons in Top Bar remain 100% clickable while M3E Studio is open.
        let right_island = h.shell.last_right_island_rect();
        let close_pos = pos2(right_island.right() - 26.0, right_island.center().y);
        let win_close = h.click(&ctx, screen, close_pos, t + 0.05);
        assert!(win_close.close, "Close must remain clickable over M3E Studio scrim");

        // Opening Queue Drawer closes M3E Studio (mutual exclusivity) and obeys same bounds.
        h.shell.toggle_queue_drawer();
        assert!(h.shell.is_queue_open() && !h.shell.is_settings_open());
        t += 0.1;
        for _ in 0..80 {
            t += 0.016;
            let _ = h.step(&ctx, screen, t, Vec::new(), false);
        }
        let queue_rect = h
            .shell
            .last_queue_drawer_rect()
            .expect("queue drawer rect must be recorded");
        assert!(queue_rect.top() >= TOP_BAR_H - 0.5);
        assert!(queue_rect.bottom() <= screen.bottom() + 0.5);
        if let Some(dock_rect) = h.shell.last_mini_dock_rect() {
            assert!(
                dock_rect.top() >= queue_rect.bottom() - 0.5,
                "floating playbar {dock_rect:?} must not overlap queue drawer {queue_rect:?}"
            );
        }

        let min_pos = pos2(right_island.right() - 26.0 - 76.0, right_island.center().y);
        let win_min = h.click(&ctx, screen, min_pos, t + 0.05);
        assert!(win_min.minimize, "Minimize must remain clickable while Queue Drawer is open");
    }

    #[test]
    fn right_action_island_does_not_stretch_when_maximized() {
        let mut h = TestShellHarness::new(M3eDestination::Bento);
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);

        let s_1280 = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 720.0));
        // Warm up 1 frame so `install_m3e_fonts` takes effect before comparing widths.
        let _ = h.step(&ctx, s_1280, 0.016, Vec::new(), false);
        let _ = h.step(&ctx, s_1280, 0.032, Vec::new(), false);
        let w_1280 = h.shell.last_right_island_rect().width();

        let s_1920 = Rect::from_min_size(Pos2::ZERO, vec2(1920.0, 1080.0));
        let _ = h.step(&ctx, s_1920, 0.048, Vec::new(), true);
        let w_1920 = h.shell.last_right_island_rect().width();

        assert!(w_1280 > 180.0 && w_1920 < 540.0, "w_1280={w_1280}, w_1920={w_1920}");
        assert!(
            (w_1920 - w_1280).abs() < 2.0,
            "right island stretched on maximize: 1280={w_1280} vs 1920={w_1920}"
        );
    }

    #[test]
    fn mini_dock_renders_seekbar_and_queue_toggle_within_bounds() {
        let mut h = TestShellHarness::new(M3eDestination::Home);
        h.state.active_track = Some(sample_track(10, "Dock Track"));
        h.state.position_ms = 45_000;
        h.state.duration_ms = 180_000;
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));

        let (full, _) = h.step(&ctx, screen, 0.016, Vec::new(), false);
        let dock_rect = h
            .shell
            .last_mini_dock_rect()
            .expect("mini-dock must render on Home tab");
        assert!(dock_rect.height() >= SHARED_PLAYER_BAR_H - 1.0);
        assert!(dock_rect.bottom() <= screen.bottom() + 0.5);

        let text = collect_rendered_text(&full.shapes);
        assert!(!text.contains("Mở Đĩa Morph"));
        assert!(text.contains("00:45"));
        assert!(text.contains("03:00"));

        // Hover center of shared bar seekbar -> SeekWheel activates and seeks +5s.
        let seek_hover_pos = pos2(dock_rect.center().x, dock_rect.bottom() - 26.0);
        let _ = h.step(
            &ctx,
            screen,
            0.032,
            vec![egui::Event::PointerMoved(seek_hover_pos)],
            false,
        );
        assert!(
            h.seek_wheel.is_over(),
            "hovering shared bar seekbar must arm SeekWheel"
        );
        let mut w_events = vec![egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: vec2(0.0, 1.0),
            modifiers: egui::Modifiers::NONE,
        }];
        let mut w_phases = std::collections::VecDeque::from([egui::TouchPhase::Move]);
        assert!(h.seek_wheel.take(
            &mut w_events,
            &mut w_phases,
            1.0,
            Some(seek_hover_pos),
            45.0,
            180.0
        ));
        assert_eq!(h.seek_wheel.target(), Some(50.0));

        // Click Queue toggle button in shared bar right zone (just left of Focus chevron).
        // Panel right margin 22 + Frame inner margin 10 + Focus btn 34 + gap 6 + half Queue btn 17 = 89 px from right.
        let queue_btn_pos = pos2(dock_rect.right() - 89.0, dock_rect.center().y - 3.0);
        assert!(dock_rect.contains(queue_btn_pos));
        let _ = h.click(&ctx, screen, queue_btn_pos, 0.08);
        assert!(
            h.shell.is_queue_open(),
            "clicking shared bar Queue toggle must open Global Queue Drawer"
        );
    }

    #[test]
    fn focus_view_toggle_preserves_tab_and_renders_up_next_autoplay_and_chrome() {
        let mut h = TestShellHarness::new(M3eDestination::Explore);
        let t1 = sample_track(1, "Focus Song");
        let t2 = sample_track(2, "Next Song");
        h.state.active_track = Some(t1.clone());
        h.state.queue = vec![t1, t2].into();
        h.state.queue_index = Some(0);

        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));

        h.shell.toggle_queue_drawer();
        h.shell.toggle_focus();
        assert!(h.shell.is_focus_open());
        let mut t = 0.016;
        let mut full = egui::FullOutput::default();
        for _ in 0..45 {
            t += 0.016;
            full = h.step(&ctx, screen, t, Vec::new(), false).0;
        }
        let text = collect_rendered_text(&full.shapes);
        assert!(text.contains("Focus Song"));
        assert!(text.contains("Next Song"));
        assert!(text.contains("Tự động phát bài tương tự"));

        // Window chrome remains clickable in Focus View.
        let win_close = h.click(&ctx, screen, pos2(screen.right() - 38.0, TOP_BAR_H * 0.5), t + 0.02);
        assert!(win_close.close, "Focus View Close chrome must remain clickable");

        // Esc closes Focus View and preserves active tab without resetting maximize.
        let (_, esc_out) = h.step(
            &ctx,
            screen,
            t + 0.08,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            true,
        );
        assert!(!h.shell.is_focus_open());
        assert_eq!(h.shell.destination(), M3eDestination::Explore);
        assert!(!esc_out.win_actions.toggle_maximize);
    }

    #[test]
    fn home_shelves_render_single_row_horizontal_carousels() {
        let mut h = TestShellHarness::new(M3eDestination::Home);
        h.home_feed.quick_picks = (0..12)
            .map(|i| sample_track(100 + i, &format!("QuickTrack {i}")))
            .collect();
        h.home_feed.mixed_selections = vec![bong::models::MixedSelection {
            id: "mix_0".to_string(),
            title: "Mixed Vibes".to_string(),
            description: None,
            playlists: (0..12)
                .map(|i| PlaylistSummary {
                    id: 200 + i,
                    system_urn: None,
                    title: format!("Mix {i}"),
                    creator: "DJ".to_string(),
                    artwork_url: None,
                    permalink_url: String::new(),
                    track_count: 10,
                    is_album: false,
                })
                .collect(),
        }];

        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));

        let _ = h.step(&ctx, screen, 0.016, Vec::new(), false);
        let (full, _) = h.step(&ctx, screen, 2.0, Vec::new(), false);

        assert!(
            crate::ui::classic::shelf::shelf_is_overflowing(&ctx, "m3e_home_quick_picks"),
            "Quick Picks shelf must overflow horizontally in single-row SmoothShelf"
        );

        fn find_y_label(shapes: &[egui::epaint::ClippedShape], needle: &str) -> Option<f32> {
            fn walk(shape: &Shape, needle: &str) -> Option<f32> {
                match shape {
                    Shape::Text(t) if t.galley.job.text == needle => Some(t.pos.y),
                    Shape::Vec(v) => v.iter().find_map(|s| walk(s, needle)),
                    _ => None,
                }
            }
            shapes.iter().find_map(|cs| walk(&cs.shape, needle))
        }
        let y_quick_hdr = find_y_label(&full.shapes, "Gợi ý nhanh")
            .expect("Quick Picks header must render");
        let y_singles_hdr =
            find_y_label(&full.shapes, i18n::m3e_text(AppLanguage::Vi, M3eTextKey::HomeSingles))
                .unwrap_or(f32::INFINITY);

        let mut title_ys = Vec::new();
        fn collect_title_ys(shape: &Shape, min_y: f32, max_y: f32, ys: &mut Vec<f32>) {
            match shape {
                Shape::Text(t)
                    if t.galley.job.text.starts_with("QuickTrack ")
                        && t.pos.y >= min_y
                        && t.pos.y < max_y =>
                {
                    ys.push(t.pos.y);
                }
                Shape::Vec(v) => {
                    for s in v {
                        collect_title_ys(s, min_y, max_y, ys);
                    }
                }
                _ => {}
            }
        }
        for cs in &full.shapes {
            collect_title_ys(&cs.shape, y_quick_hdr, y_singles_hdr, &mut title_ys);
        }
        assert!(title_ys.len() >= 4, "expected visible horizontal cards, got {}", title_ys.len());
        let min_y = title_ys.iter().copied().fold(f32::INFINITY, f32::min);
        let max_y = title_ys.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        assert!(
            (max_y - min_y).abs() < 2.0,
            "Home Quick Picks wrapped to multiple rows: min_y={min_y}, max_y={max_y}"
        );
    }

    #[test]
    fn home_shelf_cards_fixed_width_stacked_two_line_no_overlap() {
        let mut h = TestShellHarness::new(M3eDestination::Home);
        let titles = ["Trap", "Alternative Hip Hop", "Pop", "R&B"];
        h.home_feed.quick_picks = titles
            .iter()
            .enumerate()
            .map(|(i, title)| {
                let mut t = sample_track(500 + i as u64, title);
                t.artist = format!("ArtistSlot{i}");
                t
            })
            .collect();

        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));
        let _ = h.step(&ctx, screen, 0.016, Vec::new(), false);
        let (full, _) = h.step(&ctx, screen, 1.5, Vec::new(), false);

        fn find_rect(shape: &Shape, needle: &str) -> Option<Rect> {
            match shape {
                Shape::Text(ts) if ts.galley.job.text == needle => {
                    Some(Rect::from_min_size(ts.pos, ts.galley.size()))
                }
                Shape::Vec(v) => v.iter().find_map(|c| find_rect(c, needle)),
                _ => None,
            }
        }
        let mut title_rects = Vec::new();
        for (i, title) in titles.iter().enumerate() {
            let sub = format!("ArtistSlot{i}");
            let tr = full
                .shapes
                .iter()
                .find_map(|cs| find_rect(&cs.shape, title))
                .unwrap_or_else(|| panic!("missing card title {title}"));
            let sr = full
                .shapes
                .iter()
                .find_map(|cs| find_rect(&cs.shape, &sub))
                .unwrap_or_else(|| panic!("missing card subtitle {sub}"));
            assert!(
                tr.bottom() <= sr.top() + 2.0,
                "card {title} must stack title above subtitle vertically: title={tr:?}, sub={sr:?}"
            );
            title_rects.push(tr);
        }
        for pair in title_rects.windows(2) {
            assert!(
                pair[0].right() < pair[1].left(),
                "adjacent shelf card titles overlapped or were not side-by-side: {:?} vs {:?}",
                pair[0],
                pair[1]
            );
        }
    }

    #[test]
    fn focus_view_closes_global_queue_and_never_renders_duplicate_drawer() {
        let mut h = TestShellHarness::new(M3eDestination::Home);
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));

        h.shell.toggle_queue_drawer();
        let _ = h.step(&ctx, screen, 0.016, Vec::new(), false);
        assert!(h.shell.is_queue_open());
        assert!(h.shell.last_queue_drawer_rect().is_some());

        h.shell.toggle_focus();
        let mut t = 0.032;
        let mut full = egui::FullOutput::default();
        for _ in 0..160 {
            t += 0.016;
            full = h.step(&ctx, screen, t, Vec::new(), false).0;
            if !h.shell.needs_repaint() {
                break;
            }
        }
        assert!(h.shell.is_queue_open(), "R2: Focus must preserve queue_drawer_open");
        assert!(
            h.shell.last_queue_drawer_rect().is_none(),
            "R2: Queue drawer must be occlusion-culled once Focus covers viewport"
        );
        assert!(h.shell.focus_up_next_open());
        let text = collect_rendered_text(&full.shapes);
        assert!(text.contains("Tự động phát bài tương tự"));

        h.shell.toggle_queue_in_context(false);
        let _ = h.step(&ctx, screen, t + 0.016, Vec::new(), false);
        assert!(!h.shell.focus_up_next_open());
        assert!(
            !h.shell.is_queue_open(),
            "UI-2c.2c.2: toggling Queue in Focus must stay 1:1 synced with queue_drawer_open"
        );
        assert!(
            h.shell.queue_drawer_spring.value <= 0.001,
            "UI-2c.2c.2: queue_drawer_spring must snap to 0.0 while Focus is opaque"
        );
        assert!(h.shell.last_queue_drawer_rect().is_none());
    }

    #[test]
    fn non_modal_queue_sheet_allows_main_canvas_interaction_and_drag_drop() {
        let mut h = TestShellHarness::new(M3eDestination::Home);
        h.home_feed.quick_picks = vec![sample_track(901, "MainCanvasTrack")];
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));

        h.shell.toggle_queue_drawer();
        let mut t = 0.0;
        let mut full = Default::default();
        for _ in 0..80 {
            t += 0.016;
            full = h.step(&ctx, screen, t, Vec::new(), false).0;
        }
        let drawer_rect = h
            .shell
            .last_queue_drawer_rect()
            .expect("docked queue sheet rect must exist");
        assert!(drawer_rect.left() > 800.0 && drawer_rect.left() < 1000.0);

        // Find Quick Picks card title on the left CentralPanel and click it while Queue Sheet is open.
        fn find_rect(shape: &Shape, needle: &str) -> Option<Rect> {
            match shape {
                Shape::Text(ts) if ts.galley.job.text == needle => {
                    Some(Rect::from_min_size(ts.pos, ts.galley.size()))
                }
                Shape::Vec(v) => v.iter().find_map(|c| find_rect(c, needle)),
                _ => None,
            }
        }
        let card_pos = full
            .shapes
            .iter()
            .find_map(|cs| find_rect(&cs.shape, "MainCanvasTrack"))
            .expect("MainCanvasTrack must be rendered")
            .center();
        assert!(card_pos.x < drawer_rect.left());

        let mut played_main = false;
        for pressed in [true, false] {
            t += 0.016;
            let (_, fout) = h.step(
                &ctx,
                screen,
                t,
                vec![
                    egui::Event::PointerMoved(card_pos),
                    egui::Event::PointerButton {
                        pos: card_pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                false,
            );
            played_main |= fout.view_actions.set_queue_and_play.is_some();
        }
        assert!(
            played_main,
            "main canvas card click must work while non-modal Queue Sheet is open"
        );

        // Dragging a track from Home Quick Picks onto the docked Queue Sheet drops it into `insert_queue_at`.
        t += 0.016;
        let _ = h.step(
            &ctx,
            screen,
            t,
            vec![
                egui::Event::PointerMoved(card_pos),
                egui::Event::PointerButton {
                    pos: card_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            false,
        );
        let drag_start = pos2(card_pos.x, card_pos.y + 24.0);
        for step_pos in [drag_start, pos2(drawer_rect.center().x, drag_start.y)] {
            t += 0.016;
            let _ = h.step(
                &ctx,
                screen,
                t,
                vec![egui::Event::PointerMoved(step_pos)],
                false,
            );
        }
        assert!(
            h.row_drag.is_some(),
            "dragging card vertically beyond threshold must start row_drag"
        );
        let drop_pos = drawer_rect.center();
        let (_, drop_out) = h.step(
            &ctx,
            screen,
            t + 0.016,
            vec![
                egui::Event::PointerMoved(drop_pos),
                egui::Event::PointerButton {
                    pos: drop_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            false,
        );
        assert!(
            drop_out.view_actions.insert_queue_at.is_some(),
            "dropping track onto Queue Sheet must emit insert_queue_at"
        );
    }

    #[test]
    fn mini_dock_click_background_opens_focus_and_account_popover_emits_actions() {
        let mut h = TestShellHarness::new(M3eDestination::Home);
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));

        let _ = h.step(&ctx, screen, 0.016, Vec::new(), false);
        let dock_rect = h
            .shell
            .last_mini_dock_rect()
            .expect("mini_dock rect must be recorded");
        // Click left info region of mini-dock (artwork thumb / title area) -> opens Focus View.
        let _ = h.click(&ctx, screen, pos2(dock_rect.left() + 140.0, dock_rect.center().y), 0.03);
        assert!(
            h.shell.is_focus_open(),
            "clicking mini-dock info/background must open Focus View"
        );

        h.shell.close_focus();
        let _ = h.step(&ctx, screen, 0.08, Vec::new(), false);
        let acct_rect = h
            .shell
            .last_account_btn_rect()
            .expect("top-bar account button rect must be recorded");
        let _ = h.click(&ctx, screen, acct_rect.center(), 0.10);
        assert!(
            h.account.popover_open,
            "clicking top-bar account avatar button must open account popover"
        );

        let (pop_frame, _) = h.step(&ctx, screen, 0.14, Vec::new(), false);
        let popover_text = collect_rendered_text(&pop_frame.shapes);
        assert!(!popover_text.contains("Full Settings"));
        assert!(!popover_text.contains("Cài đặt đầy đủ"));
        fn find_rect(shape: &Shape, needle: &str) -> Option<Rect> {
            match shape {
                Shape::Text(ts) if ts.galley.job.text == needle => {
                    Some(Rect::from_min_size(ts.pos, ts.galley.size()))
                }
                Shape::Vec(v) => v.iter().find_map(|c| find_rect(c, needle)),
                _ => None,
            }
        }
        let signin_pos = pop_frame
            .shapes
            .iter()
            .find_map(|cs| find_rect(&cs.shape, "Đăng nhập SoundCloud"))
            .expect("signed-out account popover must show SoundCloud sign-in button")
            .center();

        let mut started_signin = false;
        for (i, pressed) in [true, false].into_iter().enumerate() {
            let (_, fout) = h.step(
                &ctx,
                screen,
                0.16 + i as f64 * 0.016,
                vec![
                    egui::Event::PointerMoved(signin_pos),
                    egui::Event::PointerButton {
                        pos: signin_pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                false,
            );
            started_signin |= fout.view_actions.start_signin_webview;
        }
        assert!(
            started_signin,
            "clicking SoundCloud Sign In button in M3E account popover must emit start_signin_webview"
        );
    }

    #[test]
    fn shared_player_bar_is_identical_across_normal_and_focus_and_toggles_two_way_without_intercept()
    {
        let mut h = TestShellHarness::new(M3eDestination::Home);
        h.state.active_track = Some(sample_track(42, "Shared Bar Song"));
        h.state.duration_ms = 200_000;
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));

        let (norm_out, _) = h.step(&ctx, screen, 0.016, Vec::new(), false);
        let norm_rect = h
            .shell
            .last_mini_dock_rect()
            .expect("shared bar must render in Normal mode");
        assert!((norm_rect.height() - EXPRESSIVE_PLAYBAR_H).abs() < 1.0);
        let norm_txt = collect_rendered_text(&norm_out.shapes);
        assert!(!norm_txt.contains("Mở Đĩa Morph"));
        assert!(!norm_txt.contains("AutoDJ"));

        // Click title/artwork area in Normal mode -> toggles Focus View OPEN.
        let toggle_pos = pos2(norm_rect.left() + 140.0, norm_rect.center().y - 3.0);
        let _ = h.click(&ctx, screen, toggle_pos, 0.04);
        assert!(h.shell.is_focus_open());

        let (focus_out, _) = h.step(&ctx, screen, 0.08, Vec::new(), false);
        let focus_rect = h
            .shell
            .last_mini_dock_rect()
            .expect("shared bar must render in Focus View");
        assert_eq!(focus_rect, norm_rect);
        let focus_txt = collect_rendered_text(&focus_out.shapes);
        assert!(!focus_txt.contains("Mở Đĩa Morph"));
        assert!(!focus_txt.contains("AutoDJ"));

        // Clicking center Play/Pause button must NOT toggle Focus View closed.
        fn find_play_btn_pos(shapes: &[egui::epaint::ClippedShape], bounds: Rect) -> Option<Pos2> {
            fn collect(shape: &Shape, bounds: Rect, out: &mut Vec<Rect>) {
                match shape {
                    Shape::Rect(rs)
                        if bounds.contains(rs.rect.center())
                            && (rs.rect.width() - 44.0).abs() < 4.0
                            && (rs.rect.height() - 44.0).abs() < 4.0 =>
                    {
                        out.push(rs.rect);
                    }
                    Shape::Vec(v) => {
                        for s in v {
                            collect(s, bounds, out);
                        }
                    }
                    _ => {}
                }
            }
            let mut btns = Vec::new();
            for cs in shapes {
                collect(&cs.shape, bounds, &mut btns);
            }
            btns.into_iter().next().map(|r| r.center())
        }
        let play_pos = find_play_btn_pos(&focus_out.shapes, focus_rect)
            .unwrap_or_else(|| pos2(focus_rect.center().x + 9.0, focus_rect.top() + 30.0));
        let mut paused_clicked = false;
        for (i, pressed) in [true, false].into_iter().enumerate() {
            let (_, fout) = h.step(
                &ctx,
                screen,
                0.10 + i as f64 * 0.016,
                vec![
                    egui::Event::PointerMoved(play_pos),
                    egui::Event::PointerButton {
                        pos: play_pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                false,
            );
            paused_clicked |= fout.player_actions.toggle_pause;
        }
        assert!(paused_clicked, "center Play/Pause must remain interactive");
        assert!(
            h.shell.is_focus_open(),
            "clicking Play/Pause must not toggle Focus View closed"
        );

        // Clicking title/info area while in Focus View -> toggles Focus View CLOSED (2-way toggle).
        let _ = h.click(&ctx, screen, toggle_pos, 0.16);
        assert!(
            !h.shell.is_focus_open(),
            "clicking shared bar info/background in Focus View must toggle Focus View closed"
        );
    }

    #[test]
    fn all_shell_springs_settle_to_zero_idle_repaint() {
        let mut h = TestShellHarness::new(M3eDestination::Bento);
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));
        let mut t = 0.016;
        let _ = h.step(&ctx, screen, t, Vec::new(), false);

        let settle = |h: &mut TestShellHarness, t: &mut f64| -> bool {
            for _ in 0..140 {
                *t += 0.016;
                let _ = h.step(&ctx, screen, *t, Vec::new(), false);
                if !h.shell.needs_repaint() {
                    return true;
                }
            }
            false
        };

        // 1) Nav indicator across tabs
        for dest in [
            M3eDestination::Home,
            M3eDestination::Explore,
            M3eDestination::Search,
            M3eDestination::Library,
        ] {
            h.shell.destination = dest;
            assert!(settle(&mut h, &mut t), "nav_indicator did not settle for {dest:?}");
        }

        // 2) Queue drawer open & close
        h.shell.toggle_queue_drawer();
        assert!(settle(&mut h, &mut t), "queue_drawer open did not settle");
        h.shell.toggle_queue_drawer();
        assert!(settle(&mut h, &mut t), "queue_drawer close did not settle");

        // 3) Settings drawer open & close
        h.shell.toggle_settings();
        assert!(settle(&mut h, &mut t), "settings_drawer open did not settle");
        h.shell.toggle_settings();
        assert!(settle(&mut h, &mut t), "settings_drawer close did not settle");

        // 4) Focus View open & close
        h.shell.toggle_focus();
        assert!(settle(&mut h, &mut t), "focus_spring open did not settle");
        h.shell.toggle_focus();
        assert!(settle(&mut h, &mut t), "focus_spring close did not settle");
    }

    #[test]
    fn queue_timestamps_keep_clear_of_the_floating_scrollbar() {
        let mut h = TestShellHarness::new(M3eDestination::Home);
        let mut tracks = Vec::new();
        for i in 0..16 {
            let mut tr = sample_track(700 + i, &format!("Long Track {i}"));
            tr.duration_ms = 3_119_000; // 51:59
            tracks.push(tr);
        }
        h.state.active_track = Some(tracks[0].clone());
        h.state.queue = tracks.into();
        h.state.queue_index = Some(0);

        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));
        let mut t = 0.0;

        fn collect_text_rects(shapes: &[egui::epaint::ClippedShape], needle: &str) -> Vec<Rect> {
            fn walk(shape: &Shape, needle: &str, out: &mut Vec<Rect>) {
                match shape {
                    Shape::Text(ts) if ts.galley.job.text == needle => {
                        out.push(Rect::from_min_size(ts.pos, ts.galley.size()));
                    }
                    Shape::Vec(v) => {
                        for s in v {
                            walk(s, needle, out);
                        }
                    }
                    _ => {}
                }
            }
            let mut out = Vec::new();
            for cs in shapes {
                walk(&cs.shape, needle, &mut out);
            }
            out
        }

        // 1) Global Queue Sheet right gutter
        h.shell.toggle_queue_drawer();
        let mut full = Default::default();
        for _ in 0..80 {
            t += 0.016;
            full = h.step(&ctx, screen, t, Vec::new(), false).0;
        }
        let drawer_rect = h
            .shell
            .last_queue_drawer_rect()
            .expect("queue drawer rect must exist");
        let dur_rects = collect_text_rects(&full.shapes, "51:59");
        assert!(!dur_rects.is_empty());
        for dr in dur_rects {
            // The sheet body has 14 points of edge padding and the timestamp has 16.
            assert!(
                dr.right() <= drawer_rect.right() - 14.0 - 16.0 + 1.0,
                "Queue Sheet timestamp overlapped scrollbar gutter: dr={dr:?}, drawer={drawer_rect:?}"
            );
        }

        // 2) Focus View Up Next right gutter
        h.shell.toggle_focus();
        for _ in 0..80 {
            t += 0.016;
            full = h.step(&ctx, screen, t, Vec::new(), false).0;
        }
        let dur_rects_focus = collect_text_rects(&full.shapes, "51:59");
        assert!(!dur_rects_focus.is_empty());
        // Focus right card inner right is screen.right() - 28.0 (stage margin) - 14.0 (card padding).
        let focus_body_right = screen.right() - 28.0 - 14.0;
        for dr in dur_rects_focus {
            assert!(
                dr.right() <= focus_body_right - 16.0 + 1.0,
                "Focus Up Next timestamp overlapped scrollbar gutter: dr={dr:?}, body_right={focus_body_right}"
            );
        }
    }

    #[test]
    fn per_view_skeleton_loader_emits_four_distinct_layout_geometries() {
        assert_eq!(
            skeleton_kind_for(M3eDestination::Home, ChartKind::Top),
            M3eSkeletonKind::Home
        );
        assert_eq!(
            skeleton_kind_for(M3eDestination::Explore, ChartKind::Trending),
            M3eSkeletonKind::Explore
        );
        assert_eq!(
            skeleton_kind_for(M3eDestination::Explore, ChartKind::Top),
            M3eSkeletonKind::Charts
        );
        assert_eq!(
            skeleton_kind_for(M3eDestination::Library, ChartKind::Top),
            M3eSkeletonKind::Library
        );

        let palette = palette_for_preset(
            M3eColorPreset::Indigo,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 760.0));
        let card_r = CornerRadius::same(28);

        fn collect_rects(shapes: &[egui::epaint::ClippedShape]) -> Vec<[i32; 4]> {
            fn walk(shape: &Shape, out: &mut Vec<[i32; 4]>) {
                match shape {
                    Shape::Rect(rs) => out.push([
                        rs.rect.min.x.round() as i32,
                        rs.rect.min.y.round() as i32,
                        rs.rect.max.x.round() as i32,
                        rs.rect.max.y.round() as i32,
                    ]),
                    Shape::Vec(v) => {
                        for s in v {
                            walk(s, out);
                        }
                    }
                    _ => {}
                }
            }
            let mut out = Vec::new();
            for cs in shapes {
                walk(&cs.shape, &mut out);
            }
            out
        }

        let kinds = [
            M3eSkeletonKind::Home,
            M3eSkeletonKind::Explore,
            M3eSkeletonKind::Charts,
            M3eSkeletonKind::Library,
        ];
        let mut geometries: Vec<Vec<[i32; 4]>> = Vec::new();
        for kind in kinds {
            let ctx = egui::Context::default();
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(0.016),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        render_m3e_loading_skeleton(ui, kind, &palette, card_r);
                    });
                },
            );
            let rects = collect_rects(&out.shapes);
            assert!(rects.len() >= 4, "skeleton {kind:?} must emit multiple rects");
            geometries.push(rects);
        }

        // Unified 2-column skeleton: Explore (New & Hot) and Charts (Top Charts) match exactly,
        // while remaining distinct from Home and Library.
        assert_eq!(
            geometries[1], geometries[2],
            "Explore and Charts must share the exact same unified 2-column skeleton"
        );
        assert_ne!(geometries[0], geometries[1]);
        assert_ne!(geometries[0], geometries[3]);
        assert_ne!(geometries[1], geometries[3]);
    }

    #[test]
    fn top_charts_skeleton_matches_two_column_parity() {
        let palette = palette_for_preset(
            M3eColorPreset::Indigo,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 760.0));
        for kind in [M3eSkeletonKind::Charts, M3eSkeletonKind::Explore] {
            let ctx = egui::Context::default();
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(0.016),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        render_m3e_loading_skeleton(
                            ui,
                            kind,
                            &palette,
                            CornerRadius::same(28),
                        );
                    });
                },
            );
            let mut thumbs = Vec::new();
            let mut chips = Vec::new();
            let mut ranks = Vec::new();
            fn walk(
                shape: &Shape,
                thumbs: &mut Vec<Rect>,
                chips: &mut Vec<Rect>,
                ranks: &mut Vec<Rect>,
            ) {
                match shape {
                    Shape::Rect(rs) => {
                        if (rs.rect.width() - 42.0).abs() < 0.5 && (rs.rect.height() - 42.0).abs() < 0.5 {
                            thumbs.push(rs.rect);
                        } else if (rs.rect.width() - 48.0).abs() < 0.5 && (rs.rect.height() - 22.0).abs() < 0.5 {
                            chips.push(rs.rect);
                        } else if (rs.rect.width() - 22.0).abs() < 0.5 && (rs.rect.height() - 18.0).abs() < 0.5 {
                            ranks.push(rs.rect);
                        }
                    }
                    Shape::Vec(v) => v.iter().for_each(|s| walk(s, thumbs, chips, ranks)),
                    _ => {}
                }
            }
            for cs in &out.shapes {
                walk(&cs.shape, &mut thumbs, &mut chips, &mut ranks);
            }
            assert_eq!(thumbs.len(), 10, "{kind:?} skeleton must emit 5x2=10 artwork placeholders");
            assert_eq!(chips.len(), 10, "{kind:?} skeleton must emit 10 duration chips");
            assert_eq!(ranks.len(), 0, "{kind:?} skeleton must omit rank-number placeholders");
            assert!(
                thumbs.iter().any(|r| r.left() < screen.center().x)
                    && thumbs.iter().any(|r| r.left() > screen.center().x),
                "{kind:?} skeleton must render across both left and right columns"
            );
        }
    }

    #[test]
    fn vibe_tab_label_renders_in_vi_and_en_top_nav_pill() {
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));

        for lang in [AppLanguage::Vi, AppLanguage::En] {
            let mut h = TestShellHarness::new(M3eDestination::Bento);
            h.classic.appearance.language = lang;
            let (full, _) = h.step(&ctx, screen, 0.016, Vec::new(), false);
            let nav_rect = h.shell.last_nav_pill_rect();
            let mut found_vibe = false;
            fn walk_in_rect(shape: &Shape, bounds: Rect, needle: &str) -> bool {
                match shape {
                    Shape::Text(ts) if ts.galley.job.text == needle => {
                        bounds.contains(ts.pos + ts.galley.size() * 0.5)
                    }
                    Shape::Vec(v) => v.iter().any(|c| walk_in_rect(c, bounds, needle)),
                    _ => false,
                }
            }
            for cs in &full.shapes {
                if walk_in_rect(&cs.shape, nav_rect, "Vibe") {
                    found_vibe = true;
                    break;
                }
            }
            assert!(found_vibe, "Vibe tab label must render inside Top Nav Pill for {lang:?}");
        }
    }

    #[test]
    fn topbar_search_stays_on_the_current_page_until_enter_or_a_suggestion_click() {
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));
        let mut h = TestShellHarness::new(M3eDestination::Explore);
        let key = |key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        h.classic.search_bar.focus_requested = true;
        let _ = h.step(&ctx, screen, 0.016, Vec::new(), false);
        let _ = h.step(
            &ctx,
            screen,
            0.021,
            vec![
                egui::Event::Ime(egui::ImeEvent::Enabled),
                egui::Event::Ime(egui::ImeEvent::Preedit("nhac".into())),
            ],
            false,
        );
        let (_, commit) = h.step(
            &ctx,
            screen,
            0.027,
            vec![
                key(egui::Key::Enter),
                egui::Event::Ime(egui::ImeEvent::Commit("nhạc".into())),
            ],
            false,
        );
        assert!(commit.submit_search_query.is_none());
        let (_, out) = h.step(
            &ctx,
            screen,
            0.032,
            vec![
                key(egui::Key::Space),
                egui::Event::Text(" ".into()),
                egui::Event::Text("đêm".into()),
            ],
            false,
        );
        assert_eq!(h.classic.search_bar.query_input, "nhạc đêm");
        assert_eq!(
            h.classic.search_bar.pending_suggest_query.as_deref(),
            Some("nhạc đêm")
        );
        assert_eq!(h.shell.destination, M3eDestination::Explore);
        assert!(out.nav_switched.is_none() && out.submit_search_query.is_none());
        let (_, out) = h.step(&ctx, screen, 0.40, Vec::new(), false);
        assert!(out.nav_switched.is_none() && out.submit_search_query.is_none());

        h.classic.search_bar.suggestions = vec!["nhạc đêm jazz".into(), "nhạc đêm chill".into()];
        h.classic.search_bar.suggestions_open = true;
        let _ = h.step(&ctx, screen, 0.42, vec![key(egui::Key::ArrowUp)], false);
        assert_eq!(h.classic.search_bar.suggestion_selected, Some(1));
        let (_, out) = h.step(&ctx, screen, 0.44, vec![key(egui::Key::Enter)], false);
        assert_eq!(out.submit_search_query.as_deref(), Some("nhạc đêm chill"));
        assert_eq!(h.shell.destination, M3eDestination::Search);
        assert!(h.shell.search_pill_had_focus_last_frame());
        assert!(!h.classic.search_bar.focus_requested);

        h.shell.destination = M3eDestination::Explore;
        h.classic.search_bar.suggestions = vec!["night jazz".into()];
        h.classic.search_bar.suggestions_open = true;
        let _ = h.step(&ctx, screen, 0.46, Vec::new(), false);
        let _ = h.step(&ctx, screen, 0.48, Vec::new(), false);
        let pill = h.shell.last_search_pill_rect();
        let suggestion = pos2(pill.center().x, pill.bottom() + 26.0);
        for (index, pressed) in [true, false].into_iter().enumerate() {
            let (_, out) = h.step(
                &ctx,
                screen,
                0.50 + index as f64 * 0.02,
                vec![
                    egui::Event::PointerMoved(suggestion),
                    egui::Event::PointerButton {
                        pos: suggestion,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                false,
            );
            if !pressed {
                assert_eq!(out.submit_search_query.as_deref(), Some("night jazz"));
                assert_eq!(h.shell.destination, M3eDestination::Search);
            }
        }
    }

    #[test]
    fn compact_search_accepts_ctrl_k_focus_and_escape_dismisses_suggestions() {
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(720.0, 650.0));
        let mut h = TestShellHarness::new(M3eDestination::Home);
        let _ = h.step(&ctx, screen, 0.016, Vec::new(), false);
        h.classic.search_bar.focus_requested = true;
        let _ = h.step(&ctx, screen, 0.032, Vec::new(), false);
        let _ = h.step(
            &ctx,
            screen,
            0.048,
            vec![egui::Event::Text("lofi".into())],
            false,
        );
        assert_eq!(h.classic.search_bar.query_input, "lofi");
        assert!(h.shell.last_search_pill_rect().top() > TOP_BAR_H);
        h.classic.search_bar.suggestions = vec!["lofi jazz".into()];
        h.classic.search_bar.suggestions_open = true;
        let _ = h.step(&ctx, screen, 0.064, Vec::new(), false);
        let (_, out) = h.step(
            &ctx,
            screen,
            0.080,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            false,
        );
        assert!(!h.classic.search_bar.suggestions_open);
        assert!(!h.shell.search_pill_had_focus_last_frame());
        assert_eq!(h.shell.destination, M3eDestination::Home);
        assert!(out.submit_search_query.is_none());
    }

    #[test]
    fn topbar_search_padding_and_icon_focus_the_editor() {
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1920.0, 800.0));
        let mut h = TestShellHarness::new(M3eDestination::Home);
        let _ = h.step(&ctx, screen, 0.016, Vec::new(), false);
        let _ = h.step(&ctx, screen, 0.032, Vec::new(), false);
        let inner = h.shell.last_search_pill_rect().shrink(TOP_PILL_INSET);
        let edit_id = Id::new(M3E_GLOBAL_SEARCH_EDIT_ID);
        for (index, pos) in [
            pos2(inner.center().x, inner.top() + 1.0),
            pos2(inner.center().x, inner.bottom() - 1.0),
            pos2(inner.left() + 20.0, inner.center().y),
        ].into_iter().enumerate() {
            ctx.memory_mut(|m| m.surrender_focus(edit_id));
            h.click(&ctx, screen, pos, 0.05 + index as f64 * 0.1);
            assert!(
                ctx.memory(|m| m.has_focus(edit_id)),
                "search did not focus at {pos:?}, pill response: {:?}",
                ctx.read_response(edit_id.with("pill"))
            );
        }
    }

    #[test]
    fn topbar_search_clear_button_fits_at_minimum_width() {
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let palette = generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let bounds = Rect::from_min_size(pos2(24.0, 16.0), vec2(SEARCH_PILL_MIN_WIDTH, 42.0));
        let edit_id = Id::new("test_search_pill_bounds");
        let mut search = SearchBarState {
            query_input: "a long query to clear".into(),
            ..Default::default()
        };
        let mut pill = Rect::NOTHING;
        let mut step = |events| {
            let _ = ctx.run(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| {
                    let mut ui = egui::Ui::new(
                        ctx.clone(),
                        Id::new("test_search_layout"),
                        UiBuilder::new()
                            .max_rect(bounds)
                            .layout(Layout::top_down(Align::LEFT)),
                    );
                    ui.set_clip_rect(bounds);
                    (pill, _) = render_search_pill(
                        &mut ui,
                        bounds,
                        &palette,
                        AppLanguage::En,
                        [palette.surface_container, palette.surface_container_high],
                        &mut search,
                        edit_id,
                    );
                    assert_eq!(pill, bounds);
                },
            );
        };
        step(Vec::new());
        let clear = pos2(bounds.right() - TOP_PILL_INSET - 20.0, bounds.center().y);
        for pressed in [true, false] {
            step(vec![
                egui::Event::PointerMoved(clear),
                egui::Event::PointerButton {
                    pos: clear,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
        }
        assert!(search.query_input.is_empty());
    }

    #[test]
    fn account_popover_stops_requesting_repaint_after_open_and_close() {
        let mut shell = M3eShellState::default();
        let dt = 1.0 / 144.0;
        assert!(!shell.step_account_popover(false, dt));

        for open in [true, false] {
            assert!(shell.step_account_popover(open, dt));
            assert!((0.0..1.0).contains(&shell.account_popover_spring.value));
            for _ in 0..144 {
                if !shell.step_account_popover(open, dt) {
                    break;
                }
            }
            assert!(shell.account_popover_spring.is_settled());
            assert_eq!(shell.account_popover_spring.value, f32::from(open));
            assert!(!shell.step_account_popover(open, dt));
        }
    }

    #[test]
    fn floating_pill_transport_and_seek_stack_has_equal_vertical_margins() {
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));
        let style = M3ePlayerBarStyle::FloatingPill;
        let bar = compute_floating_playbar_rect(screen, style);
        let (transport, seek) = playbar_center_rows(bar, bar, style);
        assert_eq!(bar.height(), 80.0);
        assert_eq!(transport.top() - bar.top(), 5.0);
        assert_eq!(bar.bottom() - seek.bottom(), 5.0);
        assert_eq!(seek.top() - transport.bottom(), 4.0);
    }

    #[test]
    fn sculpted_wave_compact_transport_and_seek_are_inside_the_envelope() {
        let style = M3ePlayerBarStyle::SculptedWave;
        for width in [600.0, 760.0, 960.0, 1120.0, 1440.0] {
            let screen = Rect::from_min_size(Pos2::ZERO, vec2(width, 800.0));
            let bar = compute_floating_playbar_rect(screen, style);
            let (_, center, _) = playbar_wings(bar, 22.0, 144.0, 0.0);
            let (transport, seek) = playbar_center_rows(bar, center, style);
            assert_eq!(transport.height(), 40.0);
            assert_eq!(seek.top() - transport.bottom(), 2.0);
            assert_eq!(seek.height(), 18.0);
            assert_eq!(bar.center().y - transport.top(), 30.0);
            assert_eq!(seek.bottom() - bar.center().y, 30.0);
            for x in 0..=center.width().ceil() as u32 {
                let local_x = center.left() - bar.left() + (x as f32).min(center.width());
                let (top, bottom) = shapes::sculpted_wave_bounds_at(bar.width(), bar.height(), local_x);
                assert!(transport.top() > bar.top() + top);
                assert!(seek.bottom() < bar.top() + bottom);
            }
        }
    }

    #[test]
    fn top_nav_and_search_pills_are_opaque_and_concentric() {
        let mut h = TestShellHarness::new(M3eDestination::Home);
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));

        let (frame, _) = h.step(&ctx, screen, 0.016, Vec::new(), false);
        let nav = h.shell.last_nav_pill_rect();
        let search = h.shell.last_search_pill_rect();
        let right = h.shell.last_right_island_rect();
        assert_eq!(search.left() - nav.right(), 10.0);
        assert!(right.left() - search.right() >= 10.0);

        let indicator = h.shell.last_nav_indicator_rect().unwrap();
        assert!(nav.shrink(4.0).contains_rect(indicator));
        assert_eq!(indicator.height(), 34.0);
        assert_eq!(indicator.center().y, nav.center().y);

        for (rect, radius, height) in [
            (nav, 21, 42.0),
            (search, 21, 42.0),
            (search.shrink(4.0), 17, 34.0),
        ] {
            assert_eq!(rect.height(), height);
            assert!(frame.shapes.iter().any(|shape| matches!(
                &shape.shape, Shape::Rect(rs) if rs.rect == rect
                    && rs.corner_radius == CornerRadius::same(radius) && rs.fill.is_opaque()
            )), "missing opaque pill at {rect:?}");
        }
    }

    #[test]
    fn top_bar_islands_never_overlap_across_widths_and_drag_starts_at_top_edge() {
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);

        for width in [860.0_f32, 1280.0, 1920.0] {
            for lang in [AppLanguage::Vi, AppLanguage::En] {
                let mut h = TestShellHarness::new(M3eDestination::Home);
                h.classic.appearance.language = lang;
                let screen = Rect::from_min_size(Pos2::ZERO, vec2(width, 800.0));
                let _ = h.step(&ctx, screen, 0.016, Vec::new(), false);
                let _ = h.step(&ctx, screen, 0.032, Vec::new(), false);

                let drag_rect = h.shell.last_top_drag_rect();
                assert_eq!(drag_rect.top(), 0.0);
                assert!((drag_rect.height() - TOP_BAR_H).abs() < 0.5);

                let nav = h.shell.last_nav_pill_rect();
                let search = h.shell.last_search_pill_rect();
                let right = h.shell.last_right_island_rect();
                assert!(nav.is_positive() && right.is_positive());
                assert!(
                    nav.right() < right.left(),
                    "nav ({nav:?}) overlapped right island ({right:?}) at w={width} {lang:?}"
                );
                if search.is_positive() {
                    assert!(
                        nav.right() < search.left() && search.right() < right.left(),
                        "search ({search:?}) overlapped nav ({nav:?}) or right ({right:?}) at w={width} {lang:?}"
                    );
                }
            }
        }

        // Dragging inside the former dead top margin (y = 6.0 unmaximized, and y = 2.0 when maximized)
        // inside 0..TOP_BAR_H must trigger start_drag.
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));
        for (y, maximized) in [(6.0_f32, false), (2.0_f32, true)] {
            let drag_ctx = egui::Context::default();
            crate::ui::fonts::configure_vietnamese_fonts(&drag_ctx);
            let mut h = TestShellHarness::new(M3eDestination::Home);
            let _ = h.step(&drag_ctx, screen, 0.008, Vec::new(), maximized);
            let _ = h.step(&drag_ctx, screen, 0.016, Vec::new(), maximized);
            let start = pos2(220.0, y);
            let (_, press_out) = h.step(
                &drag_ctx,
                screen,
                0.032,
                vec![
                    egui::Event::PointerMoved(start),
                    egui::Event::PointerButton {
                        pos: start,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                maximized,
            );
            let (_, move_out) = h.step(
                &drag_ctx,
                screen,
                0.048,
                vec![egui::Event::PointerMoved(pos2(238.0, y))],
                maximized,
            );
            assert!(
                press_out.win_actions.start_drag || move_out.win_actions.start_drag,
                "dragging at y={y} (maximized={maximized}) inside top bar {:?} must emit win_actions.start_drag, got press={:?} move={:?}, layer={:?}, pass={}",
                h.shell.last_top_drag_rect(),
                press_out.win_actions,
                move_out.win_actions,
                drag_ctx.layer_id_at(start),
                drag_ctx.cumulative_pass_nr(),
            );
        }
    }

    #[test]
    fn focus_view_three_dot_button_opens_track_context_menu() {
        let mut h = TestShellHarness::new(M3eDestination::Home);
        let trk = sample_track(99, "Focus ThreeDot Song");
        h.state.active_track = Some(trk.clone());
        h.state.queue = vec![trk].into();
        h.state.queue_index = Some(0);

        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));

        h.shell.toggle_focus();
        let mut t = 0.0;
        let mut settled = Default::default();
        for _ in 0..45 {
            t += 0.016;
            settled = h.step(&ctx, screen, t, Vec::new(), false).0;
        }

        // R1: `⋯` track menu button lives on the shared bottom player bar right next to the Like heart.
        let dock_rect = h.shell.last_mini_dock_rect().expect("bottom player bar in Focus");
        fn find_left_like_40(shape: &Shape, dock: Rect) -> Option<Rect> {
            match shape {
                Shape::Rect(rs)
                    if dock.contains(rs.rect.center())
                        && rs.rect.center().x < dock.left() + 360.0
                        && (rs.rect.width() - 40.0).abs() < 0.5
                        && (rs.rect.height() - 40.0).abs() < 0.5 =>
                {
                    Some(rs.rect)
                }
                Shape::Vec(v) => v.iter().find_map(|s| find_left_like_40(s, dock)),
                _ => None,
            }
        }
        let like_rect = settled
            .shapes
            .iter()
            .find_map(|cs| find_left_like_40(&cs.shape, dock_rect))
            .expect("Like 40x40 button in bottom player bar left zone");
        let more_pos = pos2(
            like_rect.right() + controls::CONNECTED_ACTION_GAP + 20.0,
            dock_rect.center().y,
        );
        let _ = h.click(&ctx, screen, more_pos, t + 0.02);
        let (menu_frame, _) = h.step(&ctx, screen, t + 0.08, Vec::new(), false);
        let text = collect_rendered_text(&menu_frame.shapes);
        assert!(
            text.contains("Phát tiếp theo") && text.contains("Sao chép liên kết"),
            "Bottom player bar ⋯ button must open track context menu in Focus, got:\n{text}"
        );
        assert!(
            h.shell.is_focus_open(),
            "Clicking bottom player bar ⋯ must not toggle Focus closed"
        );
    }

    #[test]
    fn queue_drawer_animates_smoothly_and_settles_with_aligned_timestamps_hover_remove_and_inline_autoplay()
    {
        let mut h = TestShellHarness::new(M3eDestination::Home);
        let tracks: Vec<Track> = (0..4)
            .map(|i| sample_track(700 + i, &format!("DrawerTrack {i}")))
            .collect();
        h.state.active_track = Some(tracks[0].clone());
        h.state.queue = tracks.into();
        h.state.queue_index = Some(0);

        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));
        let target_w = crate::ui::classic::queue::clamp_queue_drawer_width(
            h.classic.appearance.queue_drawer_width,
            screen.width(),
        );

        // 1) Open ramps smoothly strictly between 0 and drawer_w, then settles to 0% idle.
        h.shell.toggle_queue_drawer();
        let mut t = 0.016;
        let _ = h.step(&ctx, screen, t, Vec::new(), false);
        t += 0.016;
        let _ = h.step(&ctx, screen, t, Vec::new(), false);
        let mid_rect = h
            .shell
            .last_queue_drawer_rect()
            .expect("mid-animation drawer rect must exist");
        assert!(
            mid_rect.width() > 0.0 && mid_rect.width() < target_w - 1.0,
            "expected mid-open width in (0, {target_w}), got {}",
            mid_rect.width()
        );

        let mut settled_full = egui::FullOutput::default();
        for _ in 0..140 {
            t += 0.016;
            settled_full = h.step(&ctx, screen, t, Vec::new(), false).0;
            if !h.shell.needs_repaint() {
                break;
            }
        }
        assert!(
            !h.shell.needs_repaint(),
            "settled open queue drawer must report 0% idle repaint"
        );
        let drawer_rect = h
            .shell
            .last_queue_drawer_rect()
            .expect("settled queue drawer rect must exist");

        fn collect_text_rects(shapes: &[egui::epaint::ClippedShape], needle: &str) -> Vec<Rect> {
            fn walk(shape: &Shape, needle: &str, out: &mut Vec<Rect>) {
                match shape {
                    Shape::Text(ts) if ts.galley.job.text == needle => {
                        out.push(Rect::from_min_size(ts.pos, ts.galley.size()));
                    }
                    Shape::Vec(v) => {
                        for s in v {
                            walk(s, needle, out);
                        }
                    }
                    _ => {}
                }
            }
            let mut out = Vec::new();
            for cs in shapes {
                walk(&cs.shape, needle, &mut out);
            }
            out
        }

        // 2) Autoplay renders inline without a heavy outer pill card fill around its label.
        let auto_rect = collect_text_rects(&settled_full.shapes, "Tự động phát bài tương tự")
            .into_iter()
            .next()
            .expect("Autoplay label must render");
        fn has_pill_card_behind(
            shapes: &[egui::epaint::ClippedShape],
            target: Pos2,
            drawer: Rect,
        ) -> bool {
            fn walk(shape: &Shape, target: Pos2, drawer: Rect) -> bool {
                match shape {
                    Shape::Rect(rs)
                        if rs.rect.contains(target)
                            && rs.rect.height() >= 24.0
                            && rs.rect.height() <= 48.0
                            && rs.rect.width() > 140.0
                            && rs.rect.width() < drawer.width() + 2.0
                            && rs.fill != Color32::TRANSPARENT =>
                    {
                        true
                    }
                    Shape::Vec(v) => v.iter().any(|s| walk(s, target, drawer)),
                    _ => false,
                }
            }
            shapes
                .iter()
                .any(|cs| walk(&cs.shape, target, drawer))
        }
        assert!(
            !has_pill_card_behind(&settled_full.shapes, auto_rect.center(), drawer_rect),
            "Autoplay row must render inline without a heavy outer pill card fill"
        );

        let segmented: Vec<_> = settled_full
            .shapes
            .iter()
            .filter_map(|entry| match &entry.shape {
                Shape::Rect(row)
                    if row.rect.height() == QUEUE_ROW_H
                        && row.rect.width() > 140.0
                        && drawer_rect.contains_rect(row.rect) =>
                {
                    Some(row)
                }
                _ => None,
            })
            .collect();
        // Only the active row paints a fill; inactive rows are strictly transparent.
        assert_eq!(segmented.len(), 1);
        assert_eq!(segmented[0].corner_radius, queue_row_rounding(0, 4, true));
        assert!(segmented[0].fill.is_opaque());
        assert_eq!(segmented[0].stroke, Stroke::NONE);

        // 3) Non-hovered timestamps share exact right X across active and non-active rows.
        let durs: Vec<Rect> = collect_text_rects(&settled_full.shapes, "03:00")
            .into_iter()
            .filter(|r| drawer_rect.contains(r.center()))
            .collect();
        assert_eq!(durs.len(), 4);
        for pair in durs.windows(2) {
            assert!(
                (pair[0].right() - pair[1].right()).abs() < 0.5,
                "active & non-active timestamps must align to exact same right X: {:?} vs {:?}",
                pair[0],
                pair[1]
            );
        }

        // 4) Hovering row 1 hides its timestamp (3 left) and paints × only on hover.
        let row1_rect = collect_text_rects(&settled_full.shapes, "DrawerTrack 1")
            .into_iter()
            .next()
            .expect("DrawerTrack 1 must render");
        t += 0.016;
        let (hov_full, _) = h.step(
            &ctx,
            screen,
            t,
            vec![egui::Event::PointerMoved(row1_rect.center())],
            false,
        );
        let durs_hov: Vec<Rect> = collect_text_rects(&hov_full.shapes, "03:00")
            .into_iter()
            .filter(|r| drawer_rect.contains(r.center()))
            .collect();
        assert_eq!(durs_hov.len(), 3, "hovered non-active row must hide timestamp for ×");

        // 5) Close ramps smoothly down and settles to 0% idle.
        h.shell.toggle_queue_drawer();
        t += 0.032;
        let _ = h.step(&ctx, screen, t, Vec::new(), false);
        let mid_close = h
            .shell
            .last_queue_drawer_rect()
            .expect("mid-close drawer rect must exist");
        assert!(
            mid_close.width() > 0.0 && mid_close.width() < target_w - 1.0,
            "expected mid-close width in (0, {target_w}), got {}",
            mid_close.width()
        );
        for _ in 0..140 {
            t += 0.016;
            let _ = h.step(&ctx, screen, t, Vec::new(), false);
            if !h.shell.needs_repaint() {
                break;
            }
        }
        assert!(h.shell.last_queue_drawer_rect().is_none());
        assert!(!h.shell.needs_repaint());
    }

    #[test]
    fn spacious_track_rows_have_zero_vertical_overlap_when_active_and_hovered() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let palette = palette_for_preset(
            M3eColorPreset::Indigo,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let theme = crate::ui::classic::theme::BongTheme::from_preset(ThemePreset::default());
        let tracks: Vec<Track> = (0..4)
            .map(|i| sample_track(300 + i, &format!("SpaciousRow {i}")))
            .collect();
        let liked_ids = HashSet::new();
        let downloads = DownloadsUiState::default();
        let mut row_drag = None;
        let mut actions = ViewsActions::default();
        let mut open_url = None;

        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0));

        let warm = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.016),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    render_spacious_track_rows(
                        ui,
                        &tracks,
                        Some(tracks[0].id),
                        &palette,
                        AppLanguage::Vi,
                        true,
                        false,
                        &liked_ids,
                        &downloads,
                        &theme,
                        &mut artwork,
                        &mut row_drag,
                        &mut actions,
                        &mut open_url,
                        "test_spacious_overlap",
                        None,
                    );
                });
            },
        );

        fn find_title_rect(shapes: &[egui::epaint::ClippedShape], needle: &str) -> Option<Rect> {
            fn walk(shape: &Shape, needle: &str) -> Option<Rect> {
                match shape {
                    Shape::Text(ts) if ts.galley.job.text == needle => {
                        Some(Rect::from_min_size(ts.pos, ts.galley.size()))
                    }
                    Shape::Vec(v) => v.iter().find_map(|s| walk(s, needle)),
                    _ => None,
                }
            }
            shapes.iter().find_map(|cs| walk(&cs.shape, needle))
        }

        let r1_pos = find_title_rect(&warm.shapes, "SpaciousRow 1")
            .expect("row 1 must render")
            .center();
        let hovered = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.032),
                events: vec![egui::Event::PointerMoved(r1_pos)],
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    render_spacious_track_rows(
                        ui,
                        &tracks,
                        Some(tracks[0].id),
                        &palette,
                        AppLanguage::Vi,
                        true,
                        false,
                        &liked_ids,
                        &downloads,
                        &theme,
                        &mut artwork,
                        &mut row_drag,
                        &mut actions,
                        &mut open_url,
                        "test_spacious_overlap",
                        None,
                    );
                });
            },
        );

        let mut row_bgs: Vec<Rect> = Vec::new();
        fn collect_row_bgs(shape: &Shape, out: &mut Vec<Rect>) {
            match shape {
                Shape::Rect(rs)
                    if rs.rect.width() > 300.0
                        && (rs.rect.height() - 56.0).abs() < 1.0
                        && rs.fill != Color32::TRANSPARENT =>
                {
                    out.push(rs.rect);
                }
                Shape::Vec(v) => {
                    for s in v {
                        collect_row_bgs(s, out);
                    }
                }
                _ => {}
            }
        }
        for cs in &hovered.shapes {
            collect_row_bgs(&cs.shape, &mut row_bgs);
        }
        row_bgs.sort_by(|a, b| a.top().total_cmp(&b.top()));
        assert_eq!(row_bgs.len(), 2, "active row 0 and hovered row 1 must both paint bg");
        assert!(
            row_bgs[0].bottom() <= row_bgs[1].top() + 0.1,
            "active and hovered row rects overlapped: {:?} vs {:?}",
            row_bgs[0],
            row_bgs[1]
        );
    }

    #[test]
    fn home_shelf_priority_order_signed_in_places_more_of_what_you_like_then_recent_then_quick_picks()
    {
        let mut h = TestShellHarness::new(M3eDestination::Home);
        h.account.profile = Some(bong::models::AccountProfile {
            id: 1,
            username: "Tester".to_string(),
            full_name: None,
            permalink: "tester".to_string(),
            permalink_url: "https://soundcloud.com/tester".to_string(),
            avatar_url: None,
            followers_count: 10,
            followings_count: 5,
            track_count: 2,
            playlist_count: 1,
        });
        h.history = vec![bong::models::PlayHistoryEntry {
            id: 1,
            track_id: 501,
            title: "RecentHistorySong".to_string(),
            artist: "HistoryArtist".to_string(),
            duration_ms: 180_000,
            permalink_url: "https://soundcloud.com/test/hist".to_string(),
            artwork_url: None,
            waveform_url: None,
            transcodings: Vec::new(),
            played_at: 1_700_000_000,
        }];
        h.home_feed.quick_picks = vec![sample_track(502, "QuickPickSong")];
        let dummy_pl = PlaylistSummary {
            id: 601,
            system_urn: None,
            title: "Mix Playlist".to_string(),
            creator: "Curator".to_string(),
            artwork_url: None,
            permalink_url: String::new(),
            track_count: 5,
            is_album: false,
        };
        h.home_feed.mixed_selections = vec![
            bong::models::MixedSelection {
                id: "other".to_string(),
                title: "Trending Mix".to_string(),
                description: None,
                playlists: vec![dummy_pl.clone()],
            },
            bong::models::MixedSelection {
                id: "more".to_string(),
                title: "More of what you like".to_string(),
                description: None,
                playlists: vec![dummy_pl],
            },
        ];

        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 1800.0));
        let _ = h.step(&ctx, screen, 0.016, Vec::new(), false);
        let (full, _) = h.step(&ctx, screen, 2.0, Vec::new(), false);

        fn find_y(shapes: &[egui::epaint::ClippedShape], needle: &str) -> Option<f32> {
            fn walk(shape: &Shape, needle: &str) -> Option<f32> {
                match shape {
                    Shape::Text(ts) if ts.galley.job.text == needle => Some(ts.pos.y),
                    Shape::Vec(v) => v.iter().find_map(|s| walk(s, needle)),
                    _ => None,
                }
            }
            shapes.iter().find_map(|cs| walk(&cs.shape, needle))
        }

        let y_more = find_y(&full.shapes, "Có thể bạn sẽ thích")
            .expect("More of what you like shelf must render");
        let y_recent = find_y(&full.shapes, "Nghe gần đây").expect("Recent shelf must render");
        let y_quick = find_y(&full.shapes, "Gợi ý nhanh").expect("Quick Picks shelf must render");
        let y_other = find_y(&full.shapes, "Trending Mix").expect("Remaining shelf must render");

        assert!(
            y_more < y_recent && y_recent < y_quick && y_quick < y_other,
            "unexpected Home shelf order: more={y_more}, recent={y_recent}, quick={y_quick}, other={y_other}"
        );
        let y_singles = find_y(
            &full.shapes,
            i18n::m3e_text(AppLanguage::Vi, M3eTextKey::HomeSingles),
        )
        .expect("Interleaved Single Tracks must render");
        assert!(
            y_quick < y_singles && y_singles < y_other,
            "Single Tracks must interleave after Quick Picks and before remaining shelves: quick={y_quick}, singles={y_singles}, other={y_other}"
        );
    }

    #[test]
    fn full_width_top_bar_drag_and_double_click_work_in_gap_between_search_and_right_island() {
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1600.0, 800.0));
        let mut h = TestShellHarness::new(M3eDestination::Home);
        let _ = h.step(&ctx, screen, 0.016, Vec::new(), false);
        let _ = h.step(&ctx, screen, 0.032, Vec::new(), false);

        let drag_rect = h.shell.last_top_drag_rect();
        assert_eq!(drag_rect.left(), 0.0);
        assert_eq!(drag_rect.right(), screen.width());
        let search = h.shell.last_search_pill_rect();
        let right = h.shell.last_right_island_rect();
        assert_eq!(search.width(), 360.0);
        assert!(right.left() - search.right() > 10.0);
        let gap_pos = pos2((search.right() + right.left()) * 0.5, TOP_BAR_H * 0.5);

        let (_, press_out) = h.step(
            &ctx,
            screen,
            0.048,
            vec![
                egui::Event::PointerMoved(gap_pos),
                egui::Event::PointerButton {
                    pos: gap_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            false,
        );
        let (_, drag_out) = h.step(
            &ctx,
            screen,
            0.064,
            vec![egui::Event::PointerMoved(gap_pos + vec2(18.0, 0.0))],
            false,
        );
        assert!(
            press_out.win_actions.start_drag || drag_out.win_actions.start_drag,
            "dragging in gap between Search and Right Island must emit start_drag"
        );

        let dbl_ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&dbl_ctx);
        let mut h2 = TestShellHarness::new(M3eDestination::Home);
        let _ = h2.step(&dbl_ctx, screen, 0.016, Vec::new(), false);
        let _ = h2.step(&dbl_ctx, screen, 0.032, Vec::new(), false);
        let mut toggled_max = false;
        let mut t = 0.048;
        for _ in 0..2 {
            for pressed in [true, false] {
                t += 0.016;
                let (_, fout) = h2.step(
                    &dbl_ctx,
                    screen,
                    t,
                    vec![
                        egui::Event::PointerMoved(gap_pos),
                        egui::Event::PointerButton {
                            pos: gap_pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    false,
                );
                toggled_max |= fout.win_actions.toggle_maximize;
            }
        }
        assert!(toggled_max, "double-clicking top bar gap must toggle maximize");
    }

    #[test]
    fn nav_indicator_spring_stays_inside_nav_pill_after_abrupt_1400_to_860_resize() {
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let mut h = TestShellHarness::new(M3eDestination::Library);
        let wide = Rect::from_min_size(Pos2::ZERO, vec2(1400.0, 800.0));
        let narrow = Rect::from_min_size(Pos2::ZERO, vec2(860.0, 800.0));

        let mut t = 0.016;
        for _ in 0..40 {
            t += 0.016;
            let _ = h.step(&ctx, wide, t, Vec::new(), false);
        }

        for step in 0..10 {
            t += 0.016;
            let _ = h.step(&ctx, narrow, t, Vec::new(), false);
            let nav = h.shell.last_nav_pill_rect();
            let ind = h
                .shell
                .last_nav_indicator_rect()
                .expect("active nav indicator rect must exist");
            assert!(
                ind.left() >= nav.left() - 0.5 && ind.right() <= nav.right() + 0.5,
                "step {step}: indicator {ind:?} bled outside nav pill {nav:?} after 1400->860 resize"
            );
        }
    }

    #[test]
    fn focus_view_renders_opaque_slide_up_sheet_and_settles_to_zero_repaints() {
        let mut h = TestShellHarness::new(M3eDestination::Bento);
        h.state.active_track = Some(sample_track(11, "Opaque Focus Track"));
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));

        let mut t = 0.016;
        let _ = h.step(&ctx, screen, t, Vec::new(), false);

        h.shell.toggle_focus();
        let mut mid_out = egui::FullOutput::default();
        for _ in 0..4 {
            t += 0.016;
            mid_out = h.step(&ctx, screen, t, Vec::new(), false).0;
        }

        fn has_opaque_sheet_rect(shapes: &[egui::epaint::ClippedShape]) -> bool {
            fn walk(shape: &Shape) -> bool {
                match shape {
                    Shape::Rect(rs)
                        if rs.rect.width() >= 1000.0
                            && rs.rect.height() >= 20.0
                            && rs.fill.a() == 255 =>
                    {
                        true
                    }
                    Shape::Vec(v) => v.iter().any(walk),
                    _ => false,
                }
            }
            shapes.iter().any(|cs| walk(&cs.shape))
        }
        assert!(
            has_opaque_sheet_rect(&mid_out.shapes),
            "Focus View slide-up transition must paint an opaque surface sheet"
        );

        for _ in 0..160 {
            t += 0.016;
            let _ = h.step(&ctx, screen, t, Vec::new(), false);
            if !h.shell.needs_repaint() {
                break;
            }
        }
        assert!(
            !h.shell.needs_repaint(),
            "settled Focus View must return to zero repaints"
        );

        h.shell.toggle_focus();
        for _ in 0..160 {
            t += 0.016;
            let _ = h.step(&ctx, screen, t, Vec::new(), false);
            if !h.shell.needs_repaint() {
                break;
            }
        }
        assert!(
            !h.shell.needs_repaint(),
            "closed Focus View must settle to zero repaints"
        );
    }

    #[test]
    fn home_editorial_hero_guest_name_fallback_override_and_locked_shelf_order() {
        let mut cfg = bong::config::M3eConfig::default();
        let account = AccountUiState::default();
        assert_eq!(
            resolve_home_greeting_name(&account, &cfg, AppLanguage::Vi),
            "Bạn"
        );
        assert_eq!(
            resolve_home_greeting_name(&account, &cfg, AppLanguage::En),
            "Friend"
        );
        cfg.guest_display_name = "Bông Listener".to_string();
        assert_eq!(
            resolve_home_greeting_name(&account, &cfg, AppLanguage::En),
            "Bông Listener"
        );

        let order = home_shelf_order_keys(true, true, true, true, true, 2);
        assert_eq!(
            order,
            vec![
                "more_of_what_you_like",
                "recent",
                "quick_picks",
                "single_tracks",
                "mixed_selection",
                "mixed_selection",
            ]
        );
    }

    #[test]
    fn shared_camera_backdrop_zoom_matches_between_outer_shell_and_focus_transitions() {
        let mut h = TestShellHarness::new(M3eDestination::Explore);
        h.classic.appearance.m3e.focus_bg_mode = bong::config::PlayerSurfaceBgMode::AppBackdrop;
        h.state.active_track = Some(sample_track(81, "Unified Focus Track"));
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(960.0, 640.0));
        let mut time = 0.016;

        let (closed, _) = h.step(&ctx, screen, time, Vec::new(), false);
        assert_eq!(h.shell.focus_spring.value, 0.0);
        let outer_texture = closed
            .shapes
            .iter()
            .find_map(|entry| match &entry.shape {
                Shape::Mesh(mesh)
                    if entry.clip_rect == screen
                        && mesh.texture_id != egui::TextureId::default()
                        && mesh.calc_bounds() == screen =>
                {
                    Some(mesh.texture_id)
                }
                _ => None,
            })
            .expect("outer backdrop texture");

        let rect_approx_eq = |a: Rect, b: Rect| {
            (a.left() - b.left()).abs() < 1e-2
                && (a.top() - b.top()).abs() < 1e-2
                && (a.right() - b.right()).abs() < 1e-2
                && (a.bottom() - b.bottom()).abs() < 1e-2
        };

        for target in [1.0, 0.0] {
            h.shell.toggle_focus();
            let mut saw_shared_transition = false;
            let mut saw_zoomed_in = false;
            for _ in 0..240 {
                time += 0.016;
                let (out, _) = h.step(&ctx, screen, time, Vec::new(), false);
                let progress = h.shell.focus_spring.value;
                let expected = crate::ui::m3e::backdrop_cache::overscan_rect(
                    screen,
                    focus_backdrop_zoom(progress),
                );
                let outer_bounds = out.shapes.iter().find_map(|entry| match &entry.shape {
                    Shape::Mesh(mesh) if mesh.texture_id == outer_texture => {
                        Some(mesh.calc_bounds())
                    }
                    _ => None,
                });
                let focus_bounds = out.shapes.iter().find_map(|entry| match &entry.shape {
                    Shape::Mesh(mesh)
                        if mesh.texture_id != egui::TextureId::default()
                            && mesh.texture_id != outer_texture
                            && mesh.calc_bounds().width() >= screen.width() - 0.5
                            && mesh.calc_bounds().height() >= screen.height() - 0.5 =>
                    {
                        Some(mesh.calc_bounds())
                    }
                    _ => None,
                });

                if progress < 0.999 {
                    let ob = outer_bounds.expect("outer backdrop must render before opaque Focus");
                    assert!(
                        rect_approx_eq(ob, expected),
                        "outer backdrop bounds {ob:?} != expected {expected:?} at progress {progress}"
                    );
                    if progress > 0.05 {
                        if let Some(fb) = focus_bounds {
                            assert!(
                                rect_approx_eq(fb, expected),
                                "inner Focus backdrop bounds {fb:?} != expected {expected:?} at progress {progress}"
                            );
                            assert!(
                                rect_approx_eq(ob, fb),
                                "outer {ob:?} and inner {fb:?} backdrops must share exact zoom scale"
                            );
                            saw_shared_transition = true;
                        }
                    }
                } else {
                    assert_eq!(
                        outer_bounds, None,
                        "opaque Focus should occlude the outer backdrop"
                    );
                    if let Some(fb) = focus_bounds {
                        assert!(
                            rect_approx_eq(fb, expected),
                            "settled Focus backdrop bounds {fb:?} != expected {expected:?}"
                        );
                        saw_zoomed_in |= expected.width() > screen.width() + 40.0;
                    }
                }
                if !h.shell.needs_repaint() && (progress - target).abs() < 1e-4 {
                    break;
                }
            }
            assert!(saw_shared_transition, "expected mid-transition frames with shared camera zoom");
            if target == 1.0 {
                assert!(saw_zoomed_in, "expected Focus open to reach ~1.05x zoom");
            }
            assert_eq!(h.shell.focus_spring.value, target);
        }
    }

    #[test]
    fn focus_sheet_starts_at_y_zero_with_sheet_slide_overshoot_and_restores_tab() {
        let mut h = TestShellHarness::new(M3eDestination::Explore);
        h.state.active_track = Some(sample_track(81, "Unified Focus Track"));
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));

        let mut t = 0.016;
        let _ = h.step(&ctx, screen, t, Vec::new(), false);
        assert_eq!(h.shell.destination, M3eDestination::Explore);
        assert_eq!(h.shell.focus_spring.spec, SHEET_SLIDE);

        h.shell.toggle_focus();
        let mut settled_out = egui::FullOutput::default();
        let mut max_focus_val = 0.0_f32;
        let mut checked_overshoot_bottom = false;
        for _ in 0..240 {
            t += 0.016;
            let (out, _) = h.step(&ctx, screen, t, Vec::new(), false);
            let v = h.shell.focus_spring.value;
            max_focus_val = max_focus_val.max(v);
            assert!(v < 1.04, "SHEET_SLIDE focus_spring overshoot exceeded safe cap: {v}");
            if v > 1.001 {
                let has_full_height_sheet = out.shapes.iter().any(|cs| {
                    fn walk(shape: &Shape, screen: Rect) -> bool {
                        match shape {
                            Shape::Rect(rs)
                                if rs.rect.left() <= screen.left() + 0.5
                                    && rs.rect.top() <= screen.top() + 0.5
                                    && rs.rect.right() >= screen.right() - 0.5
                                    && rs.rect.bottom() >= screen.bottom() - 0.5
                                    && rs.fill.a() == 255 =>
                            {
                                true
                            }
                            Shape::Vec(v) => v.iter().any(|s| walk(s, screen)),
                            _ => false,
                        }
                    }
                    walk(&cs.shape, screen)
                });
                assert!(
                    has_full_height_sheet,
                    "Focus sheet must cover screen.bottom() without a bottom gap at overshoot {v}"
                );
                checked_overshoot_bottom = true;
            }
            settled_out = out;
            if !h.shell.needs_repaint() {
                break;
            }
        }
        assert!(
            max_focus_val > 1.0 && max_focus_val < 1.04,
            "expected gentle positive SHEET_SLIDE overshoot, got {max_focus_val}"
        );
        assert!(checked_overshoot_bottom);
        assert!(!h.shell.needs_repaint());

        // Focus background sheet must start flush at y = 0.0 (zero 58 px TOP_BAR_H seam).
        let has_y0_sheet = settled_out.shapes.iter().any(|cs| {
            fn walk(shape: &Shape) -> bool {
                match shape {
                    Shape::Rect(rs)
                        if rs.rect.left() <= 1.0
                            && rs.rect.top() <= 0.5
                            && rs.rect.width() >= 1200.0
                            && rs.rect.height() >= 650.0
                            && rs.fill.a() == 255 =>
                    {
                        true
                    }
                    Shape::Vec(v) => v.iter().any(walk),
                    _ => false,
                }
            }
            walk(&cs.shape)
        });
        assert!(has_y0_sheet, "Focus sheet must start at y = 0 without a TOP_BAR_H seam");

        // Closing Focus restores exact previous tab (Explore).
        h.shell.toggle_focus();
        for _ in 0..240 {
            t += 0.016;
            let _ = h.step(&ctx, screen, t, Vec::new(), false);
            if !h.shell.needs_repaint() {
                break;
            }
        }
        assert!(!h.shell.is_focus_open());
        assert_eq!(h.shell.destination, M3eDestination::Explore);
    }

    #[test]
    fn global_queue_drawer_uses_sheet_slide_and_stays_flush_to_right_edge_on_overshoot() {
        let mut h = TestShellHarness::new(M3eDestination::Explore);
        h.state.active_track = Some(sample_track(81, "Queue Overshoot Track"));
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));
        let mut t = 0.016;
        let _ = h.step(&ctx, screen, t, Vec::new(), false);
        assert_eq!(h.shell.queue_drawer_spring.spec, SHEET_SLIDE);
        let base_w = crate::ui::classic::queue::clamp_queue_drawer_width(
            h.classic.appearance.queue_drawer_width,
            screen.width(),
        );

        h.shell.toggle_queue_drawer();
        let mut max_q = 0.0_f32;
        let mut checked_overshoot_flush = false;
        for _ in 0..240 {
            t += 0.016;
            let (out, _) = h.step(&ctx, screen, t, Vec::new(), false);
            let q = h.shell.queue_drawer_spring.value;
            max_q = max_q.max(q);
            let drawer_rect = h.shell.last_queue_drawer_rect().expect("animated queue drawer");
            let central_rect = h.shell.last_central_panel_rect.expect("central panel beside queue");
            assert!(
                (drawer_rect.width() - (base_w * q).max(1.0)).abs() < 1.0,
                "queue width must follow the spring across 1.0, got {drawer_rect:?} at {q}"
            );
            assert!(
                (central_rect.right() - drawer_rect.left()).abs() < 1.0,
                "central content must end at the animated queue edge"
            );
            if q > 1.001 {
                assert!(
                    (drawer_rect.right() - screen.right()).abs() < 0.5,
                    "queue drawer must stay flush to screen.right() during overshoot {q}: {drawer_rect:?}"
                );
                let has_right_overscan_bg = out.shapes.iter().any(|cs| {
                    fn walk(shape: &Shape, screen: Rect, drawer_rect: Rect) -> bool {
                        match shape {
                            Shape::Rect(rs)
                                if (rs.rect.left() - drawer_rect.left()).abs() < 1.0
                                    && rs.rect.right() >= screen.right() + 20.0
                                    && rs.rect.height() >= drawer_rect.height() - 1.0
                                    && rs.fill.a() == 255 =>
                            {
                                true
                            }
                            Shape::Vec(v) => v.iter().any(|s| walk(s, screen, drawer_rect)),
                            _ => false,
                        }
                    }
                    walk(&cs.shape, screen, drawer_rect)
                });
                assert!(
                    has_right_overscan_bg,
                    "queue drawer background must extend past screen.right() with overscan during overshoot {q}"
                );
                checked_overshoot_flush = true;
            }
            if !h.shell.needs_repaint() {
                break;
            }
        }
        assert!(
            (1.015..=1.025).contains(&max_q),
            "expected 1.5–2.5% SHEET_SLIDE overshoot for queue drawer, got peak {max_q}"
        );
        assert!(checked_overshoot_flush);
        assert!(!h.shell.needs_repaint());
        assert_eq!(h.shell.queue_drawer_spring.value, 1.0);
    }

    #[test]
    fn global_queue_drawer_preserves_central_panel_width_during_overshoot() {
        let mut h = TestShellHarness::new(M3eDestination::Explore);
        h.classic.appearance.queue_drawer_width = 520.0;
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(845.0, 800.0));
        let capped_w = screen.width() - 320.0;
        h.shell.toggle_queue_drawer();

        let mut saw_width_cap = false;
        for i in 1..=120 {
            let _ = h.step(&ctx, screen, i as f64 / 60.0, Vec::new(), false);
            let drawer = h.shell.last_queue_drawer_rect().expect("animated queue drawer");
            let central = h.shell.last_central_panel_rect.expect("central panel beside queue");
            assert!(central.width() >= 320.0);
            assert!((central.right() - drawer.left()).abs() < 1.0);
            if h.shell.queue_drawer_spring.value * 520.0 > capped_w + 1.0 {
                assert!((drawer.width() - capped_w).abs() < 1.0);
                saw_width_cap = true;
            }
            if !h.shell.needs_repaint() {
                break;
            }
        }
        assert!(saw_width_cap);
        assert_eq!(h.shell.queue_drawer_spring.value, 1.0);
    }

    #[test]
    fn explore_header_chips_stay_mounted_and_interactive_during_initial_loading() {
        let mut h = TestShellHarness::new(M3eDestination::Explore);
        h.explore_state.kind = ChartKind::Top;
        h.explore_state.loading_key = Some((ChartKind::Top, h.explore_state.selected_genre_id));
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));

        let _ = h.step(&ctx, screen, 0.016, Vec::new(), false);
        let (out, _) = h.step(&ctx, screen, 1.0, Vec::new(), false);
        let txt = collect_rendered_text(&out.shapes);
        let top_lbl = i18n::chart_kind_label(AppLanguage::Vi, ChartKind::Top);
        let hot_lbl = i18n::chart_kind_label(AppLanguage::Vi, ChartKind::Trending);
        assert!(txt.contains(top_lbl), "Top Charts chip must stay mounted while loading");
        assert!(txt.contains(hot_lbl), "New & Hot chip must stay mounted while loading");

        let find_center = |needle: &str| -> Pos2 {
            out.shapes
                .iter()
                .find_map(|cs| {
                    fn walk(shape: &Shape, needle: &str) -> Option<Rect> {
                        match shape {
                            Shape::Text(ts) if ts.galley.job.text == needle => {
                                Some(Rect::from_min_size(ts.pos, ts.galley.size()))
                            }
                            Shape::Vec(v) => v.iter().find_map(|s| walk(s, needle)),
                            _ => None,
                        }
                    }
                    walk(&cs.shape, needle)
                })
                .expect("Explore chip label")
                .center()
        };

        let hot_pos = find_center(hot_lbl);
        let mut picked_hot = false;
        for (i, pressed) in [true, false].into_iter().enumerate() {
            let (_, fout) = h.step(
                &ctx,
                screen,
                1.032 + i as f64 * 0.016,
                vec![
                    egui::Event::PointerMoved(hot_pos),
                    egui::Event::PointerButton {
                        pos: hot_pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                false,
            );
            if fout.view_actions.select_explore_kind == Some(ChartKind::Trending) {
                picked_hot = true;
            }
        }
        assert!(picked_hot, "Explore filter chips must remain clickable while loading");
    }

    #[test]
    fn brand_logo_area_does_not_block_window_drag_or_double_click_maximize() {
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));
        let mut h = TestShellHarness::new(M3eDestination::Home);
        let _ = h.step(&ctx, screen, 0.016, Vec::new(), false);
        let _ = h.step(&ctx, screen, 0.032, Vec::new(), false);

        // Brand pill starts at left + 14, center y = TOP_BAR_H * 0.5.
        let brand_pos = pos2(48.0, TOP_BAR_H * 0.5);
        let (_, press_out) = h.step(
            &ctx,
            screen,
            0.048,
            vec![
                egui::Event::PointerMoved(brand_pos),
                egui::Event::PointerButton {
                    pos: brand_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            false,
        );
        let (_, drag_out) = h.step(
            &ctx,
            screen,
            0.064,
            vec![egui::Event::PointerMoved(brand_pos + vec2(18.0, 0.0))],
            false,
        );
        assert!(
            press_out.win_actions.start_drag || drag_out.win_actions.start_drag,
            "dragging on Bông brand area must emit start_drag"
        );

        let dbl_ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&dbl_ctx);
        let mut h2 = TestShellHarness::new(M3eDestination::Home);
        let _ = h2.step(&dbl_ctx, screen, 0.016, Vec::new(), false);
        let _ = h2.step(&dbl_ctx, screen, 0.032, Vec::new(), false);
        let mut toggled_max = false;
        let mut t = 0.048;
        for _ in 0..2 {
            for pressed in [true, false] {
                t += 0.016;
                let (_, fout) = h2.step(
                    &dbl_ctx,
                    screen,
                    t,
                    vec![
                        egui::Event::PointerMoved(brand_pos),
                        egui::Event::PointerButton {
                            pos: brand_pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    false,
                );
                toggled_max |= fout.win_actions.toggle_maximize;
            }
        }
        assert!(
            toggled_max,
            "double-clicking on Bông brand area must toggle maximize"
        );
    }

    #[test]
    fn docked_player_bar_has_84px_flush_bounds_and_anchored_like_targets() {
        let mut h = TestShellHarness::new(M3eDestination::Home);
        h.classic.appearance.m3e.player_bar_style = M3ePlayerBarStyle::CleanDocked;
        h.state.active_track = Some(sample_track(11, "Short Track"));
        h.state.duration_ms = 180_000;
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));

        let (out, _) = h.step(&ctx, screen, 0.016, Vec::new(), false);
        let dock_rect = h
            .shell
            .last_mini_dock_rect()
            .expect("docked player bar rect must exist");
        assert!((dock_rect.height() - 84.0).abs() < 0.5);
        assert!(dock_rect.left().abs() < 0.5);
        assert!((dock_rect.right() - screen.right()).abs() < 0.5);
        assert!((dock_rect.bottom() - screen.bottom()).abs() < 0.5);

        let pal = *h.shell.palette_cache.current();
        let mut outer_bg: Option<Rect> = None;
        let mut play_rect: Option<Rect> = None;
        let mut pill_40s: Vec<Rect> = Vec::new();
        fn collect(
            shape: &Shape,
            dock_rect: Rect,
            bar_fill: Color32,
            primary: Color32,
            outer_bg: &mut Option<Rect>,
            play_rect: &mut Option<Rect>,
            pill_40s: &mut Vec<Rect>,
        ) {
            match shape {
                Shape::Rect(rs) if dock_rect.contains(rs.rect.center()) => {
                    if rs.fill == bar_fill && rs.rect.width() > 1000.0 && rs.rect.height() >= 83.0 {
                        *outer_bg = Some(rs.rect);
                        assert_eq!(rs.corner_radius, CornerRadius::ZERO);
                    }
                    if rs.fill == primary && rs.rect.width() >= 43.5 && rs.rect.height() >= 43.5 {
                        *play_rect = Some(rs.rect);
                    }
                    if (rs.rect.width() - 40.0).abs() < 0.5 && (rs.rect.height() - 40.0).abs() < 0.5 {
                        pill_40s.push(rs.rect);
                    }
                }
                Shape::Vec(v) => {
                    for s in v {
                        collect(s, dock_rect, bar_fill, primary, outer_bg, play_rect, pill_40s);
                    }
                }
                _ => {}
            }
        }
        for cs in &out.shapes {
            collect(
                &cs.shape,
                dock_rect,
                pal.surface_container_high,
                pal.primary,
                &mut outer_bg,
                &mut play_rect,
                &mut pill_40s,
            );
        }
        let bar_bg = outer_bg.expect("flush 84px docked bar fill must render");
        assert!((bar_bg.height() - 84.0).abs() < 0.5);
        assert!((bar_bg.width() - screen.width()).abs() < 0.5);

        let play_r = play_rect.expect("44x44 primary Play/Pause button must render");
        assert!(play_r.width() >= 44.0 && play_r.height() >= 44.0);
        assert!((play_r.center().x - dock_rect.center().x).abs() < 2.0);

        pill_40s.sort_by(|a, b| a.center().x.total_cmp(&b.center().x));
        // Left/right zone targets (Like, Queue, Back to Vibe) are 40x40 centered on mid_y;
        // Center transport Shuffle & Repeat are also lifted to 40x40 (R6.3).
        let side_40s: Vec<Rect> = pill_40s
            .iter()
            .copied()
            .filter(|r| {
                r.center().x < dock_rect.left() + 340.0 || r.center().x > dock_rect.right() - 340.0
            })
            .collect();
        let center_40s: Vec<Rect> = pill_40s
            .iter()
            .copied()
            .filter(|r| {
                r.center().x >= dock_rect.left() + 340.0 && r.center().x <= dock_rect.right() - 340.0
            })
            .collect();
        assert!(
            side_40s.len() >= 3,
            "expected Like, Queue, Back-to-Vibe 40x40 targets, got {side_40s:?}"
        );
        assert!(
            center_40s.len() >= 2,
            "expected Shuffle & Repeat 40x40 transport targets, got {center_40s:?}"
        );
        for r in &side_40s {
            assert!((r.center().y - dock_rect.center().y).abs() < 0.5);
        }
        // Like button anchored cleanly after short title instead of hugging far edge of 340px zone.
        let like_r = side_40s[0];
        assert!(
            like_r.right() < dock_rect.left() + 260.0,
            "Like button {like_r:?} drifted instead of anchoring near measured text width"
        );
    }

    #[test]
    fn vibe_q_shortcut_highlights_up_next_and_leaves_global_queue_closed() {
        let mut h = TestShellHarness::new(M3eDestination::Bento);
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));

        let (frame, _) = h.step(&ctx, screen, 0.016, Vec::new(), false);
        let liked = i18n::m3e_text(h.classic.appearance.language, M3eTextKey::LikedTab);
        let liked_label = format!("{liked} (0)");
        let liked_pos = frame.shapes.iter().find_map(|entry| match &entry.shape {
            Shape::Text(text) if text.galley.text() == liked_label => {
                Some(text.pos + text.galley.size() * 0.5)
            }
            _ => None,
        }).expect("Liked segment on Vibe");
        h.click(&ctx, screen, liked_pos, 0.032);
        assert_eq!(h.shell.bento_state.queue_tab(), super::super::bento::QueueTab::Liked);

        let _ = ctx.run(egui::RawInput {
            screen_rect: Some(screen),
            time: Some(0.080),
            events: vec![egui::Event::Key {
                key: egui::Key::Q, physical_key: None, pressed: true, repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        }, |ctx| {
            assert!(crate::app::consume_shortcut_actions(ctx).contains(&crate::app::ShortcutAction::ToggleQueue));
            h.shell.toggle_queue_in_context(false);
        });
        let (frame, _) = h.step(&ctx, screen, 0.096, Vec::new(), false);
        assert_eq!(h.shell.bento_state.queue_tab(), super::super::bento::QueueTab::UpNext);
        assert!(!h.shell.is_queue_open());
        assert!(h.shell.last_queue_drawer_rect().is_none());
        assert!(
            frame.shapes.iter().any(|entry| match &entry.shape {
                Shape::Path(path) => {
                    matches!(path.stroke.color, egui::epaint::ColorMode::Solid(c) if c.a() > 200)
                        && path.stroke.width >= 2.4
                        && path.points.len() >= 2
                }
                Shape::Rect(ring) => {
                    ring.stroke.width >= 2.4
                        && ring.stroke.color.a() > 200
                        && ring.stroke_kind == egui::StrokeKind::Inside
                        && ring.rect.height() > 100.0
                }
                _ => false,
            }),
            "Q must paint an animated M3E perimeter trace border around the Up Next card"
        );

        for i in 1..=50 {
            let _ = h.step(&ctx, screen, 0.096 + i as f64 * 0.016, Vec::new(), false);
            if i == 20 {
                assert!(h.shell.bento_state.up_next_flash_value() > 0.05);
            }
        }
        assert_eq!(h.shell.bento_state.up_next_flash_value(), 0.0);

        h.classic
            .appearance
            .m3e
            .bento_widgets
            .retain(|w| w.id != WIDGET_UP_NEXT);
        h.classic.appearance.m3e.show_queue_widget = false;
        h.shell.toggle_queue_in_context(false);
        let _ = h.step(&ctx, screen, 0.912, Vec::new(), false);
        assert_eq!(h.shell.bento_state.up_next_flash_value(), 0.0);
        assert!(!h.shell.is_queue_open());
        assert!(h.shell.last_queue_drawer_rect().is_none());
    }

    #[test]
    fn vibe_focus_close_translates_bottom_bar_with_sheet_y_offset_without_orphan() {
        let mut h = TestShellHarness::new(M3eDestination::Bento);
        h.state.active_track = Some(sample_track(88, "Vibe Unified Focus"));
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));

        let mut t = 0.016;
        let _ = h.step(&ctx, screen, t, Vec::new(), false);
        assert!(h.shell.last_mini_dock_rect().is_none());

        // Open Focus View from Vibe and settle at y = screen.bottom() - 84.
        h.shell.toggle_focus();
        for _ in 0..160 {
            t += 0.016;
            let _ = h.step(&ctx, screen, t, Vec::new(), false);
            if !h.shell.needs_repaint() {
                break;
            }
        }
        let expected_top = screen.bottom() - FLOATING_PLAYBAR_BOTTOM_INSET - EXPRESSIVE_PLAYBAR_H;
        let open_bar = h
            .shell
            .last_mini_dock_rect()
            .expect("attached bottom bar must render while Vibe Focus is open");
        assert!((open_bar.top() - expected_top).abs() < 1.0);

        // Close Focus View: mid-close bar top must translate downward in lockstep with y_offset!
        h.shell.toggle_focus();
        t += 0.08;
        let _ = h.step(&ctx, screen, t, Vec::new(), false);
        let mid_focus_t = h.shell.focus_spring.value;
        let expected_y_off = focus_unified_y_offset(screen.height(), mid_focus_t);
        if expected_y_off < EXPRESSIVE_PLAYBAR_H + FLOATING_PLAYBAR_BOTTOM_INSET {
            let mid_bar = h
                .shell
                .last_mini_dock_rect()
                .expect("mid-close attached bar rect");
            assert!(
                (mid_bar.top() - (expected_top + expected_y_off)).abs() < 1.5,
                "bar top {} did not track sheet y_offset {expected_y_off}",
                mid_bar.top()
            );
        }

        for _ in 0..180 {
            t += 0.016;
            let _ = h.step(&ctx, screen, t, Vec::new(), false);
            if !h.shell.needs_repaint() {
                break;
            }
        }
        assert!(
            h.shell.last_mini_dock_rect().is_none(),
            "settled closed Vibe Focus must leave zero orphan bottom bar"
        );
    }

    #[test]
    fn explore_filter_click_keeps_header_stationary_and_triggers_content_only_arrival() {
        let mut h = TestShellHarness::new(M3eDestination::Explore);
        h.explore_state.kind = ChartKind::Top;
        let top_tracks = vec![sample_track(1, "TopTrack Alpha"), sample_track(2, "TopTrack Beta")];
        let trend_tracks = vec![sample_track(3, "TrendTrack Gamma"), sample_track(4, "TrendTrack Delta")];
        h.explore_state.pages.insert(
            (ChartKind::Top, "all-music"),
            crate::ui::state::ExploreChartPage {
                tracks: top_tracks,
                ..Default::default()
            },
        );
        h.explore_state.pages.insert(
            (ChartKind::Trending, "all-music"),
            crate::ui::state::ExploreChartPage {
                tracks: trend_tracks,
                ..Default::default()
            },
        );
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));

        // Let initial Explore page arrival settle completely.
        let mut t = 0.016;
        let mut settled_out = egui::FullOutput::default();
        for _ in 0..120 {
            t += 0.05;
            settled_out = h.step(&ctx, screen, t, Vec::new(), false).0;
            if !crate::ui::arrive::is_active(&ctx) {
                break;
            }
        }

        fn find_text_y(shapes: &[egui::epaint::ClippedShape], needle: &str) -> Option<f32> {
            fn walk(shape: &Shape, needle: &str) -> Option<f32> {
                match shape {
                    Shape::Text(ts) if ts.galley.job.text == needle => Some(ts.pos.y),
                    Shape::Vec(v) => v.iter().find_map(|s| walk(s, needle)),
                    _ => None,
                }
            }
            shapes.iter().find_map(|cs| walk(&cs.shape, needle))
        }
        let hot_lbl = i18n::chart_kind_label(AppLanguage::Vi, ChartKind::Trending);
        let header_y_before = find_text_y(&settled_out.shapes, hot_lbl).expect("Explore header label");

        // Switch Explore filter to Trending (same tab, filter change -> stationary header + content-only float-in).
        h.explore_state.kind = ChartKind::Trending;
        t += 0.016;
        let (switched_out, _) = h.step(&ctx, screen, t, Vec::new(), false);
        assert!(
            crate::ui::arrive::is_active(&ctx),
            "Explore filter switch must trigger content-only float-in arrival animation"
        );
        let header_y_after =
            find_text_y(&switched_out.shapes, hot_lbl).expect("Explore header label after filter");
        assert!(
            (header_y_after - header_y_before).abs() < 0.2,
            "Explore header moved vertically on filter change: {header_y_before} -> {header_y_after}"
        );
        t += 0.06;
        let (mid_arrive_out, _) = h.step(&ctx, screen, t, Vec::new(), false);
        let row_y_initial =
            find_text_y(&mid_arrive_out.shapes, "TrendTrack Gamma").expect("Explore trend row");

        // Advance time until arrival finishes: rows settle upward into their resting y.
        t += 1.5;
        let (settled_after, _) = h.step(&ctx, screen, t, Vec::new(), false);
        let row_y_settled = find_text_y(&settled_after.shapes, "TrendTrack Gamma").expect("settled row");
        assert!(
            row_y_initial > row_y_settled,
            "arriving rows must float in from below ({row_y_initial} -> {row_y_settled})"
        );
    }

    #[test]
    fn queue_drawer_persists_across_focus_transitions_with_occlusion_culling_and_wheel_scroll() {
        let mut h = TestShellHarness::new(M3eDestination::Explore);
        h.state.queue = (1..=30)
            .map(|i| sample_track(i, &format!("Queue Track {i:02}")))
            .collect();
        h.state.queue_index = Some(0);
        h.state.active_track = Some(h.state.queue[0].clone());
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));

        // Open Queue Drawer and settle.
        h.shell.toggle_queue_drawer();
        let mut t = 0.016;
        for _ in 0..160 {
            t += 0.016;
            let _ = h.step(&ctx, screen, t, Vec::new(), false);
            if !h.shell.needs_repaint() {
                break;
            }
        }
        assert!(h.shell.is_queue_open());
        let drawer_rect_before = h
            .shell
            .last_queue_drawer_rect()
            .expect("queue drawer must be open before Focus");

        let dock_before = h.shell.last_mini_dock_rect().expect("Playbar before Focus");
        // Enter Focus View: queue_drawer_open MUST remain true while sliding up!
        h.shell.toggle_focus();
        t += 0.032;
        let _ = h.step(&ctx, screen, t, Vec::new(), false);
        assert!(h.shell.is_queue_open(), "entering Focus must preserve queue_drawer_open");
        assert!(
            h.shell.focus_spring.value > 0.0 && h.shell.focus_spring.value < 0.999,
            "expected mid-slide focus_t, got {}",
            h.shell.focus_spring.value
        );
        assert!(
            h.shell.last_queue_drawer_rect().is_some(),
            "queue drawer must remain rendered underneath Focus during slide-up"
        );

        // Settle Focus View at focus_t == 1.0 (opaque): queue_drawer_open stays true while occluded.
        for _ in 0..180 {
            t += 0.016;
            let _ = h.step(&ctx, screen, t, Vec::new(), false);
            if let Some(drawer) = h.shell.last_queue_drawer_rect() {
                let bar = h.shell.last_mini_dock_rect().expect("Playbar during Focus slide");
                assert!(bar.top() >= drawer.bottom());
                assert_eq!(bar, dock_before);
            }
            if !h.shell.needs_repaint() {
                break;
            }
        }
        assert!(h.shell.is_focus_open());
        assert!(h.shell.is_queue_open(), "settled Focus must keep queue_drawer_open intact");

        // Mouse wheel over Focus Up Next panel scrolls the list (R1.1).
        let up_next_pt = pos2(screen.width() * 0.75, screen.height() * 0.5);
        t += 0.016;
        let (before_wheel, _) = h.step(
            &ctx,
            screen,
            t,
            vec![egui::Event::PointerMoved(up_next_pt)],
            false,
        );
        let find_y = |shapes: &[egui::epaint::ClippedShape], needle: &str| -> Option<f32> {
            fn walk(shape: &Shape, needle: &str) -> Option<f32> {
                match shape {
                    Shape::Text(ts) if ts.galley.job.text == needle => Some(ts.pos.y),
                    Shape::Vec(v) => v.iter().find_map(|s| walk(s, needle)),
                    _ => None,
                }
            }
            shapes.iter().find_map(|cs| walk(&cs.shape, needle))
        };
        let row2_y_before =
            find_y(&before_wheel.shapes, "Queue Track 02").expect("Queue Track 02 visible");
        t += 0.016;
        let (after_wheel, _) = h.step(
            &ctx,
            screen,
            t,
            vec![
                egui::Event::PointerMoved(up_next_pt),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: vec2(0.0, -120.0),
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            false,
        );
        t += 0.05;
        let (after_wheel_settle, _) = h.step(&ctx, screen, t, Vec::new(), false);
        let row2_y_after = find_y(&after_wheel_settle.shapes, "Queue Track 02")
            .or_else(|| find_y(&after_wheel.shapes, "Queue Track 02"));
        assert!(
            row2_y_after.is_none_or(|y| y < row2_y_before - 10.0),
            "mouse wheel inside Focus Up Next must scroll rows upward ({row2_y_before} -> {row2_y_after:?})"
        );

        // Close Focus View: Queue Drawer is immediately present underneath!
        h.shell.toggle_focus();
        t += 0.032;
        let _ = h.step(&ctx, screen, t, Vec::new(), false);
        assert!(h.shell.is_queue_open());
        let drawer_rect_after = h
            .shell
            .last_queue_drawer_rect()
            .expect("queue drawer must already be present underneath when closing Focus");
        assert!((drawer_rect_after.width() - drawer_rect_before.width()).abs() < 1.0);
    }

    fn playbar_right_button_rects(
        shapes: &[egui::epaint::ClippedShape],
        shell: &M3eShellState,
    ) -> Vec<Rect> {
        fn collect(shape: &Shape, zone: Rect, out: &mut Vec<Rect>) {
            match shape {
                Shape::Rect(rs)
                    if zone.contains_rect(rs.rect.shrink(0.5))
                        && [36.0, 40.0].iter().any(|&size| {
                            (rs.rect.size() - Vec2::splat(size)).length() < 0.5
                        }) =>
                {
                    out.push(rs.rect);
                }
                Shape::Vec(v) => v.iter().for_each(|s| collect(s, zone, out)),
                _ => {}
            }
        }
        let right = shell.last_playbar_right_inner_rect.expect("right wing");
        let mut rects = Vec::new();
        for entry in shapes {
            collect(&entry.shape, right.intersect(entry.clip_rect), &mut rects);
        }
        rects.sort_by(|a, b| a.center().x.total_cmp(&b.center().x));
        rects
    }

    #[test]
    fn shared_player_bar_back_to_vibe_stays_stable_in_focus_and_jumps_to_bento() {
        let mut h = TestShellHarness::new(M3eDestination::Explore);
        h.state.active_track = Some(sample_track(99, "Back To Vibe Track"));
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));

        let mut t = 0.016;
        let (out, _) = h.step(&ctx, screen, t, Vec::new(), false);
        let right_btns = playbar_right_button_rects(&out.shapes, &h.shell);
        assert_eq!(
            right_btns.len(),
            3,
            "expected Mini + Queue + Back to Vibe on non-Vibe tab, got {right_btns:?}"
        );
        let queue_x_before = right_btns[1].center().x;
        let back_to_vibe_pt = right_btns[2].center();

        // R2: Opening Focus keeps Back-to-Vibe visible so Queue button has 0px horizontal jump.
        h.shell.toggle_focus();
        t += 0.016;
        let (focus_out, _) = h.step(&ctx, screen, t, Vec::new(), false);
        let focus_right_btns = playbar_right_button_rects(&focus_out.shapes, &h.shell);
        assert_eq!(
            focus_right_btns.len(),
            3,
            "R2: Focus View bottom bar must keep Mini + Queue + Back-to-Vibe visible to prevent horizontal jump, got {focus_right_btns:?}"
        );
        assert!(
            (focus_right_btns[1].center().x - queue_x_before).abs() < 0.5,
            "R2: Queue button must not shift horizontally when entering Focus ({queue_x_before} vs {})",
            focus_right_btns[1].center().x
        );

        // Clicking Back to Vibe while in Focus closes Focus AND navigates straight to Bento.
        for pressed in [true, false] {
            t += 0.016;
            let _ = h.step(
                &ctx,
                screen,
                t,
                vec![
                    egui::Event::PointerMoved(back_to_vibe_pt),
                    egui::Event::PointerButton {
                        pos: back_to_vibe_pt,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                false,
            );
        }
        assert!(!h.shell.is_focus_open(), "R2: Back to Vibe from Focus must close Focus");
        assert_eq!(h.shell.destination, M3eDestination::Bento);
    }

    #[test]
    fn fullscreen_runtime_entry_snaps_focus_and_syncs_queue_without_bg_click_desync() {
        let mut h = TestShellHarness::new(M3eDestination::Explore);
        h.state.active_track = Some(sample_track(101, "Fullscreen Track"));
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));

        // Frame 1: normal windowed mode (`focus_synced` becomes true, `focus_spring == 0.0`).
        let mut t = 0.016;
        let _ = h.step_with_window(&ctx, screen, t, Vec::new(), false, false);
        assert!((h.shell.focus_spring.value - 0.0).abs() < 1e-4);

        // R5a: Runtime transition `window_fullscreen: false -> true` snaps `focus_spring` to 1.0
        // and syncs `focus_state.up_next_open` 1:1 with `queue_drawer_open` (false initially).
        t += 0.016;
        let (fs_out, _) = h.step_with_window(&ctx, screen, t, Vec::new(), false, true);
        assert!(
            h.shell.focus_spring.value >= 0.999,
            "R5: runtime fullscreen entry must snap focus_spring to 1.0, got {}",
            h.shell.focus_spring.value
        );
        assert!(!h.shell.is_focus_open());
        assert!(
            !h.shell.focus_up_next_open(),
            "UI-2c.2c.2: entering Fullscreen with Queue closed must sync up_next_open=false"
        );

        let right_btns = playbar_right_button_rects(&fs_out.shapes, &h.shell);
        assert_eq!(right_btns.len(), 3);
        let queue_btn_pt = right_btns[1].center();

        // R5b: Clicking Queue in Fullscreen toggles BOTH `focus_state.up_next_open` AND
        // `queue_drawer_open` in 1:1 lockstep (snapping hidden `queue_drawer_spring` while opaque).
        for pressed in [true, false] {
            t += 0.016;
            let _ = h.step_with_window(
                &ctx,
                screen,
                t,
                vec![
                    egui::Event::PointerMoved(queue_btn_pt),
                    egui::Event::PointerButton {
                        pos: queue_btn_pt,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                false,
                true,
            );
        }
        assert!(
            h.shell.focus_up_next_open(),
            "R5: clicking Queue in Fullscreen must open focus_state.up_next_open"
        );
        assert!(
            h.shell.is_queue_open(),
            "UI-2c.2c.2: clicking Queue in Fullscreen must sync queue_drawer_open 1:1"
        );
        assert!(
            h.shell.queue_drawer_spring.value >= 0.999,
            "UI-2c.2c.2: opaque Fullscreen must snap queue_drawer_spring to 1.0"
        );
        t += 0.016;
        let _ = h.step_with_window(&ctx, screen, t, Vec::new(), false, true);
        assert!(
            h.shell.focus_state.up_next_spring.value > 0.01
                && h.shell.focus_state.up_next_spring.value < 0.99,
            "R5: Focus Up Next must animate smoothly via SHEET_SLIDE, got {}",
            h.shell.focus_state.up_next_spring.value
        );

        // R5c: Clicking shared player bar background in Fullscreen cleanly exits Fullscreen & Focus.
        let dock_rect = h.shell.last_mini_dock_rect().expect("dock rect in fullscreen");
        let bg_pt = pos2(dock_rect.left() + 420.0, dock_rect.center().y);
        let mut exited_fs = false;
        for pressed in [true, false] {
            t += 0.016;
            let (_, frame_out) = h.step_with_window(
                &ctx,
                screen,
                t,
                vec![
                    egui::Event::PointerMoved(bg_pt),
                    egui::Event::PointerButton {
                        pos: bg_pt,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                false,
                true,
            );
            exited_fs |= frame_out.win_actions.toggle_fullscreen;
        }
        assert!(
            exited_fs,
            "UI-2c.2c.2: bg click on playbar in Fullscreen must emit toggle_fullscreen"
        );
        assert!(
            !h.shell.is_focus_open(),
            "UI-2c.2c.2: bg click in Fullscreen must keep focus_view_open cleared"
        );
    }

    #[test]
    fn escape_hierarchy_closes_focus_before_queue_and_exits_fullscreen_in_one_press() {
        let esc_event = || {
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }]
        };
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));

        // (a) Queue open + Focus open (windowed) -> Esc #1 closes Focus only, Esc #2 closes Queue.
        {
            let mut h = TestShellHarness::new(M3eDestination::Home);
            let ctx = egui::Context::default();
            crate::ui::fonts::configure_vietnamese_fonts(&ctx);
            h.shell.toggle_queue_drawer();
            h.shell.toggle_focus();
            assert!(h.shell.is_queue_open());
            assert!(h.shell.is_focus_open());

            let (_, out1) = h.step_with_window(&ctx, screen, 0.016, esc_event(), false, false);
            assert!(!h.shell.is_focus_open(), "R6a: Esc #1 must close Focus");
            assert!(h.shell.is_queue_open(), "R6a: Esc #1 must leave Queue open");
            assert!(!out1.win_actions.toggle_fullscreen);

            let (_, _) = h.step_with_window(&ctx, screen, 0.032, esc_event(), false, false);
            assert!(!h.shell.is_queue_open(), "R6a: Esc #2 must close Queue Drawer");
        }

        // (b) Fullscreen + Focus open (+ Queue underneath) -> Esc #1 exits BOTH Fullscreen & Focus immediately!
        {
            let mut h = TestShellHarness::new(M3eDestination::Home);
            let ctx = egui::Context::default();
            crate::ui::fonts::configure_vietnamese_fonts(&ctx);
            h.shell.toggle_queue_drawer();
            h.shell.toggle_focus();
            let _ = h.step_with_window(&ctx, screen, 0.016, Vec::new(), false, true);
            assert!(h.shell.is_focus_open());
            assert!(h.shell.is_queue_open());

            let (_, out1) = h.step_with_window(&ctx, screen, 0.032, esc_event(), false, true);
            assert!(
                out1.win_actions.toggle_fullscreen,
                "R6b: Esc #1 in Fullscreen+Focus must emit toggle_fullscreen immediately"
            );
            assert!(
                !h.shell.is_focus_open(),
                "R6b: Esc #1 in Fullscreen+Focus must also clear focus_view_open in the same keypress"
            );
            assert!(
                h.shell.is_queue_open(),
                "R6b: Esc #1 must not prematurely consume Queue Drawer underneath"
            );

            // Esc #2 after OS exits fullscreen closes Queue Drawer.
            let (_, out2) = h.step_with_window(&ctx, screen, 0.048, esc_event(), false, false);
            assert!(!out2.win_actions.toggle_fullscreen);
            assert!(!h.shell.is_queue_open(), "R6b: Esc #2 must close Queue Drawer");
        }
    }

    #[test]
    fn home_hero_decorative_shapes_clip_strictly_inside_rounded_corners() {
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));
        let card_rect = Rect::from_min_size(pos2(22.0, 62.0), vec2(1180.0, 154.0));
        let card_r = CornerRadius::same(28);
        let fill = Color32::from_rgb(120, 90, 200);
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                let p = ctx.layer_painter(M3eLayer::Backdrop.layer_id());
                shapes::paint_rounded_clipped_shape_rotated(
                    &p,
                    Rect::from_center_size(
                        pos2(card_rect.right() - 48.0, card_rect.top() + 24.0),
                        Vec2::splat(168.0),
                    ),
                    M3eShapeKind::SoftBurst,
                    0.0,
                    card_rect,
                    card_r,
                    fill,
                );
                shapes::paint_rounded_clipped_shape_rotated(
                    &p,
                    Rect::from_center_size(
                        pos2(card_rect.left() + 62.0, card_rect.bottom() - 8.0),
                        Vec2::splat(124.0),
                    ),
                    M3eShapeKind::Cookie9,
                    0.0,
                    card_rect,
                    card_r,
                    fill,
                );
            },
        );
        let mut meshes = 0usize;
        fn check_meshes(shape: &Shape, card: Rect, count: &mut usize) {
            match shape {
                Shape::Mesh(m) if m.vertices.len() > 32 => {
                    *count += 1;
                    for v in &m.vertices {
                        assert!(
                            v.pos.x >= card.left() - 2.0
                                && v.pos.x <= card.right() + 2.0
                                && v.pos.y >= card.top() - 2.0
                                && v.pos.y <= card.bottom() + 2.0,
                            "clipped vertex {:?} bled outside {card:?}",
                            v.pos
                        );
                    }
                }
                Shape::Vec(v) => v.iter().for_each(|s| check_meshes(s, card, count)),
                _ => {}
            }
        }
        for cs in &out.shapes {
            check_meshes(&cs.shape, card_rect, &mut meshes);
        }
        assert_eq!(meshes, 2);
    }

    #[test]
    fn focus_top_right_mode_switcher_switches_between_up_next_and_related() {
        let mut h = TestShellHarness::new(M3eDestination::Home);
        h.state.active_track = Some(sample_track(1, "Now Playing Hero"));
        h.state.queue =
            vec![sample_track(1, "Now Playing Hero"), sample_track(2, "Queued Song")].into();
        h.np_related_tracks = vec![sample_track(3, "Related Discovery Track")];
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));

        h.shell.toggle_queue_drawer();
        h.shell.toggle_focus();
        let mut t = 0.0;
        let mut full = Default::default();
        for _ in 0..160 {
            t += 0.016;
            full = h.step(&ctx, screen, t, Vec::new(), false).0;
            if !h.shell.needs_repaint() {
                break;
            }
        }
        let text = collect_rendered_text(&full.shapes);
        assert!(text.contains("Tiếp theo"), "R1: Up Next switcher chip must render");
        assert!(text.contains("Liên quan"), "R1: Related switcher chip must render");
        assert!(text.contains("Queued Song"));

        // Click "Liên quan (N)" tab inside the Focus right card header (Option A).
        fn find_text_center(shapes: &[egui::epaint::ClippedShape], needle: &str) -> Option<Pos2> {
            fn walk(shape: &Shape, needle: &str) -> Option<Pos2> {
                match shape {
                    Shape::Text(ts) if ts.galley.job.text.contains(needle) => {
                        Some(ts.pos + ts.galley.size() * 0.5)
                    }
                    Shape::Vec(v) => v.iter().find_map(|s| walk(s, needle)),
                    _ => None,
                }
            }
            shapes.iter().find_map(|cs| walk(&cs.shape, needle))
        }
        let rel_pt = find_text_center(&full.shapes, "Liên quan").expect("Related tab center");
        assert!(rel_pt.y > TOP_BAR_H, "Option A: Related tab must sit inside right card header");
        for pressed in [true, false] {
            t += 0.016;
            let _ = h.step(
                &ctx,
                screen,
                t,
                vec![
                    egui::Event::PointerMoved(rel_pt),
                    egui::Event::PointerButton {
                        pos: rel_pt,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                false,
            );
        }
        for _ in 0..10 {
            t += 0.016;
            let _ = h.step(&ctx, screen, t, Vec::new(), false);
        }
        t += 0.016;
        let (rel_out, _) = h.step(&ctx, screen, t, Vec::new(), false);
        let rel_text = collect_rendered_text(&rel_out.shapes);
        assert!(
            rel_text.contains("Related Discovery Track"),
            "R1: switching Focus to Related must display input.np_related_tracks"
        );
    }

    #[test]
    fn linked_queue_state_syncs_1_to_1_across_focus_open_toggle_and_close() {
        let mut h = TestShellHarness::new(M3eDestination::Explore);
        h.state.active_track = Some(sample_track(201, "Linked Queue Track"));
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));
        let mut t = 0.016;

        // 1) Queue starts closed -> entering Focus must keep Up Next closed (never hardcoded true).
        let _ = h.step(&ctx, screen, t, Vec::new(), false);
        assert!(!h.shell.is_queue_open());
        h.shell.toggle_focus();
        assert!(!h.shell.focus_up_next_open());
        for _ in 0..160 {
            t += 0.016;
            let _ = h.step(&ctx, screen, t, Vec::new(), false);
            if !h.shell.needs_repaint() {
                break;
            }
        }
        assert!(h.shell.focus_spring.value >= 0.999);
        assert!(!h.shell.focus_up_next_open());
        assert!(!h.shell.is_queue_open());

        // 2) Toggle Queue OPEN while opaque in Focus -> syncs queue_drawer_open & snaps drawer spring to 1.0.
        h.shell.toggle_queue_in_context(false);
        assert!(h.shell.focus_up_next_open());
        assert!(h.shell.is_queue_open());
        assert!(
            h.shell.queue_drawer_spring.value >= 0.999,
            "opaque Focus must snap queue_drawer_spring to 1.0, got {}",
            h.shell.queue_drawer_spring.value
        );

        // 3) Close Focus -> outside Queue Drawer is ALREADY open with zero jump on the first mid-close frame!
        h.shell.toggle_focus();
        t += 0.032;
        let _ = h.step(&ctx, screen, t, Vec::new(), false);
        assert!(h.shell.is_queue_open());
        let drawer_rect = h
            .shell
            .last_queue_drawer_rect()
            .expect("Queue Drawer must already be open underneath as Focus slides down");
        assert!(
            drawer_rect.width() >= 250.0,
            "expected full pre-snapped drawer width without slide-in jump, got {}",
            drawer_rect.width()
        );

        // 4) Re-enter Focus with Queue open -> Up Next is snapped open -> toggle closed in Focus -> closes outside too!
        h.shell.toggle_focus();
        assert!(h.shell.focus_up_next_open());
        for _ in 0..160 {
            t += 0.016;
            let _ = h.step(&ctx, screen, t, Vec::new(), false);
            if !h.shell.needs_repaint() {
                break;
            }
        }
        h.shell.toggle_queue_drawer();
        assert!(!h.shell.focus_up_next_open());
        assert!(!h.shell.is_queue_open());
        assert!(h.shell.queue_drawer_spring.value <= 0.001);

        h.shell.toggle_focus();
        t += 0.032;
        let _ = h.step(&ctx, screen, t, Vec::new(), false);
        assert!(
            h.shell.last_queue_drawer_rect().is_none(),
            "closing Queue in Focus must leave outside Queue Drawer closed when Focus exits"
        );
    }

    #[test]
    fn focus_top_bar_fullscreen_button_emits_toggle_fullscreen() {
        let mut h = TestShellHarness::new(M3eDestination::Home);
        h.state.active_track = Some(sample_track(202, "Focus Fullscreen Button"));
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));

        h.shell.toggle_focus();
        let mut t = 0.0;
        for _ in 0..160 {
            t += 0.016;
            let _ = h.step(&ctx, screen, t, Vec::new(), false);
            if !h.shell.needs_repaint() {
                break;
            }
        }
        assert!(h.shell.focus_spring.value >= 0.999);

        // Fullscreen is the leftmost of four 32px window buttons with 6px gaps.
        let fs_btn_pt = pos2(screen.right() - 154.0, TOP_BAR_H * 0.5);
        let mut toggled_fs = false;
        let mut other_win_act = false;
        for pressed in [true, false] {
            t += 0.016;
            let (_, frame_out) = h.step(
                &ctx,
                screen,
                t,
                vec![
                    egui::Event::PointerMoved(fs_btn_pt),
                    egui::Event::PointerButton {
                        pos: fs_btn_pt,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                false,
            );
            toggled_fs |= frame_out.win_actions.toggle_fullscreen;
            other_win_act |= frame_out.win_actions.minimize
                || frame_out.win_actions.toggle_maximize
                || frame_out.win_actions.close;
        }
        assert!(
            toggled_fs,
            "clicking Focus top-bar Fullscreen button must emit win_actions.toggle_fullscreen"
        );
        assert!(
            !other_win_act,
            "Focus top-bar Fullscreen button click must not hit Minimize/Maximize/Close"
        );
    }

    #[test]
    fn playbar_background_and_artwork_clicks_exit_fullscreen_and_focus() {
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));

        // (a) Non-Vibe tab (Explore): background click & artwork click both exit Fullscreen + Focus.
        for click_artwork in [false, true] {
            let mut h = TestShellHarness::new(M3eDestination::Explore);
            h.state.active_track = Some(sample_track(203, "Exit Fullscreen Track"));
            let ctx = egui::Context::default();
            crate::ui::fonts::configure_vietnamese_fonts(&ctx);
            h.shell.toggle_focus();
            let mut t = 0.016;
            let _ = h.step_with_window(&ctx, screen, t, Vec::new(), false, true);
            assert!(h.shell.is_focus_open());
            let dock = h.shell.last_mini_dock_rect().expect("persistent dock in Fullscreen");
            let click_pt = if click_artwork {
                pos2(dock.left() + 16.0 + 26.0, dock.center().y)
            } else {
                pos2(dock.left() + 420.0, dock.center().y)
            };
            let mut exited_fs = false;
            for pressed in [true, false] {
                t += 0.016;
                let (_, frame_out) = h.step_with_window(
                    &ctx,
                    screen,
                    t,
                    vec![
                        egui::Event::PointerMoved(click_pt),
                        egui::Event::PointerButton {
                            pos: click_pt,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    false,
                    true,
                );
                exited_fs |= frame_out.win_actions.toggle_fullscreen;
            }
            assert!(
                exited_fs,
                "Explore playbar (artwork={click_artwork}) click in Fullscreen must emit toggle_fullscreen"
            );
            assert!(
                !h.shell.is_focus_open(),
                "Explore playbar (artwork={click_artwork}) click in Fullscreen must close focus_view_open"
            );
        }

        // (b) Vibe (Bento) tab: attached Focus player bar background click exits Fullscreen + Focus.
        {
            let mut h = TestShellHarness::new(M3eDestination::Bento);
            h.state.active_track = Some(sample_track(204, "Vibe Exit Fullscreen Track"));
            let ctx = egui::Context::default();
            crate::ui::fonts::configure_vietnamese_fonts(&ctx);
            h.shell.toggle_focus();
            let mut t = 0.016;
            let _ = h.step_with_window(&ctx, screen, t, Vec::new(), false, true);
            assert!(h.shell.is_focus_open());
            let dock = h.shell.last_mini_dock_rect().expect("vibe-attached dock in Fullscreen");
            let bg_pt = pos2(dock.left() + 420.0, dock.center().y);
            let mut exited_fs = false;
            for pressed in [true, false] {
                t += 0.016;
                let (_, frame_out) = h.step_with_window(
                    &ctx,
                    screen,
                    t,
                    vec![
                        egui::Event::PointerMoved(bg_pt),
                        egui::Event::PointerButton {
                            pos: bg_pt,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    false,
                    true,
                );
                exited_fs |= frame_out.win_actions.toggle_fullscreen;
            }
            assert!(
                exited_fs,
                "Vibe-attached playbar click in Fullscreen must emit toggle_fullscreen"
            );
            assert!(
                !h.shell.is_focus_open(),
                "Vibe-attached playbar click in Fullscreen must close focus_view_open"
            );
        }
    }

    #[test]
    fn open_popup_and_settings_triggers_suppress_hover_tooltips() {
        let mut h = TestShellHarness::new(M3eDestination::Home);
        let trk = sample_track(205, "Tooltip Guard Track");
        h.state.active_track = Some(trk.clone());
        h.state.queue = vec![trk].into();
        h.state.queue_index = Some(0);
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));

        // 1) Bottom bar `MoreHoriz`: hover closed -> tooltip appears; open menu & hover -> tooltip suppressed.
        let mut t = 0.016;
        let (frame0, _) = h.step(&ctx, screen, t, Vec::new(), false);
        let dock_rect = h.shell.last_mini_dock_rect().expect("dock rect");
        fn find_left_like_40(shape: &Shape, dock: Rect) -> Option<Rect> {
            match shape {
                Shape::Rect(rs)
                    if dock.contains(rs.rect.center())
                        && rs.rect.center().x < dock.left() + 360.0
                        && (rs.rect.width() - 40.0).abs() < 0.5
                        && (rs.rect.height() - 40.0).abs() < 0.5 =>
                {
                    Some(rs.rect)
                }
                Shape::Vec(v) => v.iter().find_map(|s| find_left_like_40(s, dock)),
                _ => None,
            }
        }
        let like_rect = frame0
            .shapes
            .iter()
            .find_map(|cs| find_left_like_40(&cs.shape, dock_rect))
            .expect("Like 40x40 rect");
        let more_pos = pos2(
            like_rect.right() + controls::CONNECTED_ACTION_GAP + 20.0,
            dock_rect.center().y,
        );

        // Hover closed MoreHoriz long enough for egui tooltip delay.
        let mut hovered_closed = egui::FullOutput::default();
        for _ in 0..4 {
            t += 0.35;
            hovered_closed = h
                .step(&ctx, screen, t, vec![egui::Event::PointerMoved(more_pos)], false)
                .0;
        }
        assert!(
            collect_rendered_text(&hovered_closed.shapes).contains("Tùy chọn bài hát"),
            "closed MoreHoriz button should show hover tooltip"
        );

        // Click MoreHoriz to open context menu, then linger pointer over it -> tooltip MUST be suppressed.
        let _ = h.click(&ctx, screen, more_pos, t + 0.02);
        t += 0.05;
        let mut hovered_open = egui::FullOutput::default();
        for _ in 0..4 {
            t += 0.35;
            hovered_open = h
                .step(&ctx, screen, t, vec![egui::Event::PointerMoved(more_pos)], false)
                .0;
        }
        let open_text = collect_rendered_text(&hovered_open.shapes);
        assert!(open_text.contains("Phát tiếp theo"), "MoreHoriz context menu must stay open");
        assert!(
            !open_text.contains("Tùy chọn bài hát"),
            "open MoreHoriz menu must suppress hover tooltip"
        );

        // 2) Account avatar popover: open popover & linger over avatar -> only popover CTA renders
        //    "Đăng nhập SoundCloud" (1 occurrence, zero extra hover tooltip).
        let acct_pos = h
            .shell
            .last_account_btn_rect
            .expect("account button rect")
            .center();
        h.account.popover_open = true;
        let mut acct_hover = egui::FullOutput::default();
        for _ in 0..4 {
            t += 0.35;
            acct_hover = h
                .step(&ctx, screen, t, vec![egui::Event::PointerMoved(acct_pos)], false)
                .0;
        }
        assert_eq!(
            collect_rendered_text(&acct_hover.shapes)
                .matches("Đăng nhập SoundCloud")
                .count(),
            1,
            "open Account popover must suppress avatar hover tooltip (only popover CTA may render)"
        );
    }

    #[test]
    fn context_menu_three_dot_click_toggles_closed_cleanly() {
        let mut h = TestShellHarness::new(M3eDestination::Home);
        h.state.active_track = Some(sample_track(44, "Toggle Track"));
        h.state.duration_ms = 180_000;
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));

        let mut t = 0.016;
        let (frame0, _) = h.step(&ctx, screen, t, Vec::new(), false);
        let dock_rect = h
            .shell
            .last_mini_dock_rect()
            .expect("docked player bar rect must exist");
        fn find_left_like_40_toggle(shape: &Shape, dock: Rect) -> Option<Rect> {
            match shape {
                Shape::Rect(rs)
                    if dock.contains(rs.rect.center())
                        && rs.rect.center().x < dock.left() + 360.0
                        && (rs.rect.width() - 40.0).abs() < 0.5
                        && (rs.rect.height() - 40.0).abs() < 0.5 =>
                {
                    Some(rs.rect)
                }
                Shape::Vec(v) => v.iter().find_map(|s| find_left_like_40_toggle(s, dock)),
                _ => None,
            }
        }
        let like_rect = frame0
            .shapes
            .iter()
            .find_map(|cs| find_left_like_40_toggle(&cs.shape, dock_rect))
            .expect("Like 40x40 rect");
        let more_pos = pos2(
            like_rect.right() + controls::CONNECTED_ACTION_GAP + 20.0,
            dock_rect.center().y,
        );

        t += 0.05;
        let _ = h.click(&ctx, screen, more_pos, t);
        t += 0.032;
        let (opened, _) = h.step(&ctx, screen, t, Vec::new(), false);
        assert!(
            collect_rendered_text(&opened.shapes).contains("Phát tiếp theo"),
            "first click on ⋯ trigger must open context menu"
        );

        t += 0.08;
        let _ = h.click(&ctx, screen, more_pos, t);
        t += 0.032;
        let (closed, _) = h.step(&ctx, screen, t, Vec::new(), false);
        assert!(
            !collect_rendered_text(&closed.shapes).contains("Phát tiếp theo"),
            "second click on ⋯ trigger must toggle context menu closed cleanly"
        );
        t += 0.05;
        let (still_closed, _) = h.step(&ctx, screen, t, Vec::new(), false);
        assert!(
            !collect_rendered_text(&still_closed.shapes).contains("Phát tiếp theo"),
            "toggled-off context menu must not reopen on next idle frame"
        );
    }

    #[test]
    fn explore_partial_loading_shows_5_row_skeleton_with_stationary_header() {
        let mut h = TestShellHarness::new(M3eDestination::Explore);
        h.explore_state.insert_page(
            (ChartKind::Top, EXPLORE_GENRES[0].id),
            crate::ui::state::ExploreChartPage {
                tracks: vec![sample_track(101, "Existing Chart Track")],
                ..Default::default()
            },
        );
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));

        let mut t = 0.016;
        let mut loaded_frame = egui::FullOutput::default();
        for _ in 0..40 {
            t += 0.05;
            loaded_frame = h.step(&ctx, screen, t, Vec::new(), false).0;
            if !crate::ui::arrive::is_active(&ctx) {
                break;
            }
        }
        let loaded_text = collect_rendered_text(&loaded_frame.shapes);
        assert!(loaded_text.contains("Existing Chart Track"));

        let top_lbl = i18n::chart_kind_label(h.classic.appearance.language, ChartKind::Top);
        let find_top_chart_header_rect = |shapes: &[egui::epaint::ClippedShape]| -> Option<Rect> {
            fn walk(shape: &Shape, needle: &str) -> Option<Rect> {
                match shape {
                    Shape::Text(ts) if ts.galley.text().contains(needle) => {
                        Some(Rect::from_min_size(ts.pos, ts.galley.rect.size()))
                    }
                    Shape::Vec(v) => v.iter().find_map(|s| walk(s, needle)),
                    _ => None,
                }
            }
            shapes.iter().find_map(|cs| walk(&cs.shape, top_lbl))
        };
        let loaded_header =
            find_top_chart_header_rect(&loaded_frame.shapes).expect("header chip rect before switching genre");

        h.explore_state.selected_genre_id = EXPLORE_GENRES[1].id;
        h.explore_state.loading_key = Some((ChartKind::Top, EXPLORE_GENRES[1].id));
        t += 0.016;
        let (loading_frame, _) = h.step(&ctx, screen, t, Vec::new(), false);
        let loading_text = collect_rendered_text(&loading_frame.shapes);
        assert!(
            !loading_text.contains("Existing Chart Track"),
            "partial loading must show skeleton instead of stale previous-genre tracks"
        );

        let loading_header =
            find_top_chart_header_rect(&loading_frame.shapes).expect("header chip rect during partial loading");
        assert!(
            (loaded_header.min.y - loading_header.min.y).abs() < 1.0,
            "top Explore chart/genre card must remain stationary during partial loading"
        );

        fn count_42_skeletons(shape: &Shape, acc: &mut usize) {
            match shape {
                Shape::Rect(rs)
                    if (rs.rect.width() - 42.0).abs() < 0.5
                        && (rs.rect.height() - 42.0).abs() < 0.5 =>
                {
                    *acc += 1;
                }
                Shape::Vec(v) => {
                    for s in v {
                        count_42_skeletons(s, acc);
                    }
                }
                _ => {}
            }
        }
        let mut row_count = 0usize;
        for cs in &loading_frame.shapes {
            count_42_skeletons(&cs.shape, &mut row_count);
        }
        assert_eq!(row_count, 10, "Explore partial loading must show 5 two-column skeleton rows (10 cells)");
    }

    #[test]
    fn expressive_playbar_morph_keeps_track_actions_fixed_across_the_split_threshold() {
        let style = M3ePlayerBarStyle::ExpressiveDock;
        let pad = controls::optical_safe_pad_x(28.0);
        let mut spring = SharedPlayerBarState::default().split_t;
        let wide = Rect::from_min_size(Pos2::ZERO, vec2(960.01, EXPRESSIVE_PLAYBAR_H));
        let narrow = Rect::from_min_size(Pos2::ZERO, vec2(959.99, EXPRESSIVE_PLAYBAR_H));
        assert_eq!(playbar_split_target(style, 1080.0, narrow.width()), 0.0);
        let target = playbar_split_target(style, 1080.0, wide.width());
        assert_eq!(target, 1.0);
        spring.set_target(target);
        spring.step(1.0 / 144.0);
        let (before, merged, _) = playbar_wings(narrow, pad, 144.0, 0.0);
        let (after, first, _) = playbar_wings(wide, pad, 144.0, spring.value);
        assert!((after.right() - before.right()).abs() < 0.02);
        assert!(first.center().x - merged.center().x < 1.0);

        for i in 0..=144 {
            let (track, center, _) = playbar_wings(wide, pad, 144.0, spring.value.clamp(0.0, 1.0));
            assert_eq!(track, after);
            let (heart, text_max) = M3eShellState::docked_bar_like_rect(
                track.left() + 64.0, i as f32 * 2.0, track.right(), track.center().y, true,
            );
            assert!((heart.width() - 40.0).abs() < 0.01);
            assert!((heart.height() - 40.0).abs() < 0.01);
            assert!(text_max >= 0.0 && center.center().x >= wide.center().x);
            spring.step(1.0 / 144.0);
        }
        assert_eq!(spring.value, 1.0);
        assert!(!spring.step(1.0 / 144.0));
        spring.set_target(0.0);
        for _ in 0..144 {
            spring.step(1.0 / 144.0);
        }
        assert_eq!(spring.value, 0.0);
        assert!(!spring.step(1.0 / 144.0));
    }

    #[test]
    fn light_playbar_surface_is_pure_white_for_curated_presets() {
        for preset in [M3eColorPreset::Indigo, M3eColorPreset::OceanBlue, M3eColorPreset::Emerald, M3eColorPreset::Coral] {
            let palette = palette_for_preset(preset, M3eColorScheme::Expressive, M3eContrast::Standard, false);
            let fill = playbar_surface(&palette, false);
            assert_eq!(fill, Color32::WHITE);
            assert!(crate::ui::m3e::color::contrast_ratio(fill, palette.on_surface) >= 4.5);
        }
    }

    #[test]
    fn shared_player_bar_renders_all_three_styles_cleanly() {
        let mut h = TestShellHarness::new(M3eDestination::Home);
        h.state.active_track = Some(sample_track(22, "Bar Style Track"));
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));

        let mut t = 0.016;
        for (style, expected_h, expected_bottom_inset, max_w) in [
            (M3ePlayerBarStyle::ExpressiveDock, EXPRESSIVE_PLAYBAR_H, FLOATING_PLAYBAR_BOTTOM_INSET, 1140.0),
            (M3ePlayerBarStyle::FloatingPill, FLOATING_PILL_PLAYBAR_H, FLOATING_PLAYBAR_BOTTOM_INSET, 1060.0),
            (M3ePlayerBarStyle::SculptedWave, SCULPTED_WAVE_PLAYBAR_H, FLOATING_PLAYBAR_BOTTOM_INSET, 1120.0),
            (M3ePlayerBarStyle::CleanDocked, SHARED_PLAYER_BAR_H, 0.0, 1280.0),
        ] {
            h.classic.appearance.m3e.player_bar_style = style;
            t += 0.05;
            let (out_on, _) = h.step(&ctx, screen, t, Vec::new(), false);
            let bar_rect = h.shell.last_mini_dock_rect().expect("player bar rect");
            assert!(
                (bar_rect.height() - expected_h).abs() < 0.5,
                "bar height mismatch for {style:?}: got {}",
                bar_rect.height()
            );
            assert!(
                ((screen.bottom() - bar_rect.bottom()) - expected_bottom_inset).abs() < 0.5,
                "bottom inset mismatch for {style:?}"
            );
            assert!(bar_rect.width() <= max_w + 0.5);

            let pal = *h.shell.palette_cache.current();
            let decor_colors = [
                unorm_tint(pal.primary, 0.065),
                unorm_tint(pal.secondary, 0.05),
            ];
            fn count_bar_meshes(
                shape: &Shape,
                bar: Rect,
                decor_colors: &[Color32],
                decor_count: &mut usize,
            ) {
                match shape {
                    Shape::Mesh(m) if bar.contains(m.calc_bounds().center()) => {
                        if m.vertices.len() >= 32 && decor_colors.contains(&m.vertices[0].color) {
                            *decor_count += 1;
                        }
                    }
                    Shape::Vec(v) => {
                        for s in v {
                            count_bar_meshes(s, bar, decor_colors, decor_count);
                        }
                    }
                    _ => {}
                }
            }
            let mut decor_on = 0usize;
            for cs in &out_on.shapes {
                count_bar_meshes(&cs.shape, bar_rect, &decor_colors, &mut decor_on);
            }
            assert_eq!(decor_on, 0, "playbar must stay clean and flat with 0 decor meshes on {style:?}");

            if style == M3ePlayerBarStyle::ExpressiveDock {
                let mut islands = Vec::new();
                fn find_islands(shape: &Shape, bar: Rect, fill: Color32, out: &mut Vec<Rect>) {
                    match shape {
                        Shape::Rect(rs)
                            if bar.contains(rs.rect.center())
                                && rs.fill == fill
                                && (rs.rect.height() - bar.height()).abs() < 1.0 =>
                        {
                            assert_eq!(rs.stroke, Stroke::NONE, "Split Expressive Island must have zero 1px rest border");
                            out.push(rs.rect);
                        }
                        Shape::Vec(v) => v.iter().for_each(|s| find_islands(s, bar, fill, out)),
                        _ => {}
                    }
                }
                for cs in &out_on.shapes {
                    find_islands(&cs.shape, bar_rect, pal.surface_container_high, &mut islands);
                }
                islands.sort_by(|a, b| a.left().partial_cmp(&b.left()).unwrap());
                assert_eq!(islands.len(), 2, "ExpressiveDock >= 1080px must render 2 Split Expressive Islands");
                assert!(
                    islands[1].left() - islands[0].right() >= 16.0 - 0.1,
                    "Split Expressive Islands must have >= 16px transparent gap between them"
                );

                // Narrow window (< 1080px) must collapse seamlessly into 1 unified rounded bar.
                let narrow_screen = Rect::from_min_size(Pos2::ZERO, vec2(960.0, 800.0));
                for _ in 0..144 {
                    t += 1.0 / 144.0;
                    let _ = h.step(&ctx, narrow_screen, t, Vec::new(), false);
                }
                t += 1.0 / 144.0;
                let (narrow_out, _) = h.step(&ctx, narrow_screen, t, Vec::new(), false);
                let narrow_bar = h.shell.last_mini_dock_rect().expect("narrow bar rect");
                let mut narrow_islands = Vec::new();
                for cs in &narrow_out.shapes {
                    find_islands(
                        &cs.shape,
                        narrow_bar,
                        pal.surface_container_high,
                        &mut narrow_islands,
                    );
                }
                assert_eq!(
                    narrow_islands.len(),
                    1,
                    "ExpressiveDock < 1080px must collapse into 1 unified rounded bar"
                );
                assert!(
                    (narrow_islands[0].width() - narrow_bar.width()).abs() < 1.0,
                    "collapsed narrow ExpressiveDock must span full bar width"
                );
            }

            if style == M3ePlayerBarStyle::FloatingPill {
                let mut pill_cr = None;
                fn find_pill_rect(shape: &Shape, bar: Rect, fill: Color32, out: &mut Option<CornerRadius>) {
                    match shape {
                        Shape::Rect(rs) if bar.contains(rs.rect.center()) && rs.fill == fill && rs.rect.width() > 900.0 => {
                            assert_eq!(rs.stroke, Stroke::NONE, "FloatingPill must have zero 1px rest border");
                            *out = Some(rs.corner_radius);
                        }
                        Shape::Vec(v) => v.iter().for_each(|s| find_pill_rect(s, bar, fill, out)),
                        _ => {}
                    }
                }
                for cs in &out_on.shapes {
                    find_pill_rect(&cs.shape, bar_rect, pal.surface_container_high, &mut pill_cr);
                }
                let cr = pill_cr.expect("FloatingPill rect");
                assert!(cr.nw >= 28 && cr.sw >= 28, "FloatingPill must be full pill: {cr:?}");
            }

            // Floating playbars run full-bleed down to screen.bottom(); only CleanDocked reserves panel height.
            let central_rect = h
                .shell
                .last_central_panel_rect
                .expect("central panel rect recorded");
            let expected_bottom = if is_floating_player_bar(style) {
                screen.bottom()
            } else {
                bar_rect.top() - PLAYBAR_CONTENT_GAP_PX
            };
            assert!(
                (central_rect.bottom() - expected_bottom).abs() < 0.5,
                "CentralPanel bottom for {style:?} expected {expected_bottom}, got {}",
                central_rect.bottom(),
            );
        }
    }

    #[test]
    fn quick_studio_open_full_settings_navigates_to_settings_view() {
        let mut h = TestShellHarness::new(M3eDestination::Home);
        h.classic.appearance.language = AppLanguage::En;
        h.shell.settings_open = true;
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 960.0));

        let mut t = 0.016;
        let mut frame = egui::FullOutput::default();
        for _ in 0..40 {
            t += 0.016;
            frame = h.step(&ctx, screen, t, Vec::new(), false).0;
        }
        fn find_label_center(shape: &Shape, needle: &str, out: &mut Option<Pos2>) {
            match shape {
                Shape::Text(ts) if ts.galley.text().contains(needle) => {
                    *out = Some(ts.pos + ts.galley.rect.size() * 0.5);
                }
                Shape::Vec(v) => {
                    for s in v {
                        find_label_center(s, needle, out);
                    }
                }
                _ => {}
            }
        }
        let mut btn_pos = None;
        for cs in &frame.shapes {
            find_label_center(&cs.shape, "Open Full Settings", &mut btn_pos);
        }
        let btn_pos = btn_pos.expect("Open Full Settings button in Quick Studio");
        let pal = *h.shell.palette_cache.current();
        let fades = |frame: &egui::FullOutput| {
            frame.shapes.iter().filter_map(|entry| match &entry.shape {
                Shape::Mesh(mesh) if mesh.vertices.len() == 14
                    && mesh.vertices[0].color == pal.surface_container_low
                    && mesh.vertices[12].color == Color32::TRANSPARENT =>
                {
                    let dy = mesh.vertices[12].pos.y - mesh.vertices[2].pos.y;
                    assert_eq!(dy.abs() + 4.0, STUDIO_EDGE_FADE_H);
                    Some(dy > 0.0)
                }
                _ => None,
            }).collect::<Vec<_>>()
        };
        assert_eq!(fades(&frame), [false], "only the bottom edge fades at the top of Studio");

        t += 0.016;
        let _ = h.step(&ctx, screen, t, vec![
            egui::Event::PointerMoved(btn_pos),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0.0, -120.0),
                modifiers: egui::Modifiers::NONE,
            },
        ], false);
        t += 0.2;
        let (scrolled, _) = h.step(&ctx, screen, t, Vec::new(), false);
        assert_eq!(fades(&scrolled), [true, false]);

        t += 0.016;
        let _ = h.step(&ctx, screen, t, vec![egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0.0, 600.0),
            modifiers: egui::Modifiers::NONE,
        }], false);
        for _ in 0..20 {
            t += 0.016;
            let _ = h.step(&ctx, screen, t, Vec::new(), false);
        }

        t += 0.05;
        let _ = h.click(&ctx, screen, btn_pos, t);
        assert!(
            !h.shell.settings_open,
            "Open Full Settings must close Quick Studio drawer"
        );
        assert_eq!(
            h.shell.destination,
            M3eDestination::Settings,
            "Open Full Settings must navigate to M3eDestination::Settings"
        );

        let tall_screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 2000.0));
        let mut settings_frame = egui::FullOutput::default();
        for _ in 0..20 {
            t += 0.05;
            settings_frame = h.step(&ctx, tall_screen, t, Vec::new(), false).0;
        }
        let full_text = collect_rendered_text(&settings_frame.shapes);
        assert!(full_text.contains("Settings"));
        assert!(full_text.contains("Color"));
        assert!(full_text.contains("Backdrop"));
        assert!(full_text.contains("Clock"));
        assert!(full_text.contains("Canvas"));
    }

    #[test]
    fn focus_playbar_hit_test_and_opaque_sheet_cover_across_all_styles() {
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));
        for style in M3ePlayerBarStyle::ALL {
            let mut h = TestShellHarness::new(M3eDestination::Home);
            h.state.active_track = Some(sample_track(301, "Focus Guard Track"));
            h.classic.appearance.m3e.player_bar_style = style;
            let ctx = egui::Context::default();
            crate::ui::fonts::configure_vietnamese_fonts(&ctx);

            h.shell.toggle_focus();
            let mut t = 0.016;
            let mut frame = egui::FullOutput::default();
            for _ in 0..160 {
                t += 0.016;
                frame = h.step(&ctx, screen, t, Vec::new(), false).0;
                if !h.shell.needs_repaint() && h.shell.focus_spring.value >= 0.999 {
                    break;
                }
            }
            assert!(
                h.shell.focus_spring.value >= 0.999,
                "FocusSheet must reach focus_t == 1.0 for {style:?}"
            );
            let bar_rect = h
                .shell
                .last_mini_dock_rect()
                .expect("playbar must render in settled Focus");
            assert_eq!(
                ctx.layer_id_at(bar_rect.center()),
                Some(M3eLayer::Playbar.layer_id()),
                "Playbar must win hit-testing over FocusSheet on {style:?}"
            );

            let pal = *h.shell.palette_cache.current();
            fn has_full_opaque_sheet(shape: &Shape, screen: Rect, surface: Color32) -> bool {
                match shape {
                    Shape::Rect(rs)
                        if rs.fill == surface
                            && (rs.rect.width() - screen.width()).abs() < 1.0
                            && rs.rect.top() <= screen.top() + 0.5
                            && rs.rect.bottom() >= screen.bottom() - 0.5 =>
                    {
                        true
                    }
                    Shape::Vec(v) => v.iter().any(|s| has_full_opaque_sheet(s, screen, surface)),
                    _ => false,
                }
            }
            assert!(
                frame
                    .shapes
                    .iter()
                    .any(|cs| has_full_opaque_sheet(&cs.shape, screen, pal.surface)),
                "FocusSheet must paint 100% opaque across full screen on {style:?}"
            );
        }

        // Verify Vibe slide-down offset moves Playbar downward during close.
        let mut h = TestShellHarness::new(M3eDestination::Bento);
        h.state.active_track = Some(sample_track(302, "Vibe Slide Guard"));
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        h.shell.toggle_focus();
        let mut t = 0.016;
        for _ in 0..160 {
            t += 0.016;
            let _ = h.step(&ctx, screen, t, Vec::new(), false);
            if !h.shell.needs_repaint() {
                break;
            }
        }
        let open_bar = h.shell.last_mini_dock_rect().expect("vibe open bar");
        h.shell.toggle_focus();
        t += 0.08;
        let _ = h.step(&ctx, screen, t, Vec::new(), false);
        let mid_bar = h.shell.last_mini_dock_rect().expect("vibe closing bar");
        assert!(mid_bar.top() > open_bar.top() + 5.0);
    }

    #[test]
    fn playlist_card_and_row_split_click_routes_art_to_play_and_title_to_detail() {
        let mut h = TestShellHarness::new(M3eDestination::Library);
        h.classic.library_subtab = LibrarySubTab::Playlists;
        h.account.playlists.items = vec![PlaylistSummary {
            id: 777,
            system_urn: None,
            title: "Midnight Split Mix".to_string(),
            creator: "DJ Tester".to_string(),
            artwork_url: None,
            permalink_url: "https://soundcloud.com/test/midnight".to_string(),
            track_count: 8,
            is_album: false,
        }];
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));

        let mut t = 0.016;
        let mut frame = egui::FullOutput::default();
        for _ in 0..45 {
            t += 0.016;
            frame = h.step(&ctx, screen, t, Vec::new(), false).0;
        }
        fn find_text_rect(shapes: &[egui::epaint::ClippedShape], needle: &str) -> Option<Rect> {
            fn walk(shape: &Shape, needle: &str) -> Option<Rect> {
                match shape {
                    Shape::Text(ts) if ts.galley.job.text == needle => {
                        Some(Rect::from_min_size(ts.pos, ts.galley.size()))
                    }
                    Shape::Vec(v) => v.iter().find_map(|s| walk(s, needle)),
                    _ => None,
                }
            }
            shapes.iter().find_map(|cs| walk(&cs.shape, needle))
        }
        let mut click_view = |pos: Pos2, time_base: f64| {
            let mut play = None;
            let mut detail = None;
            for (idx, pressed) in [true, false].into_iter().enumerate() {
                let (_, fout) = h.step(
                    &ctx,
                    screen,
                    time_base + idx as f64 * 0.016,
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    false,
                );
                play = play.or(fout.view_actions.play_playlist);
                detail = detail.or(fout.view_actions.open_playlist_detail);
            }
            (play, detail)
        };
        let title_r = find_text_rect(&frame.shapes, "Midnight Split Mix")
            .expect("playlist row title rect must render");
        let thumb_pt = pos2(title_r.left() - 32.0, title_r.center().y + 6.0);
        let (art_play, art_detail) = click_view(thumb_pt, t + 0.05);
        assert_eq!(
            art_play.as_ref().map(|p| p.id),
            Some(777),
            "clicking playlist artwork must trigger play_playlist"
        );
        assert!(
            art_detail.is_none(),
            "clicking playlist artwork must not open detail"
        );

        t += 0.1;
        let (title_play, title_detail) = click_view(title_r.center(), t);
        assert_eq!(
            title_detail.as_ref().map(|p| p.id),
            Some(777),
            "clicking playlist title must open detail"
        );
        assert!(
            title_play.is_none(),
            "clicking playlist title must not auto-play"
        );
    }

    #[test]
    fn playlist_detail_header_uses_icon_back_and_truncates_before_play_all() {
        let mut h = TestShellHarness::new(M3eDestination::Home);
        h.classic.appearance.language = AppLanguage::En;
        let long_title = "Very Long SoundCloud Album And Playlist Title That Must Truncate Cleanly Before Reaching Play All Button In Header"
            .to_string();
        h.playlist_page = Some(PlaylistPageState {
            playlist: PlaylistSummary {
                id: 888,
                system_urn: None,
                title: long_title.clone(),
                creator: "Creator Name".to_string(),
                artwork_url: None,
                permalink_url: String::new(),
                track_count: 1,
                is_album: false,
            },
            slots: Vec::new(),
            tracks: vec![sample_track(11, "First Track")],
            hydrated_map: HashMap::new(),
            total_expected: 1,
            hydrated_count: 1,
            is_initial_loading: false,
            is_hydrating_more: false,
            error_msg: None,
            previous_nav: NavDestination::Home,
            request_gen: 1,
        });
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(900.0, 700.0));

        let _ = h.step(&ctx, screen, 0.016, Vec::new(), false);
        let (frame, _) = h.step(&ctx, screen, 0.032, Vec::new(), false);
        let text = collect_rendered_text(&frame.shapes);
        assert!(
            !text.lines().any(|l| l.trim() == "Back" || l.trim() == "Quay lại"),
            "Playlist header must replace Back text pill with IconKey::BackArrow"
        );

        fn find_rect_matching(shapes: &[egui::epaint::ClippedShape], pred: impl Fn(&str) -> bool) -> Option<Rect> {
            fn walk(shape: &Shape, pred: &dyn Fn(&str) -> bool) -> Option<Rect> {
                match shape {
                    Shape::Text(ts) if pred(&ts.galley.job.text) => {
                        Some(Rect::from_min_size(ts.pos, ts.galley.size()))
                    }
                    Shape::Vec(v) => v.iter().find_map(|s| walk(s, pred)),
                    _ => None,
                }
            }
            shapes.iter().find_map(|cs| walk(&cs.shape, &pred))
        }

        let play_all_r = find_rect_matching(&frame.shapes, |t| t == "Play All")
            .expect("Play All button must render");
        let title_r = find_rect_matching(&frame.shapes, |t| t.starts_with("Very Long SoundCloud"))
            .expect("Truncated playlist title must render");
        assert!(
            title_r.right() < play_all_r.left() - 4.0,
            "Long playlist title {title_r:?} overlapped Play All {play_all_r:?}"
        );
    }

    #[test]
    fn vibe_blocks_side_queue_drawer_and_auto_closes_when_navigating_back() {
        let mut h = TestShellHarness::new(M3eDestination::Home);
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));

        h.shell.toggle_queue_drawer();
        assert!(h.shell.is_queue_open());
        let _ = h.step(&ctx, screen, 0.016, Vec::new(), false);
        assert!(h.shell.last_queue_drawer_rect().is_some());

        // Switching to Vibe must auto-close and suppress Side Queue Drawer.
        h.shell.destination = M3eDestination::Bento;
        let _ = h.step(&ctx, screen, 0.032, Vec::new(), false);
        assert!(!h.shell.is_queue_open());
        assert!(h.shell.last_queue_drawer_rect().is_none());

        // Calling toggle_queue_drawer on Vibe must remain a clean no-op.
        h.shell.toggle_queue_drawer();
        let _ = h.step(&ctx, screen, 0.048, Vec::new(), false);
        assert!(!h.shell.is_queue_open());
        assert!(h.shell.last_queue_drawer_rect().is_none());
    }

    #[test]
    fn m3e_studio_drawer_bottom_is_flush_with_playbar_across_all_styles() {
        let mut h = TestShellHarness::new(M3eDestination::Home);
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));
        h.shell.toggle_settings();
        let mut t = 0.0;
        for style in M3ePlayerBarStyle::ALL {
            h.classic.appearance.m3e.player_bar_style = style;
            for _ in 0..80 {
                t += 0.016;
                let _ = h.step(&ctx, screen, t, Vec::new(), false);
                if !h.shell.needs_repaint() {
                    break;
                }
            }
            let drawer = h
                .shell
                .last_settings_drawer_rect()
                .expect("M3E Studio drawer rect");
            let bar = h.shell.last_mini_dock_rect().expect("Playbar rect");
            assert!(
                (bar.top() - drawer.bottom() - 8.0).abs() <= 0.5,
                "{style:?}: drawer bottom ({}) must float 8px above playbar top ({})",
                drawer.bottom(),
                bar.top()
            );
            assert!(drawer.top() >= TOP_BAR_H - 0.5);
        }

        h.shell.destination = M3eDestination::Bento;
        let _ = h.step(&ctx, screen, t + 0.016, Vec::new(), false);
        assert!(h.shell.last_mini_dock_rect().is_none());
        let drawer = h.shell.last_settings_drawer_rect().expect("Vibe Studio drawer");
        assert_eq!(screen.bottom() - drawer.bottom(), 10.0);
    }

    #[test]
    fn global_queue_drawer_and_list_end_at_the_playbar_clearances() {
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));
        let mut h = TestShellHarness::new(M3eDestination::Home);
        h.state.queue = (0..30).map(|id| sample_track(id, "Drawer clearance track")).collect();
        h.shell.toggle_queue_drawer();
        h.shell.queue_drawer_spring.snap(1.0);
        for (index, style) in M3ePlayerBarStyle::ALL.into_iter().enumerate() {
            h.classic.appearance.m3e.player_bar_style = style;
            let (frame, _) = h.step(&ctx, screen, 0.016 * (index + 1) as f64, Vec::new(), false);
            let bar = h.shell.last_mini_dock_rect().expect("Playbar");
            let drawer = h.shell.last_queue_drawer_rect().expect("Global Queue Drawer");
            assert!((bar.top() - drawer.bottom() - PLAYBAR_CONTENT_GAP_PX).abs() < 0.5, "{style:?}");
            assert_eq!(bar.center().x, screen.center().x);
            let background = h.shell.palette_cache.current().surface_container_low;
            let bottom_fades: Vec<_> = frame.shapes.iter().filter_map(|entry| match &entry.shape {
                Shape::Mesh(mesh) if mesh.vertices.len() == 14
                    && mesh.vertices[0].color == background
                    && mesh.vertices[12].color == Color32::TRANSPARENT
                    && drawer.contains_rect(mesh.calc_bounds())
                    && mesh.vertices[2].pos.y > mesh.vertices[12].pos.y =>
                {
                    Some((mesh.vertices[2].pos.y, mesh.vertices[12].pos.y))
                }
                _ => None,
            }).collect();
            let [(edge, end)] = bottom_fades.as_slice() else {
                panic!("{style:?}: expected one bottom fade in the queue drawer");
            };
            let edge = edge + 4.0;
            assert!((drawer.bottom() - edge - 12.0).abs() < 0.5, "{style:?}");
            assert!((edge - end - STUDIO_EDGE_FADE_H).abs() < 0.01, "{style:?}");
        }
    }

    #[test]
    fn page_scroll_keeps_items_opaque_and_paints_one_bottom_gradient() {
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(680.0, 500.0));
        let color = Color32::from_rgb(120, 150, 180);
        // CleanDocked keeps its single bottom edge gradient.
        let docked = M3ePlayerBarStyle::CleanDocked;
        let bottom = screen.bottom() - playbar_reserved_bottom_height(docked);
        let top = TOP_BAR_H + PLAYBAR_CONTENT_GAP_PX;
        let frame = ctx.run(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ctx| {
            egui::TopBottomPanel::top("test_top_bar").exact_height(TOP_BAR_H)
                .show_separator_line(false).frame(Frame::NONE).show(ctx, |_| {});
            egui::TopBottomPanel::bottom("test_playbar").exact_height(playbar_reserved_bottom_height(docked))
                .show_separator_line(false).frame(Frame::NONE).show(ctx, |_| {});
            egui::CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                let mut state = egui::scroll_area::State::default();
                state.offset.y = 55.0;
                state.store(ctx, ui.make_persistent_id(Id::new("test_page_scroll")));
                m3e_page_scroll(ui, "test_page_scroll", false, Color32::BLACK, docked, |ui| {
                    let (_, space) = ui.allocate_space(vec2(200.0, 900.0));
                    assert!((space.top() - top + 55.0).abs() < 0.01);
                    for y in [top + 12.0, (top + bottom) * 0.5, bottom - 12.0] {
                        let item = Rect::from_center_size(pos2(110.0, y), vec2(100.0, 40.0));
                        ui.painter().rect_filled(item, 0, color);
                        ui.painter().rect_filled(item.shrink(4.0).translate(vec2(4.0, 6.0)), 0, color);
                    }
                });
            });
        });
        let paints: Vec<_> = frame.shapes.iter().filter_map(|entry| match &entry.shape {
            Shape::Rect(rect) if rect.rect.width() == 100.0 || rect.rect.width() == 92.0 => {
                assert!((entry.clip_rect.top() - top).abs() < 0.01);
                assert!((entry.clip_rect.bottom() - bottom).abs() < 0.01);
                Some(rect.fill.a())
            }
            _ => None,
        }).collect();
        assert_eq!(paints.len(), 6);
        assert_eq!(paints, [255; 6]);
        let fades: Vec<_> = frame.shapes.iter().filter_map(|entry| match &entry.shape {
            Shape::Mesh(mesh) if mesh.vertices.len() == 14 => Some(mesh),
            _ => None,
        }).collect();
        let [fade] = fades.as_slice() else { panic!("expected one bottom gradient for CleanDocked") };
        assert!((fade.vertices[2].pos.y - (bottom - 4.0)).abs() < 0.01);
        assert!((fade.vertices[12].pos.y - (bottom - 30.0)).abs() < 0.01);
        assert_eq!(fade.vertices[0].color, Color32::BLACK);
        assert_eq!(fade.vertices[12].color, Color32::TRANSPARENT);

        // Floating styles run full-bleed with ZERO bottom opaque fade mesh.
        let floating = M3ePlayerBarStyle::FloatingPill;
        let float_frame = ctx.run(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ctx| {
            egui::TopBottomPanel::top("test_top_bar_f").exact_height(TOP_BAR_H)
                .show_separator_line(false).frame(Frame::NONE).show(ctx, |_| {});
            egui::CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                m3e_page_scroll(ui, "test_page_scroll_float", false, Color32::BLACK, floating, |ui| {
                    let _ = ui.allocate_space(vec2(200.0, 900.0));
                });
            });
        });
        let float_fades = float_frame.shapes.iter().filter(|entry| matches!(
            &entry.shape, Shape::Mesh(mesh) if mesh.vertices.len() == 14
        )).count();
        assert_eq!(float_fades, 0, "floating playbar must emit zero bottom fade strip");
    }

    #[test]
    fn volume_slider_stays_inside_right_inner_at_narrow_width_with_queue_open() {
        for width in [796.0, 960.0, 1280.0] {
            let ctx = egui::Context::default();
            crate::ui::fonts::configure_vietnamese_fonts(&ctx);
            let screen = Rect::from_min_size(Pos2::ZERO, vec2(width, 720.0));
            let mut h = TestShellHarness::new(M3eDestination::Home);
            h.classic.appearance.m3e.player_bar_style = M3ePlayerBarStyle::ExpressiveDock;
            h.state.active_track = Some(sample_track(1, "Narrow Track"));
            let _ = h.step(&ctx, screen, 0.016, Vec::new(), false);
            let closed = h.shell.last_volume_slider_rect.expect("volume with Queue closed");

            h.shell.toggle_queue_drawer();
            let _ = h.step(&ctx, screen, 0.032, Vec::new(), false);
            assert_eq!(h.shell.last_volume_slider_rect, Some(closed));
            h.shell.queue_drawer_spring.snap(1.0);
            let (frame, _) = h.step(&ctx, screen, 0.048, Vec::new(), false);
            assert!(h.shell.last_queue_drawer_rect().is_some());
            let right_inner = h.shell.last_playbar_right_inner_rect.expect("right wing");
            let volume = h.shell.last_volume_slider_rect.expect("volume with Queue open");
            assert!(right_inner.width() >= 244.0);
            assert!(right_inner.contains_rect(volume));
            assert!((volume.width() - (36.0 + 6.0 + 64.0)).abs() < 0.001, "{width}: {volume:?}");
            assert_eq!(volume, closed);
            assert!(frame.shapes.iter().any(|shape| matches!(
                &shape.shape,
                Shape::Rect(rect) if rect.rect.size() == vec2(4.0, 20.0)
                    && volume.contains_rect(rect.rect)
                    && shape.clip_rect.contains_rect(rect.rect)
            )), "volume track must paint its thumb at {width}px");

            h.shell.toggle_queue_drawer();
            let _ = h.step(&ctx, screen, 0.064, Vec::new(), false);
            assert_eq!(h.shell.last_volume_slider_rect, Some(closed));
        }
    }

    #[test]
    fn top_bar_morphs_in_edit_mode_and_active_nav_pill_expands_only_active_tab() {
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));
        let mut h = TestShellHarness::new(M3eDestination::Bento);
        let (normal_frame, _) = h.step(&ctx, screen, 0.016, Vec::new(), false);
        // Only the active tab label ("Vibe" / "Now Playing") appears in the top nav bar.
        let nav_labels: Vec<String> = normal_frame
            .shapes
            .iter()
            .filter_map(|cs| match &cs.shape {
                Shape::Text(t)
                    if t.pos.y < TOP_BAR_H
                        && M3eDestination::TOP_TABS
                            .iter()
                            .any(|d| d.label(h.classic.appearance.language) == t.galley.text()) =>
                {
                    Some(t.galley.text().to_string())
                }
                _ => None,
            })
            .collect();
        assert_eq!(nav_labels.len(), 1, "only active tab label should render, got {nav_labels:?}");

        // Enter Edit mode via top bar Edit & Pin icon button -> Top Bar morphs, Done pill appears.
        let edit_btn = h.shell.last_edit_btn_rect.expect("edit button rect").center();
        h.click(&ctx, screen, edit_btn, 0.05);
        assert!(h.shell.bento_state.edit_mode);
        let _ = h.step(&ctx, screen, 0.10, Vec::new(), false);
        let done_rect = h.shell.last_done_btn_rect.expect("morphed Top Bar Done pill must appear");
        assert!(done_rect.bottom() <= TOP_BAR_H + 0.5);
        assert!(
            ctx.memory(|m| m.area_rect(Id::new("bento_edit_toolbar")).is_none()),
            "floating bento_edit_toolbar popup must not exist"
        );

        // Clicking Done exits Edit mode cleanly.
        h.click(&ctx, screen, done_rect.center(), 0.15);
        assert!(!h.shell.bento_state.edit_mode);

        // Esc also exits Edit mode cleanly.
        h.shell.bento_state.edit_mode = true;
        let _ = h.step(&ctx, screen, 0.20, Vec::new(), false);
        let _ = h.step(
            &ctx,
            screen,
            0.25,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            false,
        );
        assert!(!h.shell.bento_state.edit_mode);
    }

    #[test]
    fn navigating_to_settings_triggers_arrive_transition() {
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));
        let mut h = TestShellHarness::new(M3eDestination::Home);
        let _ = h.step(&ctx, screen, 1.0, Vec::new(), false);
        let settings_btn = h.shell.last_settings_btn_rect.expect("settings button rect").center();
        h.click(&ctx, screen, settings_btn, 1.05);
        assert_eq!(h.shell.destination, M3eDestination::Settings);
        let _ = h.step(&ctx, screen, 1.10, Vec::new(), false);
        assert!(
            crate::ui::arrive::is_active(&ctx),
            "M3eDestination::Settings must trigger arrive float-in transition"
        );
        // Also verify hotkey entry via toggle_full_settings replays arrive float-in.
        assert!(!h.shell.toggle_full_settings(false));
        let _ = h.step(&ctx, screen, 2.0, Vec::new(), false);
        assert!(h.shell.toggle_full_settings(false));
        assert_eq!(h.shell.destination, M3eDestination::Settings);
        let _ = h.step(&ctx, screen, 2.05, Vec::new(), false);
        assert!(
            crate::ui::arrive::is_active(&ctx),
            "hotkey toggle_full_settings must trigger arrive float-in transition"
        );
    }

    #[test]
    fn playbar_thumb_hover_uses_critically_damped_spring() {
        let state = SharedPlayerBarState::default();
        assert!(
            state.thumb_hover_spring.spec.damping_ratio >= 1.0,
            "thumb hover spring must be critically damped to prevent jitter"
        );
        let a = playbar_hover_shape_for_track(Some(101));
        assert_eq!(a, playbar_hover_shape_for_track(Some(101)));
        let distinct: std::collections::HashSet<_> = (1..40_u64)
            .map(|id| playbar_hover_shape_for_track(Some(id)))
            .collect();
        assert!(distinct.len() >= 5, "expected varied expressive hover shapes, got {distinct:?}");
    }

    #[test]
    fn scrolling_explore_keeps_the_top_bar_edge_free_of_hairlines() {
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));
        let mut h = TestShellHarness::new(M3eDestination::Explore);
        h.explore_state.kind = ChartKind::Top;
        h.explore_state.pages.insert(
            (ChartKind::Top, "all-music"),
            crate::ui::state::ExploreChartPage {
                tracks: (0..40).map(|id| sample_track(id, &format!("Chart song {id}"))).collect(),
                ..Default::default()
            },
        );

        let mut time = 0.0;
        let mut first_row_visible = false;
        for _ in 0..40 {
            time += 0.05;
            let (frame, _) = h.step(&ctx, screen, time, Vec::new(), false);
            if collect_rendered_text(&frame.shapes).contains("Chart song 0") {
                first_row_visible = true;
                break;
            }
        }
        assert!(first_row_visible);
        let _ = h.step(&ctx, screen, time + 0.05, vec![
            egui::Event::PointerMoved(pos2(440.0, 400.0)),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0.0, -520.0),
                modifiers: egui::Modifiers::NONE,
            },
        ], false);
        let mut after = egui::FullOutput::default();
        time += 0.05;
        for _ in 0..20 {
            time += 0.05;
            after = h.step(&ctx, screen, time, Vec::new(), false).0;
        }
        assert!(!collect_rendered_text(&after.shapes).contains("Chart song 0"));
        fn covers_edge(shape: &Shape, screen: Rect) -> bool {
            let edge = screen.top() + TOP_BAR_H;
            match shape {
                Shape::LineSegment { points, stroke } => stroke.width == 1.0
                    && (points[0].y - edge).abs() < 1.0 && (points[1].y - edge).abs() < 1.0
                    && (points[0].x - points[1].x).abs() > screen.width() * 0.9,
                Shape::Rect(rect) => rect.fill != Color32::TRANSPARENT
                    && rect.rect.width() > screen.width() * 0.9
                    && (rect.rect.bottom() - edge).abs() < 1.0,
                Shape::Vec(shapes) => shapes.iter().any(|shape| covers_edge(shape, screen)),
                _ => false,
            }
        }
        let top_bar_edge = pos2(screen.center().x, screen.top() + TOP_BAR_H - 0.5);
        let edge_paint: Vec<_> = after.shapes.iter().filter(|entry| {
            entry.clip_rect.contains(top_bar_edge) && covers_edge(&entry.shape, screen)
        }).collect();
        assert!(edge_paint.is_empty(), "top bar edge paint: {edge_paint:?}");
    }

    #[test]
    fn playbar_mini_player_button_emits_toggle_mini_player() {
        let mut h = TestShellHarness::new(M3eDestination::Home);
        h.state.active_track = Some(sample_track(55, "Mini Entry Track"));
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));

        let (frame, _) = h.step(&ctx, screen, 0.016, Vec::new(), false);
        let right_btns = playbar_right_button_rects(&frame.shapes, &h.shell);
        assert_eq!(right_btns.len(), 3, "expected [Mini, Queue, BackToVibe]");
        assert_eq!(right_btns[0].size(), Vec2::splat(36.0));
        let mini_pt = right_btns[0].center();
        let win_out = h.click(&ctx, screen, mini_pt, 0.05);
        assert!(
            win_out.toggle_mini_player,
            "clicking Playbar Mini Player button must forward win_actions.toggle_mini_player"
        );
    }

    #[test]
    fn unified_escape_priority_chain_and_hotkey_recording_guard() {
        let esc_input = || egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0))),
            events: vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        };

        let ctx = egui::Context::default();
        let mut shell = M3eShellState::default();
        let mut account = AccountUiState {
            popover_open: true,
            manual_token_open: true,
            manual_token_input: "secret_token".into(),
            ..Default::default()
        };
        shell.focus_state.bg_popover_open = true;
        shell.settings_open = true;
        shell.focus_view_open = true;
        shell.queue_drawer_open = true;
        shell.bento_state.edit_mode = true;

        // 0) hotkey_recording blocks Escape from closing any overlay or drawer.
        shell.settings_drawer_state.recording_hotkey =
            Some(bong::config::HotkeyAction::ToggleM3eStudio);
        let mut toggle_fs = false;
        let _ = ctx.run(esc_input(), |ctx| {
            assert!(!shell.handle_escape(ctx, &mut account, true, &mut toggle_fs));
        });
        assert!(shell.settings_open && account.popover_open && !toggle_fs);
        shell.settings_drawer_state.recording_hotkey = None;

        // Open ActiveM3eMenu and simulate keyboard focus inside manual_token TextEdit.
        let menu_mem_id = Id::new(M3E_MENU_MEMORY_KEY);
        ctx.data_mut(|d| {
            d.insert_temp(
                menu_mem_id,
                ActiveM3eMenu {
                    id: Id::new("test_ctx_menu"),
                    pos: pos2(200.0, 200.0),
                },
            );
        });

        // 1) ActiveM3eMenu closes first.
        let _ = ctx.run(esc_input(), |ctx| {
            assert!(shell.handle_escape(ctx, &mut account, true, &mut toggle_fs));
        });
        assert!(ctx.data(|d| d.get_temp::<ActiveM3eMenu>(menu_mem_id)).is_none());
        assert!(account.popover_open && shell.focus_state.bg_popover_open && shell.settings_open);

        // 2) account.popover_open closes even when manual token TextEdit holds keyboard focus.
        let token_edit_id = Id::new("test_manual_token_edit");
        ctx.memory_mut(|m| m.request_focus(token_edit_id));
        let _ = ctx.run(esc_input(), |ctx| {
            // Confirm TextEdit focus does not prevent closing account popover.
            assert!(shell.handle_escape(ctx, &mut account, true, &mut toggle_fs));
        });
        assert!(!account.popover_open);
        assert!(!account.manual_token_open);
        assert!(account.manual_token_input.is_empty());
        assert!(shell.focus_state.bg_popover_open && shell.settings_open);

        // 3) focus_state.bg_popover_open closes without closing Settings, Focus View, or fullscreen.
        let _ = ctx.run(esc_input(), |ctx| {
            assert!(shell.handle_escape(ctx, &mut account, true, &mut toggle_fs));
        });
        assert!(!shell.focus_state.bg_popover_open);
        assert!(shell.settings_open && shell.focus_view_open && !toggle_fs);

        // 4) settings_open closes next.
        let _ = ctx.run(esc_input(), |ctx| {
            assert!(shell.handle_escape(ctx, &mut account, true, &mut toggle_fs));
        });
        assert!(!shell.settings_open);
        assert!(shell.focus_view_open && !toggle_fs);

        // 5) focus_view_open || window_fullscreen closes Focus and requests fullscreen exit.
        let _ = ctx.run(esc_input(), |ctx| {
            assert!(shell.handle_escape(ctx, &mut account, true, &mut toggle_fs));
        });
        assert!(!shell.focus_view_open);
        assert!(toggle_fs);
        assert!(shell.queue_drawer_open && shell.bento_state.edit_mode);

        // 6) queue_drawer_open closes next.
        toggle_fs = false;
        let _ = ctx.run(esc_input(), |ctx| {
            assert!(shell.handle_escape(ctx, &mut account, false, &mut toggle_fs));
        });
        assert!(!shell.queue_drawer_open);
        assert!(shell.bento_state.edit_mode);

        // 7) bento_state.edit_mode exits last.
        let _ = ctx.run(esc_input(), |ctx| {
            assert!(shell.handle_escape(ctx, &mut account, false, &mut toggle_fs));
        });
        assert!(!shell.bento_state.edit_mode);
    }

    #[test]
    fn narrow_playbar_below_760_keeps_all_three_right_wing_buttons_unclipped() {
        let mut h = TestShellHarness::new(M3eDestination::Home);
        h.state.active_track = Some(sample_track(77, "Narrow Bar Track"));
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(700.0, 800.0));

        let (frame, _) = h.step(&ctx, screen, 0.016, Vec::new(), false);
        let right_inner = h
            .shell
            .last_playbar_right_inner_rect
            .expect("right inner rect");
        assert!(
            right_inner.width() >= 144.0 - 0.5,
            "narrow playbar with Back-to-Vibe must reserve >= 144px, got {}",
            right_inner.width()
        );
        assert_eq!(
            playbar_right_button_rects(&frame.shapes, &h.shell).len(),
            3,
            "all 3 right-wing buttons (Mini, Queue, Back-to-Vibe) must fit unclipped at 700px"
        );
    }

    #[test]
    fn search_top_bar_randomize_starts_decor_morph_in_the_click_frame() {
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1100.0, 800.0));
        let mut h = TestShellHarness::new(M3eDestination::Search);
        h.classic.appearance.m3e.sync_decor_random = true;
        h.classic.appearance.m3e.block_decor_seed = 41;
        h.classic.appearance.m3e.block_decor_level = bong::config::M3eBlockDecorLevel::Expressive;
        h.search_state.results.top_track = Some(sample_track(808, "Top Hit Anthem"));
        h.step(&ctx, screen, 0.02, Vec::new(), false);
        let randomize = h.shell.last_randomize_btn_rect.unwrap().center();

        h.click(&ctx, screen, randomize, 0.04);
        assert_eq!(h.shell.destination, M3eDestination::Search);
        assert_eq!(h.classic.appearance.m3e.block_decor_seed, 42);
        assert_eq!(h.shell.decor_prev_seed, Some(41));
        assert_eq!(h.shell.decor_curr_seed, Some(42));
        assert_eq!(h.shell.decor_morph_spring.value, 0.0);
        assert!(h.shell.needs_repaint());

        h.step(&ctx, screen, 0.072, Vec::new(), false);
        let morph_t = h.shell.decor_morph_spring.value;
        assert!(0.0 < morph_t && morph_t < 1.0);
    }

    #[test]
    fn search_block_decor_morph_repaints_with_or_without_the_playbar() {
        // The short viewport clips the floating Playbar to an empty rectangle.
        for (height, playbar_visible) in [(800.0, true), (3.0, false)] {
            let mut h = TestShellHarness::new(M3eDestination::Search);
            h.classic.appearance.anim_speed = 0.0;
            h.classic.appearance.m3e.player_bar_style = M3ePlayerBarStyle::FloatingPill;
            h.classic.appearance.m3e.block_decor_seed = 41;
            h.search_state.results.top_track = Some(sample_track(808, "Top Hit Anthem"));
            let ctx = egui::Context::default();
            let screen = Rect::from_min_size(Pos2::ZERO, vec2(1100.0, height));

            for frame in 1..=40 {
                h.step(&ctx, screen, 0.02 * f64::from(frame), Vec::new(), false);
            }
            assert_eq!(h.shell.last_mini_dock_rect.is_some(), playbar_visible);
            assert_eq!(h.shell.decor_prev_seed, None);
            assert!(!h.shell.needs_repaint());

            h.classic.appearance.m3e.block_decor_seed = 42;
            h.step(&ctx, screen, 0.82, Vec::new(), false);
            assert_eq!(h.shell.decor_prev_seed, Some(41));
            assert_eq!(h.shell.decor_curr_seed, Some(42));
            let morph_t = h.shell.decor_morph_spring.value;
            assert!(0.0 < morph_t && morph_t < 1.0);
            assert!(h.shell.needs_repaint());

            for frame in 42..=80 {
                h.step(&ctx, screen, 0.02 * f64::from(frame), Vec::new(), false);
            }
            assert_eq!(h.shell.destination, M3eDestination::Search);
            assert_eq!(h.shell.last_mini_dock_rect.is_some(), playbar_visible);
            assert_eq!(h.shell.decor_prev_seed, None);
            assert!(h.shell.decor_morph_spring.is_settled());
            assert!(!h.shell.needs_repaint());
        }
    }

    #[test]
    fn search_top_result_decor_paints_between_card_fill_and_play_button() {
        let mut h = TestShellHarness::new(M3eDestination::Search);
        h.classic.appearance.anim_speed = 0.0;
        h.classic.appearance.m3e.block_decor_level = bong::config::M3eBlockDecorLevel::Expressive;
        h.classic.appearance.m3e.block_decor_seed = 42;
        h.search_state.results.top_track = Some(sample_track(808, "Top Hit Anthem"));
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1100.0, 800.0));
        let (frame, _) = h.step(&ctx, screen, 0.02, Vec::new(), false);
        let (play_index, play_rect) = frame
            .shapes
            .iter()
            .enumerate()
            .find_map(|(index, entry)| match &entry.shape {
                Shape::Rect(shape)
                    if shape.rect.size() == vec2(48.0, 48.0)
                        && shape.corner_radius == CornerRadius::same(24) =>
                {
                    Some((index, shape.rect))
                }
                _ => None,
            })
            .expect("Top Result Play circle");
        let card_r = card_corner_radius(&h.classic.appearance.m3e);
        let (fill_index, card_rect) = frame
            .shapes
            .iter()
            .enumerate()
            .find_map(|(index, entry)| match &entry.shape {
                Shape::Rect(shape)
                    if shape.rect.contains_rect(play_rect)
                        && shape.corner_radius == card_r
                        && shape.fill != Color32::TRANSPARENT =>
                {
                    Some((index, shape.rect))
                }
                _ => None,
            })
            .expect("Top Result rounded fill");
        let mut decor_indices = frame
            .shapes
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| match &entry.shape {
                Shape::Mesh(mesh)
                    if card_rect.contains_rect(mesh.calc_bounds())
                        && mesh.vertices.iter().any(|vertex| (1..255).contains(&vertex.color.a())) =>
                {
                    Some(index)
                }
                _ => None,
            })
            .peekable();
        assert!(decor_indices.peek().is_some(), "Top Result decor mesh");
        assert!(decor_indices.all(|index| fill_index < index && index < play_index));
    }

    #[test]
    fn search_top_result_card_click_plays_track() {
        let mut h = TestShellHarness::new(M3eDestination::Search);
        let top = sample_track(808, "Top Hit Anthem");
        h.search_state.results.top_track = Some(top.clone());
        h.search_state.results.tracks = vec![top.clone()];
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1100.0, 800.0));

        let mut frame = egui::FullOutput::default();
        for i in 0..20 {
            frame = h.step(&ctx, screen, 0.02 * (i + 1) as f64, Vec::new(), false).0;
        }
        let title_pos = frame
            .shapes
            .iter()
            .find_map(|cs| match &cs.shape {
                Shape::Text(ts) if ts.galley.text() == "Top Hit Anthem" => {
                    Some(ts.pos + ts.galley.size() * 0.5)
                }
                _ => None,
            })
            .expect("Top Result title");

        let _ = h.step(
            &ctx,
            screen,
            0.50,
            vec![
                egui::Event::PointerMoved(title_pos),
                egui::Event::PointerButton {
                    pos: title_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            false,
        );
        let (_, out) = h.step(
            &ctx,
            screen,
            0.52,
            vec![
                egui::Event::PointerMoved(title_pos),
                egui::Event::PointerButton {
                    pos: title_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            false,
        );
        let (queued, idx) = out
            .view_actions
            .set_queue_and_play
            .expect("clicking Top Result card body must trigger set_queue_and_play");
        assert_eq!(idx, 0);
        assert_eq!(queued.len(), 1);
        assert_eq!(queued[0].id, 808);
    }

    #[test]
    fn search_top_result_play_keeps_its_hitbox_with_the_queue_open() {
        let mut h = TestShellHarness::new(M3eDestination::Search);
        h.classic.appearance.language = AppLanguage::Vi;
        let mut top = sample_track(808, &"Long title ".repeat(30));
        top.artist = "Long artist name ".repeat(30);
        h.search_state.results.top_track = Some(top);
        h.shell.toggle_queue_drawer();
        h.shell.queue_drawer_spring.snap(1.0);
        let ctx = egui::Context::default();
        crate::ui::fonts::configure_vietnamese_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(860.0, 800.0));
        let mut frame = egui::FullOutput::default();
        for i in 0..20 {
            frame = h.step(&ctx, screen, 0.02 * (i + 1) as f64, Vec::new(), false).0;
        }
        let play = frame.shapes.iter().find_map(|entry| match &entry.shape {
            Shape::Rect(shape) if shape.rect.size() == vec2(48.0, 48.0) => Some(shape.rect),
            _ => None,
        }).expect("top result Play icon button");
        let pos = play.center();
        let cover = frame.shapes.iter().find_map(|entry| match &entry.shape {
            Shape::Rect(shape) if shape.rect.size() == vec2(64.0, 64.0) => Some(shape.rect),
            _ => None,
        }).expect("top result cover");
        assert!((play.center().y - cover.center().y).abs() <= 0.5);
        for prefix in ["Long title", "Long artist"] {
            let (text, clip) = frame.shapes.iter().find_map(|entry| match &entry.shape {
                Shape::Text(text) if text.galley.text().starts_with(prefix) => {
                    Some((text, entry.clip_rect))
                }
                _ => None,
            }).expect("top result text");
            assert!(text.galley.elided);
            assert!(clip.right() <= play.left() - 16.0);
        }

        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let (hovered, _) = h.step(&ctx, screen, 0.50, vec![egui::Event::PointerMoved(pos)], false);
        assert_eq!(hovered.platform_output.cursor_icon, CursorIcon::PointingHand);
        let _ = h.step(&ctx, screen, 0.52, vec![button(true)], false);
        let (_, out) = h.step(&ctx, screen, 0.54, vec![button(false)], false);
        let (queued, index) = out.view_actions.set_queue_and_play.expect("Play click");
        assert_eq!(index, 0);
        assert_eq!(queued.len(), 1);
        assert_eq!(queued[0].id, 808);
        assert!(h.row_drag.is_none());
    }
}
