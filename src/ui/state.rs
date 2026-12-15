use std::collections::HashMap;
use std::time::{Duration, Instant};

use bong::models::{
    ArtistSummary, CrossfadeStyle, EXPLORE_VIBES, ExploreVibe, PlayHistoryEntry, PlaylistSummary,
    Track, UnifiedSearchResults,
};
use winit::window::ResizeDirection;

pub const SEARCH_DEBOUNCE_MS: u64 = 180;
pub const TOAST_DURATION: Duration = Duration::from_millis(4500);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavDestination {
    Home,
    Explore,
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

    pub fn label(self) -> &'static str {
        match self {
            Self::Appearance => "Giao diện",
            Self::Audio => "Âm thanh",
            Self::Equalizer => "Equalizer",
            Self::System => "Hệ thống",
        }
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
    pub explore_vibe: &'static str,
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

#[derive(Debug, Clone)]
pub enum SearchDetailView {
    Playlist {
        playlist: PlaylistSummary,
        tracks: Vec<Track>,
        is_loading: bool,
    },
}

#[derive(Debug, Default)]
pub struct SearchState {
    pub last_query: String,
    pub results: UnifiedSearchResults,
    pub detail: Option<SearchDetailView>,
    pub request_gen: u64,
}

impl SearchState {
    pub fn start_new_query(&mut self, query: &str) -> u64 {
        self.request_gen = self.request_gen.wrapping_add(1);
        self.last_query = query.to_string();
        self.results = UnifiedSearchResults::default();
        self.detail = None;
        self.request_gen
    }

    pub fn open_playlist(&mut self, playlist: PlaylistSummary) -> u64 {
        self.request_gen = self.request_gen.wrapping_add(1);
        self.detail = Some(SearchDetailView::Playlist {
            playlist,
            tracks: Vec::new(),
            is_loading: true,
        });
        self.request_gen
    }

    pub fn close_detail(&mut self) -> u64 {
        self.request_gen = self.request_gen.wrapping_add(1);
        self.detail = None;
        self.request_gen
    }
}

#[derive(Debug, Clone)]
pub struct ArtistPageState {
    pub artist: ArtistSummary,
    pub tracks: Vec<Track>,
    pub is_loading: bool,
    pub error_msg: Option<String>,
    pub previous_nav: NavDestination,
    pub request_gen: u64,
}

#[derive(Debug)]
pub struct ExploreState {
    pub selected_vibe_id: &'static str,
    pub tracks_by_vibe: HashMap<&'static str, Vec<Track>>,
    pub loading_vibe: Option<&'static str>,
    pub error_msg: Option<String>,
}

impl Default for ExploreState {
    fn default() -> Self {
        Self {
            selected_vibe_id: EXPLORE_VIBES[0].id,
            tracks_by_vibe: HashMap::new(),
            loading_vibe: None,
            error_msg: None,
        }
    }
}

impl ExploreState {
    pub fn selected_vibe(&self) -> &'static ExploreVibe {
        EXPLORE_VIBES
            .iter()
            .find(|v| v.id == self.selected_vibe_id)
            .unwrap_or(&EXPLORE_VIBES[0])
    }

    pub fn current_tracks(&self) -> &[Track] {
        self.tracks_by_vibe
            .get(self.selected_vibe_id)
            .map_or(&[], Vec::as_slice)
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
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToastUndoAction {
    RestoreLike { track: Track, was_liked: bool },
}

#[derive(Debug, Default)]
pub struct ToastState {
    pub message: Option<String>,
    pub undo: Option<ToastUndoAction>,
    pub expires_at: Option<Instant>,
}

impl ToastState {
    pub fn show(
        &mut self,
        message: impl Into<String>,
        undo: Option<ToastUndoAction>,
        now: Instant,
    ) {
        self.message = Some(message.into());
        self.undo = undo;
        self.expires_at = Some(now + TOAST_DURATION);
    }

    pub fn clear(&mut self) {
        self.message = None;
        self.undo = None;
        self.expires_at = None;
    }

    pub fn is_visible(&self, now: Instant) -> bool {
        self.message.is_some() && self.expires_at.is_some_and(|exp| exp > now)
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
    pub close_search_detail: bool,
    pub close_artist_page: bool,
    pub reload_page: bool,
    pub toggle_pause: bool,
    pub prev: bool,
    pub next: bool,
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
        assert_eq!(explore.selected_vibe().id, bong::models::EXPLORE_VIBES[0].id);
        assert!(explore.current_tracks().is_empty());
    }
}
