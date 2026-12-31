use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bong::downloads::DownloadEvent;
use bong::models::{
    AccountProfile, ArtistSummary, ChartKind, CrossfadeStyle, DownloadedTrack, EXPLORE_GENRES,
    EXPLORE_VIBES, ExploreGenre, ExploreVibe, FeedItem, MixedSelection, PlayHistoryEntry,
    PlaylistSummary, Track, UnifiedSearchResults,
};
use winit::window::ResizeDirection;

pub const SEARCH_DEBOUNCE_MS: u64 = 180;
pub const TOAST_DURATION: Duration = Duration::from_millis(4500);
pub const EXPLORE_PAGE_CACHE_CAP: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavDestination {
    Home,
    Explore,
    Feed,
    Search,
    Library,
    Settings,
    Artist,
}

impl NavDestination {
    /// Returns a distinct vertical `ScrollArea` salt per tab so scrolling in one tab
    /// never leaks into or shifts another tab.
    pub fn scroll_id_salt(self) -> &'static str {
        match self {
            Self::Home => "bong_tab_home_scroll",
            Self::Explore => "bong_tab_explore_scroll",
            Self::Feed => "bong_tab_feed_scroll",
            Self::Search => "bong_tab_search_scroll",
            Self::Library => "bong_tab_library_scroll",
            Self::Settings => "bong_tab_settings_scroll",
            Self::Artist => "bong_tab_artist_scroll",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibrarySubTab {
    History,
    Liked,
    Playlists,
    Followings,
    Downloads,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum TrackDownloadStatus {
    #[default]
    NotDownloaded,
    Queued,
    Downloading {
        progress: f32,
    },
    Downloaded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadMenuAction {
    Download,
    Cancel,
    Remove,
    Reveal,
}

#[derive(Debug, Clone)]
pub struct ActiveDownloadInfo {
    pub track: Track,
    pub bytes_downloaded: u64,
    pub total_bytes: Option<u64>,
    pub progress: f32,
    pub started: bool,
}

#[derive(Debug, Clone, Default)]
pub struct DownloadsUiState {
    pub items: Vec<DownloadedTrack>,
    pub active: Vec<ActiveDownloadInfo>,
    pub status_map: Arc<HashMap<u64, TrackDownloadStatus>>,
    pub total_bytes: u64,
    pub downloads_dir: PathBuf,
    pub filter_query: String,
    pub confirm_clear_all: bool,
}

impl DownloadsUiState {
    pub fn set_items(&mut self, items: Vec<DownloadedTrack>) {
        self.items = items;
        self.rebuild_status_map();
    }

    pub fn rebuild_status_map(&mut self) {
        let mut map = HashMap::with_capacity(self.items.len() + self.active.len());
        let mut total = 0u64;
        for item in &self.items {
            total = total.saturating_add(item.file_bytes);
            map.insert(item.track_id, TrackDownloadStatus::Downloaded);
        }
        for job in &self.active {
            let st = if job.started {
                TrackDownloadStatus::Downloading {
                    progress: job.progress,
                }
            } else {
                TrackDownloadStatus::Queued
            };
            map.insert(job.track.id, st);
        }
        self.total_bytes = total;
        self.status_map = Arc::new(map);
    }

    pub fn status_of(&self, track_id: u64) -> TrackDownloadStatus {
        self.status_map
            .get(&track_id)
            .copied()
            .unwrap_or(TrackDownloadStatus::NotDownloaded)
    }

    pub fn apply_event(&mut self, ev: &DownloadEvent) {
        match ev {
            DownloadEvent::Queued { track } => {
                if !self.active.iter().any(|j| j.track.id == track.id) {
                    self.active.push(ActiveDownloadInfo {
                        track: track.clone(),
                        bytes_downloaded: 0,
                        total_bytes: None,
                        progress: 0.0,
                        started: false,
                    });
                    self.rebuild_status_map();
                }
            }
            DownloadEvent::Progress {
                track_id,
                bytes_downloaded,
                total_bytes,
                progress,
            } => {
                if let Some(job) = self.active.iter_mut().find(|j| j.track.id == *track_id) {
                    job.bytes_downloaded = *bytes_downloaded;
                    job.total_bytes = *total_bytes;
                    job.progress = progress.clamp(0.0, 1.0);
                    job.started = true;
                    self.rebuild_status_map();
                }
            }
            DownloadEvent::Completed { item } => {
                self.active.retain(|j| j.track.id != item.track_id);
                self.items.retain(|i| i.track_id != item.track_id);
                self.items.insert(0, item.clone());
                self.rebuild_status_map();
            }
            DownloadEvent::Failed { track_id, .. } | DownloadEvent::Cancelled { track_id } => {
                self.active.retain(|j| j.track.id != *track_id);
                self.rebuild_status_map();
            }
            DownloadEvent::Removed { track_id } => {
                self.active.retain(|j| j.track.id != *track_id);
                self.items.retain(|i| i.track_id != *track_id);
                self.rebuild_status_map();
            }
            DownloadEvent::ClearedAll { .. } => {
                self.active.clear();
                self.items.clear();
                self.confirm_clear_all = false;
                self.rebuild_status_map();
            }
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SettingsTab {
    #[default]
    Appearance,
    Audio,
    Equalizer,
    System,
}

impl SettingsTab {
    pub const ALL: [Self; 4] = [Self::Appearance, Self::Audio, Self::Equalizer, Self::System];
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SearchTab {
    #[default]
    All,
    Tracks,
    Playlists,
    Artists,
}

impl SearchTab {
    pub const ALL: [Self; 4] = [Self::All, Self::Tracks, Self::Playlists, Self::Artists];
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ArtistSubTab {
    #[default]
    TopTracks,
    LatestTracks,
    Playlists,
    Reposts,
}

impl ArtistSubTab {
    pub const ALL: [Self; 4] = [
        Self::TopTracks,
        Self::LatestTracks,
        Self::Playlists,
        Self::Reposts,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::TopTracks => "Nổi bật",
            Self::LatestTracks => "Mới nhất",
            Self::Playlists => "Playlist & Album",
            Self::Reposts => "Reposts",
        }
    }
}

#[derive(Debug, Clone)]
pub struct PagedListState<T> {
    pub items: Vec<T>,
    pub next_href: Option<String>,
    pub loaded: bool,
    pub loading: bool,
    pub loading_more: bool,
}

impl<T> Default for PagedListState<T> {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            next_href: None,
            loaded: false,
            loading: false,
            loading_more: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct FeedState {
    pub items: Vec<FeedItem>,
    pub next_href: Option<String>,
    pub show_reposts: bool,
    pub loaded: bool,
    pub loading: bool,
    pub loading_more: bool,
    pub error_msg: Option<String>,
    pub request_gen: u64,
}

impl Default for FeedState {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            next_href: None,
            show_reposts: true,
            loaded: false,
            loading: false,
            loading_more: false,
            error_msg: None,
            request_gen: 0,
        }
    }
}

impl FeedState {
    pub fn visible_items(&self) -> Vec<&FeedItem> {
        self.items
            .iter()
            .filter(|item| self.show_reposts || !item.is_repost)
            .collect()
    }

    pub fn is_loading_any(&self) -> bool {
        self.loading || self.loading_more
    }

    pub fn reset(&mut self) {
        self.items.clear();
        self.next_href = None;
        self.loaded = false;
        self.loading = false;
        self.loading_more = false;
        self.error_msg = None;
        self.request_gen = self.request_gen.wrapping_add(1);
    }
}

#[derive(Default)]
pub struct AccountUiState {
    pub profile: Option<AccountProfile>,
    pub is_signing_in: bool,
    pub is_loading_profile: bool,
    pub is_syncing: bool,
    pub popover_open: bool,
    pub manual_token_open: bool,
    pub manual_token_input: String,
    pub status_error: Option<String>,
    pub likes_next_href: Option<String>,
    pub likes_loading: bool,
    pub likes_loading_more: bool,
    pub playlists: PagedListState<PlaylistSummary>,
    pub followings: PagedListState<ArtistSummary>,
}

impl AccountUiState {
    pub fn is_signed_in(&self) -> bool {
        self.profile.is_some()
    }

    pub fn is_busy(&self) -> bool {
        self.is_loading_profile
            || self.is_syncing
            || self.likes_loading
            || self.likes_loading_more
            || self.playlists.loading
            || self.playlists.loading_more
            || self.followings.loading
            || self.followings.loading_more
    }

    pub fn clear_session(&mut self) {
        self.profile = None;
        self.is_signing_in = false;
        self.is_loading_profile = false;
        self.is_syncing = false;
        self.manual_token_input.clear();
        self.status_error = None;
        self.likes_next_href = None;
        self.likes_loading = false;
        self.likes_loading_more = false;
        self.playlists = PagedListState::default();
        self.followings = PagedListState::default();
    }
}

#[derive(Debug, Clone, Default)]
pub struct HomeFeedState {
    pub quick_picks: Vec<Track>,
    pub mixed_selections: Vec<MixedSelection>,
    pub artist_picks: Vec<Track>,
    pub artist_pick_names: Vec<String>,
    pub is_loading: bool,
    pub last_fetched_at: Option<Instant>,
    pub last_attempted_at: Option<Instant>,
    pub error_msg: Option<String>,
    pub request_gen: u64,
}

impl HomeFeedState {
    pub fn is_fresh(&self, now: Instant, ttl: Duration) -> bool {
        self.last_fetched_at
            .is_some_and(|at| now.saturating_duration_since(at) < ttl)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetailKindKey {
    None,
    Artist(u64),
    Playlist(u64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ViewKey {
    pub nav: NavDestination,
    pub library_subtab: LibrarySubTab,
    pub settings_tab: SettingsTab,
    pub explore_kind: ChartKind,
    pub explore_genre: &'static str,
    pub explore_vibe: &'static str,
    pub search_tab: SearchTab,
    pub artist_tab: ArtistSubTab,
    pub detail: DetailKindKey,
    pub search_gen: u64,
}

/// Reserved empty slot anchors for the next mini-wave Living Cloud Mascot Engine.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct MascotSlots {
    pub top_left_rect: Option<egui::Rect>,
    pub above_player_rect: Option<egui::Rect>,
}

#[derive(Debug, Default)]
pub struct WindowActions {
    pub start_drag: bool,
    pub toggle_maximize: bool,
    pub toggle_fullscreen: bool,
    pub minimize: bool,
    pub close: bool,
    pub toggle_mini_player: bool,
    pub start_resize: Option<ResizeDirection>,
}

#[derive(Default)]
pub struct SearchBarState {
    pub query_input: String,
    pub suggestions: Vec<String>,
    pub suggestions_open: bool,
    pub suggestion_selected: Option<usize>,
    pub suggest_gen: u64,
    pub last_typed_at: Option<Instant>,
    pub pending_suggest_query: Option<String>,
    pub focus_requested: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchBarAction {
    None,
    SubmitQuery(String),
}

pub fn looks_like_soundcloud_url(input: &str) -> bool {
    let lower = input.to_ascii_lowercase();
    lower.starts_with("https://soundcloud.com/")
        || lower.starts_with("http://soundcloud.com/")
        || lower.starts_with("https://on.soundcloud.com/")
        || lower.starts_with("https://m.soundcloud.com/")
}

#[derive(Debug, Default)]
pub struct SearchState {
    pub last_query: String,
    pub active_tab: SearchTab,
    pub results: UnifiedSearchResults,
    pub tracks_next_href: Option<String>,
    pub playlists_next_href: Option<String>,
    pub artists_next_href: Option<String>,
    pub tracks_loaded: bool,
    pub playlists_loaded: bool,
    pub artists_loaded: bool,
    pub tab_loading: Option<SearchTab>,
    pub loading_more_tab: Option<SearchTab>,
    pub request_gen: u64,
}

impl SearchState {
    pub fn start_new_query(&mut self, query: &str) -> u64 {
        self.request_gen = self.request_gen.wrapping_add(1);
        self.last_query = query.to_string();
        self.results = UnifiedSearchResults::default();
        self.tracks_next_href = None;
        self.playlists_next_href = None;
        self.artists_next_href = None;
        self.tracks_loaded = false;
        self.playlists_loaded = false;
        self.artists_loaded = false;
        self.tab_loading = None;
        self.loading_more_tab = None;
        self.request_gen
    }

    pub fn active_next_href(&self) -> Option<&str> {
        match self.active_tab {
            SearchTab::All | SearchTab::Tracks => self.tracks_next_href.as_deref(),
            SearchTab::Playlists => self.playlists_next_href.as_deref(),
            SearchTab::Artists => self.artists_next_href.as_deref(),
        }
    }

    pub fn is_loading_any(&self) -> bool {
        self.tab_loading.is_some() || self.loading_more_tab.is_some()
    }
}

#[derive(Debug, Clone)]
pub struct ArtistPageState {
    pub artist: ArtistSummary,
    pub bio: Option<String>,
    pub active_tab: ArtistSubTab,
    pub top_tracks: PagedListState<Track>,
    pub latest_tracks: PagedListState<Track>,
    pub playlists: PagedListState<PlaylistSummary>,
    pub reposts: PagedListState<Track>,
    pub is_profile_loading: bool,
    pub error_msg: Option<String>,
    pub previous_nav: NavDestination,
    pub request_gen: u64,
}

impl ArtistPageState {
    pub fn active_tracks(&self) -> &[Track] {
        match self.active_tab {
            ArtistSubTab::TopTracks | ArtistSubTab::Playlists => &self.top_tracks.items,
            ArtistSubTab::LatestTracks => &self.latest_tracks.items,
            ArtistSubTab::Reposts => &self.reposts.items,
        }
    }

    pub fn is_loading_any(&self) -> bool {
        self.is_profile_loading
            || self.top_tracks.loading
            || self.top_tracks.loading_more
            || self.latest_tracks.loading
            || self.latest_tracks.loading_more
            || self.playlists.loading
            || self.playlists.loading_more
            || self.reposts.loading
            || self.reposts.loading_more
    }
}

#[derive(Debug, Clone)]
pub struct PlaylistPageState {
    pub playlist: PlaylistSummary,
    pub slots: Vec<Result<Track, u64>>,
    pub tracks: Vec<Track>,
    pub hydrated_map: HashMap<u64, Track>,
    pub total_expected: usize,
    pub hydrated_count: usize,
    pub is_initial_loading: bool,
    pub is_hydrating_more: bool,
    pub error_msg: Option<String>,
    pub previous_nav: NavDestination,
    pub request_gen: u64,
}

impl PlaylistPageState {
    pub fn total_duration_ms(&self) -> u64 {
        self.tracks.iter().map(|t| t.duration_ms).sum()
    }

    pub fn is_loading_any(&self) -> bool {
        self.is_initial_loading || self.is_hydrating_more
    }

    /// Drops `hydrated_map` and `slots` once hydration has merged into `tracks` so cached
    /// playlists do not hold 2x-3x duplicate `Track` allocations.
    pub fn deduplicate_hydrated(&mut self) {
        self.hydrated_map = HashMap::new();
        self.slots = Vec::new();
    }
}

#[derive(Debug, Clone, Default)]
pub struct ExploreChartPage {
    pub tracks: Vec<Track>,
    pub next_href: Option<String>,
    pub fetched_at: Option<Instant>,
    pub is_loading_more: bool,
}

#[derive(Debug)]
pub struct ExploreState {
    pub kind: ChartKind,
    pub selected_genre_id: &'static str,
    pub pages: HashMap<(ChartKind, &'static str), ExploreChartPage>,
    pub pages_order: VecDeque<(ChartKind, &'static str)>,
    pub loading_key: Option<(ChartKind, &'static str)>,
    pub request_gen: u64,
    pub selected_vibe_id: &'static str,
    pub tracks_by_vibe: HashMap<&'static str, Vec<Track>>,
    pub loading_vibe: Option<&'static str>,
    pub vibe_request_gen: u64,
    pub vibe_error_msg: Option<String>,
    pub error_msg: Option<String>,
}

impl Default for ExploreState {
    fn default() -> Self {
        Self {
            kind: ChartKind::Top,
            selected_genre_id: EXPLORE_GENRES[0].id,
            pages: HashMap::new(),
            pages_order: VecDeque::new(),
            loading_key: None,
            request_gen: 0,
            selected_vibe_id: EXPLORE_VIBES[0].id,
            tracks_by_vibe: HashMap::new(),
            loading_vibe: None,
            vibe_request_gen: 0,
            vibe_error_msg: None,
            error_msg: None,
        }
    }
}

impl ExploreState {
    pub fn touch_page(&mut self, key: (ChartKind, &'static str)) {
        if self.pages.contains_key(&key) {
            self.pages_order.retain(|k| *k != key);
            self.pages_order.push_back(key);
        }
    }

    pub fn insert_page(&mut self, key: (ChartKind, &'static str), page: ExploreChartPage) {
        if self.pages.contains_key(&key) {
            self.pages_order.retain(|k| *k != key);
        } else if self.pages_order.len() >= EXPLORE_PAGE_CACHE_CAP {
            if let Some(oldest) = self.pages_order.pop_front() {
                self.pages.remove(&oldest);
            }
        }
        self.pages_order.push_back(key);
        self.pages.insert(key, page);
    }

    pub fn trim_inactive_pages(&mut self, active_key: Option<(ChartKind, &'static str)>) {
        match active_key {
            Some(keep) => {
                self.pages.retain(|k, _| *k == keep);
                self.pages_order.retain(|k| *k == keep);
            }
            None => {
                self.pages.clear();
                self.pages_order.clear();
            }
        }
        self.pages.shrink_to_fit();
        self.pages_order.shrink_to_fit();
        self.tracks_by_vibe.clear();
        self.tracks_by_vibe.shrink_to_fit();
    }
    pub fn selected_genre(&self) -> &'static ExploreGenre {
        EXPLORE_GENRES
            .iter()
            .find(|g| g.id == self.selected_genre_id)
            .unwrap_or(&EXPLORE_GENRES[0])
    }

    pub fn selected_vibe(&self) -> &'static ExploreVibe {
        EXPLORE_VIBES
            .iter()
            .find(|v| v.id == self.selected_vibe_id)
            .unwrap_or(&EXPLORE_VIBES[0])
    }

    pub fn current_page(&self) -> Option<&ExploreChartPage> {
        self.pages.get(&(self.kind, self.selected_genre_id))
    }

    pub fn current_tracks(&self) -> &[Track] {
        if let Some(page) = self.pages.get(&(self.kind, self.selected_genre_id)) {
            &page.tracks
        } else {
            self.tracks_by_vibe
                .get(self.selected_vibe_id)
                .map_or(&[], Vec::as_slice)
        }
    }

    pub fn is_loading_current(&self) -> bool {
        self.loading_key == Some((self.kind, self.selected_genre_id))
            || self.loading_vibe == Some(self.selected_vibe_id)
    }

    pub fn is_loading_any(&self) -> bool {
        self.loading_key.is_some()
            || self.loading_vibe.is_some()
            || self.pages.values().any(|p| p.is_loading_more)
    }
}

#[derive(Debug, Default)]
pub struct SeekLatchState {
    pub seek_drag_ms: Option<u64>,
    pub wheel_target_ms: Option<u64>,
    pub pending_seek: Option<(u64, Instant)>,
    pub pending_seek_gen: u64,
    pub last_seek_track_id: Option<u64>,
    pub last_seek_prefetch: Option<(u64, Instant)>,
    pub pending_key_seek: Option<(u64, Instant)>,
}

impl SeekLatchState {
    pub fn clear(&mut self) {
        self.seek_drag_ms = None;
        self.wheel_target_ms = None;
        self.pending_seek = None;
        self.pending_seek_gen = 0;
        self.last_seek_prefetch = None;
        self.pending_key_seek = None;
    }
}

#[derive(Debug, Default)]
pub struct PlayerBarActions {
    pub toggle_pause: bool,
    pub prev: bool,
    pub next: bool,
    pub toggle_shuffle: bool,
    pub cycle_repeat: bool,
    pub seek_commit_ms: Option<u64>,
    pub seek_preview_ms: Option<u64>,
    pub set_volume: Option<f32>,
    pub toggle_like_track: Option<Track>,
    pub open_artist: Option<(String, String)>,
    pub copy_url: Option<String>,
    pub open_external_url: Option<String>,
    pub toggle_queue_drawer: bool,
    pub toggle_now_playing: bool,
    pub toggle_mini_player: bool,
    pub download_track: Option<Track>,
    pub cancel_download: Option<u64>,
    pub remove_download: Option<u64>,
    pub reveal_download: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToastUndoAction {
    RestoreLike { track: Track, was_liked: bool },
    RestoreQueueTrack { index: usize, track: Track },
}

#[derive(Debug, Default)]
pub struct ToastState {
    pub message: Option<String>,
    pub undo: Option<ToastUndoAction>,
    pub expires_at: Option<Instant>,
    /// Active download shown in the toast: (track_id, 0..=1). Keeps the toast visible.
    pub download: Option<(u64, f32)>,
}

impl ToastState {
    pub fn show_download_lang(
        &mut self,
        lang: bong::config::AppLanguage,
        track_id: u64,
        title: &str,
        progress: f32,
        now: Instant,
    ) {
        let p = progress.clamp(0.0, 1.0);
        let prefix = crate::ui::i18n::tr(lang, "Đang tải", "Downloading");
        self.show(
            format!("{prefix} {}% · {title}", (p * 100.0).round() as u32),
            None,
            now,
        );
        self.download = Some((track_id, p));
    }

    #[cfg(test)]
    pub fn show_download(&mut self, track_id: u64, title: &str, progress: f32, now: Instant) {
        self.show_download_lang(bong::config::AppLanguage::Vi, track_id, title, progress, now);
    }

    pub fn show(
        &mut self,
        message: impl Into<String>,
        undo: Option<ToastUndoAction>,
        now: Instant,
    ) {
        self.message = Some(message.into());
        self.undo = undo;
        self.download = None;
        self.expires_at = Some(now + TOAST_DURATION);
    }

    pub fn clear(&mut self) {
        self.message = None;
        self.undo = None;
        self.expires_at = None;
        self.download = None;
    }

    pub fn is_visible(&self, now: Instant) -> bool {
        self.message.is_some() && (self.download.is_some() || self.expires_at.is_some_and(|exp| exp > now))
    }

    pub fn remaining(&self, now: Instant) -> Option<Duration> {
        self.message.as_ref()?;
        self.expires_at
            .and_then(|exp| (exp > now).then(|| exp.duration_since(now)))
    }
}

#[derive(Debug, Default)]
pub struct ViewsActions {
    pub set_queue_and_play: Option<(Vec<Track>, usize)>,
    pub play_next: Option<Track>,
    pub enqueue: Option<Track>,
    pub copy_url: Option<String>,
    pub toggle_like: Option<Track>,
    pub play_queue_index: Option<usize>,
    pub remove_queue_index: Option<usize>,
    pub reorder_queue: Option<(usize, usize, u64)>,
    pub insert_queue_at: Option<(usize, Track)>,
    pub clear_queue: bool,
    pub clear_cache: bool,
    pub play_history_entry: Option<PlayHistoryEntry>,
    pub refresh_history: bool,
    pub switch_library_subtab: Option<LibrarySubTab>,
    pub select_explore_vibe: Option<&'static str>,
    pub select_explore_kind: Option<ChartKind>,
    pub select_explore_genre: Option<&'static str>,
    pub load_more_explore: bool,
    pub select_search_tab: Option<SearchTab>,
    pub load_more_search: Option<SearchTab>,
    pub select_artist_tab: Option<ArtistSubTab>,
    pub load_more_artist_tab: Option<ArtistSubTab>,
    pub clear_error: bool,
    pub set_crossfade_ms: Option<u32>,
    pub set_crossfade_style: Option<CrossfadeStyle>,
    pub set_volume: Option<f32>,
    pub set_auto_radio_enabled: Option<bool>,
    pub set_instant_pause: Option<bool>,
    pub save_dsp_config: bool,
    pub go_search: bool,
    pub open_artist_detail: Option<ArtistSummary>,
    pub open_artist_by_name: Option<(String, String)>,
    pub open_playlist_detail: Option<PlaylistSummary>,
    pub play_playlist: Option<PlaylistSummary>,
    pub close_playlist_page: bool,
    pub close_search_detail: bool,
    pub close_artist_page: bool,
    pub enqueue_all: Option<Vec<Track>>,
    pub reload_page: bool,
    pub toggle_pause: bool,
    pub prev: bool,
    pub next: bool,
    pub download_track: Option<Track>,
    pub cancel_download: Option<u64>,
    pub cancel_all_downloads: bool,
    pub remove_download: Option<u64>,
    pub reveal_download: Option<u64>,
    pub download_playlist_tracks: Option<(String, Vec<Track>)>,
    pub open_downloads_dir: bool,
    pub clear_all_downloads: bool,
    pub start_signin_webview: bool,
    pub submit_manual_token: Option<String>,
    pub sign_out: bool,
    pub sync_account: bool,
    pub open_my_profile: bool,
    pub toggle_feed_reposts: bool,
    pub load_more_feed: bool,
    pub load_more_my_likes: bool,
    pub load_more_my_playlists: bool,
    pub load_more_my_followings: bool,
}

/// Formats a millisecond duration as `MM:SS` (`< 1h`) or `H:MM:SS` (`>= 1h`).
pub fn format_duration_ms(ms: u64) -> String {
    let total_secs = ms / 1000;
    let hours = total_secs / 3600;
    let mins = (total_secs % 3600) / 60;
    let secs = total_secs % 60;
    if hours > 0 {
        format!("{hours}:{mins:02}:{secs:02}")
    } else {
        format!("{mins:02}:{secs:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::{ExploreState, SearchState, format_duration_ms};

    #[test]
    fn format_duration_ms_handles_minutes_and_hours() {
        assert_eq!(format_duration_ms(0), "00:00");
        assert_eq!(format_duration_ms(999), "00:00");
        assert_eq!(format_duration_ms(366_000), "06:06");
        assert_eq!(format_duration_ms(3_599_000), "59:59");
        assert_eq!(format_duration_ms(3_599_999), "59:59");
        assert_eq!(format_duration_ms(3_600_000), "1:00:00");
        assert_eq!(format_duration_ms(5_825_000), "1:37:05");
        assert_eq!(format_duration_ms(11_888_000), "3:18:08");
        assert_eq!(format_duration_ms(36_000_000), "10:00:00");
    }

    #[test]
    fn search_state_and_explore_state_lifecycles_work() {
        let mut search = SearchState::default();
        let g1 = search.start_new_query("sơn tùng");
        assert_eq!(search.last_query, "sơn tùng");
        let g2 = search.start_new_query("đen vâu");
        assert!(g2 > g1);
        assert!(search.results.tracks.is_empty());

        let explore = ExploreState::default();
        assert_eq!(explore.selected_genre().id, bong::models::EXPLORE_GENRES[0].id);
        assert_eq!(explore.selected_vibe().id, bong::models::EXPLORE_VIBES[0].id);
        assert!(explore.current_tracks().is_empty());
    }
}
