use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use tokio::sync::mpsc as tokio_mpsc;

use bong::audio::{AudioEngine, AudioState, ProcessMemoryMb, read_process_memory_mb};
use bong::auth::{SecretToken, SignInResult};
use bong::db::Db;
use bong::downloads::{DownloadEvent, DownloadManager};
use bong::models::{
    AccountProfile, ArtistSummary, ChartKind, EXPLORE_GENRES, FeedItem, MixedSelection, PagedResult,
    PlayHistoryEntry, PlaylistRawLoad, PlaylistSummary, RepeatMode, ResolvedResource, Track,
    UnifiedSearchResults,
};
use bong::sc_api::{
    HYDRATE_BATCH_SIZE, ScClient, ScError, is_playable_track, merge_hydrated_playlist_tracks,
};
use futures_util::stream::{self as fut_stream, StreamExt};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use souvlaki::{
    MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig,
    SeekDirection,
};
use tokio_util::sync::CancellationToken;

use crate::cache;
use crate::ui::artwork::ArtworkCache;
use crate::ui::classic::now_playing::NpTab;
#[cfg(test)]
use crate::ui::classic::theme::BongTheme;
use crate::ui::classic::theme::ThemePreset;
use crate::ui::classic::widgets::{close_active_row_menu, equalizer_shown, skeleton_shown};
use crate::ui::classic::{ClassicFrameInput, ClassicShell, arrive};
use crate::ui::row_drag::RowDrag;
use crate::ui::seek_wheel::SeekWheel;
use crate::ui::state::{
    AccountUiState, ArtistPageState, ArtistSubTab, DetailKindKey, DownloadsUiState, ExploreChartPage,
    ExploreState, FeedState, HomeFeedState, LibrarySubTab, NavDestination, PagedListState,
    PlayerBarActions, PlaylistPageState, SEARCH_DEBOUNCE_MS, SearchState, SearchTab, ToastUndoAction,
    ViewKey, ViewsActions, WindowActions, looks_like_soundcloud_url,
};
use crate::ui::volume_wheel::{self, VolumeWheel};
use crate::ui::wallpaper::WallpaperBackdrop;
use crate::ui::UiShell;

const SHORTCUT_SEEK_STEP_MS: u64 = 5_000;
const AUTOCOMPLETE_LIMIT: usize = 7;
const FEED_CACHE_TTL: Duration = Duration::from_secs(5 * 60);
const HOME_ERROR_BACKOFF: Duration = Duration::from_secs(60);
const MAX_PAGED_ITEMS: usize = 300;
const ARTIST_CACHE_CAP: usize = 4;
const PLAYLIST_CACHE_CAP: usize = 4;

struct CachedArtistPage {
    fetched_at: Instant,
    state: ArtistPageState,
}

struct CachedPlaylistPage {
    fetched_at: Instant,
    state: PlaylistPageState,
}

fn insert_lru_cache<K: Eq + std::hash::Hash + Copy, V>(
    map: &mut HashMap<K, V>,
    order: &mut VecDeque<K>,
    cap: usize,
    key: K,
    val: V,
) {
    if map.contains_key(&key) {
        order.retain(|k| k != &key);
    } else if order.len() >= cap {
        if let Some(oldest) = order.pop_front() {
            map.remove(&oldest);
        }
    }
    order.push_back(key);
    map.insert(key, val);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SmtcPlaybackStatus {
    Stopped,
    Playing,
    Paused,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortcutAction {
    JumpToVibe,
    JumpToHome,
    NextTab,
    PrevTab,
    JumpToTab1,
    JumpToTab2,
    JumpToTab3,
    JumpToTab4,
    TogglePause,
    SeekBackward,
    SeekForward,
    PreviousTrack,
    NextTrack,
    VolumeUp,
    VolumeDown,
    ToggleMute,
    ToggleQueue,
    ToggleFocusView,
    ToggleM3eStudio,
    OpenFullSettings,
    FocusSearch,
    ToggleMiniPlayer,
    ToggleFullscreen,
    ZoomIn,
    ZoomOut,
    ZoomReset,
}

enum SearchOutcome {
    UnifiedSearch {
        gen_id: u64,
        query: String,
        results: UnifiedSearchResults,
        tracks_next_href: Option<String>,
        playlists_next_href: Option<String>,
        artists_next_href: Option<String>,
        status: String,
        auto_play_first: bool,
    },
    SearchTabLoaded {
        gen_id: u64,
        tab: SearchTab,
        tracks: Option<PagedResult<Track>>,
        playlists: Option<PagedResult<PlaylistSummary>>,
        artists: Option<PagedResult<ArtistSummary>>,
    },
    SearchMoreLoaded {
        gen_id: u64,
        tab: SearchTab,
        tracks: Option<PagedResult<Track>>,
        playlists: Option<PagedResult<PlaylistSummary>>,
        artists: Option<PagedResult<ArtistSummary>>,
    },
    SearchMoreError {
        gen_id: u64,
        tab: SearchTab,
        message: String,
    },
    ArtistProfileAndTopLoaded {
        gen_id: u64,
        artist: ArtistSummary,
        bio: Option<String>,
        top_tracks: PagedResult<Track>,
    },
    ArtistTabLoaded {
        gen_id: u64,
        tab: ArtistSubTab,
        tracks: Option<PagedResult<Track>>,
        playlists: Option<PagedResult<PlaylistSummary>>,
    },
    ArtistMoreLoaded {
        gen_id: u64,
        tab: ArtistSubTab,
        tracks: Option<PagedResult<Track>>,
        playlists: Option<PagedResult<PlaylistSummary>>,
    },
    ArtistTabError {
        gen_id: u64,
        tab: ArtistSubTab,
        message: String,
    },
    ArtistPageError {
        gen_id: u64,
        message: String,
    },
    PlaylistRawLoaded {
        gen_id: u64,
        playlist_id: u64,
        raw: PlaylistRawLoad,
    },
    PlaylistBatchHydrated {
        gen_id: u64,
        playlist_id: u64,
        tracks: Vec<Track>,
    },
    PlaylistHydrationDone {
        gen_id: u64,
        playlist_id: u64,
    },
    PlaylistPageError {
        gen_id: u64,
        playlist_id: u64,
        message: String,
    },
    PlayPlaylistLoaded {
        gen_id: u64,
        playlist: PlaylistSummary,
        tracks: Vec<Track>,
    },
    PlayPlaylistError {
        gen_id: u64,
        message: String,
    },
    HomeFeedLoaded {
        gen_id: u64,
        quick_picks: Vec<Track>,
        mixed_selections: Vec<MixedSelection>,
        artist_picks: Vec<Track>,
        artist_pick_names: Vec<String>,
        had_network_error: bool,
    },
    HomeFeedError {
        gen_id: u64,
        message: String,
    },
    ExploreChartLoaded {
        gen_id: u64,
        kind: ChartKind,
        genre_id: &'static str,
        page: PagedResult<Track>,
    },
    ExploreChartError {
        gen_id: u64,
        kind: ChartKind,
        genre_id: &'static str,
        message: String,
    },
    ExploreVibeFinished {
        gen_id: u64,
        vibe_id: &'static str,
        result: Result<Vec<Track>, String>,
    },
    ExploreMoreLoaded {
        gen_id: u64,
        kind: ChartKind,
        genre_id: &'static str,
        page: PagedResult<Track>,
    },
    ExploreMoreError {
        gen_id: u64,
        kind: ChartKind,
        genre_id: &'static str,
        message: String,
    },
    AutoVibeRefill {
        gen_id: u64,
        seed_id: u64,
        tracks: Vec<Track>,
        first_page_raw: Vec<Track>,
    },
    AutoVibeError {
        gen_id: u64,
    },
    NowPlayingRelated {
        seed_id: u64,
        tracks: Vec<Track>,
    },
    NowPlayingRelatedError {
        seed_id: u64,
    },
    BackgroundPlayTrack(Track),
    Cancelled(u64),
    Error {
        gen_id: u64,
        message: String,
    },
}

struct SuggestOutcome {
    gen_id: u64,
    suggestions: Vec<String>,
}

type DbUiJob = Box<dyn FnOnce(&Db) + Send>;

enum BgOutcome {
    LikedLoaded(Result<Vec<Track>, String>),
    HistoryLoaded(Result<Vec<PlayHistoryEntry>, String>),
    ListeningStatsLoaded(bong::db::ListeningStatsSnapshot),
    LikeToggleFailed(String),
    RamSampled(ProcessMemoryMb),
}

enum AuthOutcome {
    ProfileLoaded {
        auth_gen: u64,
        profile: AccountProfile,
        is_fresh_login: bool,
    },
    ProfileError {
        auth_gen: u64,
        message: String,
    },
    FeedLoaded {
        auth_gen: u64,
        req_gen: u64,
        page: PagedResult<FeedItem>,
    },
    FeedMoreLoaded {
        auth_gen: u64,
        req_gen: u64,
        page: PagedResult<FeedItem>,
    },
    FeedError {
        auth_gen: u64,
        req_gen: u64,
        message: String,
    },
    RemoteLikesLoaded {
        auth_gen: u64,
        tracks: Vec<Track>,
        next_href: Option<String>,
    },
    RemoteLikesMoreLoaded {
        auth_gen: u64,
        tracks: Vec<Track>,
        next_href: Option<String>,
    },
    RemoteLikesError {
        auth_gen: u64,
        message: String,
    },
    PlaylistsLoaded {
        auth_gen: u64,
        page: PagedResult<PlaylistSummary>,
    },
    PlaylistsMoreLoaded {
        auth_gen: u64,
        page: PagedResult<PlaylistSummary>,
    },
    PlaylistsError {
        auth_gen: u64,
        message: String,
    },
    FollowingsLoaded {
        auth_gen: u64,
        page: PagedResult<ArtistSummary>,
    },
    FollowingsMoreLoaded {
        auth_gen: u64,
        page: PagedResult<ArtistSummary>,
    },
    FollowingsError {
        auth_gen: u64,
        message: String,
    },
    SessionExpired {
        auth_gen: u64,
    },
}

struct OwnedSmtcMetadata {
    title: Option<String>,
    artist: Option<String>,
    duration: Option<Duration>,
    cover_url: Option<String>,
}

struct SmtcCmd {
    metadata: Option<OwnedSmtcMetadata>,
    playback: Option<MediaPlayback>,
}

fn spawn_smtc_worker(
    media_controls: Option<MediaControls>,
) -> Option<(mpsc::Sender<SmtcCmd>, std::thread::JoinHandle<()>)> {
    let mut controls = media_controls?;
    let (tx, rx) = mpsc::channel::<SmtcCmd>();
    // Use default OS stack size so WinRT COM/RPC + shell/AV hooks cannot overflow a cramped stack.
    let spawned = std::thread::Builder::new()
        .name("bong-smtc".to_string())
        .spawn(move || {
            while let Ok(mut cmd) = rx.recv() {
                while let Ok(next) = rx.try_recv() {
                    if next.metadata.is_some() {
                        cmd.metadata = next.metadata;
                    }
                    if next.playback.is_some() {
                        cmd.playback = next.playback;
                    }
                }
                if let Some(m) = cmd.metadata {
                    let _ = controls.set_metadata(MediaMetadata {
                        title: m.title.as_deref(),
                        artist: m.artist.as_deref(),
                        album: None,
                        duration: m.duration,
                        cover_url: m.cover_url.as_deref(),
                    });
                }
                if let Some(playback) = cmd.playback {
                    let _ = controls.set_playback(playback);
                }
            }
        });
    match spawned {
        Ok(handle) => Some((tx, handle)),
        Err(err) => {
            tracing::warn!("Failed to spawn SMTC worker thread: {err}");
            None
        }
    }
}

pub struct BongApp {
    db: Db,
    sc: ScClient,
    engine: AudioEngine,
    pub shell: UiShell,
    m3e_shell: crate::ui::m3e::M3eShellState,
    last_non_zero_volume: f32,
    window_visible: bool,
    window_minimized: bool,
    window_fullscreen: bool,
    pending_toggle_fullscreen: bool,
    theme_preset: ThemePreset,
    wallpaper_path: Option<String>,
    wallpaper_backdrop: WallpaperBackdrop,
    artwork: ArtworkCache,
    row_drag: Option<RowDrag>,
    volume_wheel: VolumeWheel,
    seek_wheel: SeekWheel,
    cache_storage: cache::Storage,
    data_dir: PathBuf,
    download_mgr: DownloadManager,
    download_rx: mpsc::Receiver<DownloadEvent>,
    downloads_ui: DownloadsUiState,
    search_state: SearchState,
    search_tab_cancel: Option<CancellationToken>,
    search_more_cancel: Option<CancellationToken>,
    artist_page: Option<ArtistPageState>,
    artist_cancel: Option<CancellationToken>,
    artist_tab_cancel: Option<CancellationToken>,
    artist_req_gen: u64,
    artist_cache: HashMap<u64, CachedArtistPage>,
    artist_cache_order: VecDeque<u64>,
    playlist_page: Option<PlaylistPageState>,
    playlist_cancel: Option<CancellationToken>,
    playlist_req_gen: u64,
    play_playlist_cancel: Option<CancellationToken>,
    play_playlist_req_gen: u64,
    playlist_cache: HashMap<u64, CachedPlaylistPage>,
    playlist_cache_order: VecDeque<u64>,
    explore_state: ExploreState,
    explore_cancel: Option<CancellationToken>,
    explore_vibe_cancel: Option<CancellationToken>,
    explore_more_cancel: Option<CancellationToken>,
    home_feed: HomeFeedState,
    home_feed_auto_started: bool,
    home_feed_cancel: Option<CancellationToken>,
    liked_tracks: Vec<Track>,
    liked_ids: HashSet<u64>,
    history: Vec<PlayHistoryEntry>,
    status_msg: String,
    error_msg: Option<String>,
    is_searching: bool,
    search_cancel: Option<CancellationToken>,
    search_tx: mpsc::Sender<SearchOutcome>,
    search_rx: mpsc::Receiver<SearchOutcome>,
    suggest_cancel: Option<CancellationToken>,
    suggest_tx: mpsc::Sender<SuggestOutcome>,
    suggest_rx: mpsc::Receiver<SuggestOutcome>,
    history_backfill_started: bool,
    history_backfill_tx: mpsc::Sender<Vec<PlayHistoryEntry>>,
    history_backfill_rx: mpsc::Receiver<Vec<PlayHistoryEntry>>,
    db_ui_tx: tokio_mpsc::UnboundedSender<DbUiJob>,
    bg_tx: mpsc::Sender<BgOutcome>,
    bg_rx: mpsc::Receiver<BgOutcome>,
    account: AccountUiState,
    feed_state: FeedState,
    startup_auth_pending: bool,
    signin_rx: Option<mpsc::Receiver<SignInResult>>,
    auth_tx: mpsc::Sender<AuthOutcome>,
    auth_rx: mpsc::Receiver<AuthOutcome>,
    auth_gen: u64,
    account_cancel: Option<CancellationToken>,
    feed_cancel: Option<CancellationToken>,
    likes_sync_cancel: Option<CancellationToken>,
    playlists_cancel: Option<CancellationToken>,
    followings_cancel: Option<CancellationToken>,
    ram_sampling_in_flight: bool,
    auto_vibe_cancel: Option<CancellationToken>,
    auto_vibe_req_gen: u64,
    auto_vibe_seed_id: Option<u64>,
    auto_vibe_loading: bool,
    auto_vibe_play_on_arrival: bool,
    auto_vibe_last_triggered: Option<(u64, Instant)>,
    np_related_cache: HashMap<u64, Vec<Track>>,
    np_related_order: VecDeque<u64>,
    np_related_loading_for: Option<u64>,
    np_related_cancel: Option<CancellationToken>,
    was_playing_last_frame: bool,
    last_playing_track_id: Option<u64>,
    last_active_track_id: Option<u64>,
    ram: ProcessMemoryMb,
    last_ram_sample: Instant,
    last_history_gen: u64,
    listening_stats_last_tick: Option<Instant>,
    listening_stats_accum_secs: f64,
    listening_stats_track_play_secs: f64,
    listening_stats_last_track_id: Option<u64>,
    listening_stats_counted_track_id: Option<u64>,
    listening_stats_pending_secs: u64,
    listening_stats_pending_tracks: u64,
    listening_stats_last_flush: Instant,
    gpu_adapter_name: String,
    smtc_tx: Option<mpsc::Sender<SmtcCmd>>,
    smtc_worker: Option<std::thread::JoinHandle<()>>,
    smtc_track_id: Option<u64>,
    smtc_status: SmtcPlaybackStatus,
    smtc_last_pos_ms: u64,
    smtc_last_sync: Instant,
    last_screen_rect: Option<egui::Rect>,
    disc_motion_active_last_frame: bool,
    equalizer_active_last_frame: bool,
    last_applied_dsp: bong::config::AudioDspConfig,
    pending_toggle_mini_player: bool,
    // Keep runtime last so workers/channels drop before runtime shutdown waits.
    rt: tokio::runtime::Runtime,
}

impl Drop for BongApp {
    fn drop(&mut self) {
        if self.listening_stats_pending_secs > 0 || self.listening_stats_pending_tracks > 0 {
            let secs = self.listening_stats_pending_secs;
            let tracks = self.listening_stats_pending_tracks;
            self.listening_stats_pending_secs = 0;
            self.listening_stats_pending_tracks = 0;
            let _ = self.db.increment_daily_listening_stats(
                &bong::db::today_ymd(),
                secs,
                tracks,
            );
        }
        // Break any closure-held `AudioEngine` / `DownloadManager` references before runtime shutdown.
        self.engine.clear_ui_wakeup();
        self.download_mgr.clear_ui_wakeup();
        self.download_mgr.cancel_all();
        // Close the SMTC channel and join `bong-smtc` while `HWND` is still alive.
        self.smtc_tx.take();
        if let Some(handle) = self.smtc_worker.take() {
            let _ = handle.join();
        }
    }
}

impl BongApp {
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn new(
        rt: tokio::runtime::Runtime,
        db: Db,
        sc: ScClient,
        engine: AudioEngine,
        media_controls: Option<MediaControls>,
        gpu_adapter_name: String,
    ) -> Self {
        Self::new_with_config_path(rt, db, sc, engine, media_controls, gpu_adapter_name, None)
    }

    pub fn new_with_config_path(
        rt: tokio::runtime::Runtime,
        db: Db,
        sc: ScClient,
        engine: AudioEngine,
        media_controls: Option<MediaControls>,
        gpu_adapter_name: String,
        config_path: Option<PathBuf>,
    ) -> Self {
        let liked_tracks = db.list_liked_tracks().unwrap_or_default();
        let liked_ids = liked_tracks.iter().map(|t| t.id).collect();
        let history = db.list_play_history(50).unwrap_or_default();
        let data_dir = cache::resolve_data_dir(config_path.as_deref());
        let downloads_dir = data_dir.join("downloads");
        let (download_mgr, download_rx) = DownloadManager::new(
            downloads_dir.clone(),
            db.clone(),
            sc.clone(),
            rt.handle().clone(),
        );
        let initial_downloads = db.list_downloads().unwrap_or_default();
        let stale_mgr = download_mgr.clone();
        engine.set_download_index(
            download_mgr.index(),
            Some(Arc::new(move |track_id| {
                stale_mgr.reconcile_missing_track(track_id);
            })),
        );
        if config_path.is_some() {
            download_mgr.spawn_startup_reconcile();
        }

        // Lazy restore: metadata only; audio starts when the user presses Play.
        if let Some(last) = history.first() {
            engine.restore_idle_track(last.to_track());
        }
        let thumbs_dir = config_path
            .as_deref()
            .and_then(|p| p.parent())
            .map(|dir| dir.join("thumbs"));
        let has_config_path = config_path.is_some();
        let mut shell = UiShell::Classic(ClassicShell::new(config_path));
        let mascot_prefs = db.get_mascot_settings().unwrap_or_default();
        shell
            .classic_mut()
            .mascot
            .apply_db_settings(mascot_prefs, has_config_path);
        let last_applied_dsp = shell.classic().appearance.audio_dsp.clone();
        engine.apply_dsp_config(&last_applied_dsp);
        let theme_preset = ThemePreset::BongWarm;
        let wallpaper_path = None;

        let mut artwork = match thumbs_dir {
            Some(dir) => ArtworkCache::new_with_disk_dir(
                sc.artwork_http_client().clone(),
                rt.handle().clone(),
                dir,
            ),
            None => ArtworkCache::new(sc.artwork_http_client().clone(), rt.handle().clone()),
        };
        for dl in &initial_downloads {
            if let Some(ref cover) = dl.cover_path {
                artwork.register_local_cover(dl.artwork_url.as_deref(), Path::new(cover));
            }
        }
        let mut downloads_ui = DownloadsUiState {
            downloads_dir,
            ..Default::default()
        };
        downloads_ui.set_items(initial_downloads);
        let (search_tx, search_rx) = mpsc::channel();
        let (suggest_tx, suggest_rx) = mpsc::channel();
        let (history_backfill_tx, history_backfill_rx) = mpsc::channel();
        let (bg_tx, bg_rx) = mpsc::channel();
        let (auth_tx, auth_rx) = mpsc::channel();
        let mut account = AccountUiState::default();
        let mut startup_auth_pending = false;
        if has_config_path {
            if let Ok(Some(saved_token)) =
                bong::auth::load_saved_token_at(&bong::auth::auth_file_path(&data_dir))
            {
                sc.set_oauth_token(saved_token);
                account.is_loading_profile = true;
                startup_auth_pending = true;
            }
        }
        let (db_ui_tx, mut db_ui_rx) = tokio_mpsc::unbounded_channel::<DbUiJob>();
        let db_worker = db.clone();
        rt.spawn(async move {
            while let Some(job) = db_ui_rx.recv().await {
                let db_bg = db_worker.clone();
                let _ = tokio::task::spawn_blocking(move || job(&db_bg)).await;
            }
        });
        let (smtc_tx, smtc_worker) = match spawn_smtc_worker(media_controls) {
            Some((tx, handle)) => (Some(tx), Some(handle)),
            None => (None, None),
        };
        let now = Instant::now();
        let explore_state = ExploreState::default();
        let initial_vol = engine.snapshot().volume.clamp(0.05, 1.0);
        let initial_stats = db
            .get_listening_stats_snapshot(&bong::db::today_ymd(), 112)
            .unwrap_or_default();
        let mut m3e_shell = crate::ui::m3e::M3eShellState::default();
        m3e_shell.set_listening_stats(initial_stats);

        Self {
            rt,
            db,
            sc,
            engine,
            shell,
            m3e_shell,
            last_non_zero_volume: initial_vol,
            window_visible: true,
            window_minimized: false,
            window_fullscreen: false,
            pending_toggle_fullscreen: false,
            theme_preset,
            wallpaper_path,
            wallpaper_backdrop: WallpaperBackdrop::default(),
            artwork,
            row_drag: None,
            volume_wheel: VolumeWheel::default(),
            seek_wheel: SeekWheel::default(),
            cache_storage: cache::Storage::default(),
            data_dir,
            download_mgr,
            download_rx,
            downloads_ui,
            search_state: SearchState::default(),
            search_tab_cancel: None,
            search_more_cancel: None,
            artist_page: None,
            artist_cancel: None,
            artist_tab_cancel: None,
            artist_req_gen: 0,
            artist_cache: HashMap::new(),
            artist_cache_order: VecDeque::new(),
            playlist_page: None,
            playlist_cancel: None,
            playlist_req_gen: 0,
            play_playlist_cancel: None,
            play_playlist_req_gen: 0,
            playlist_cache: HashMap::new(),
            playlist_cache_order: VecDeque::new(),
            explore_state,
            explore_cancel: None,
            explore_vibe_cancel: None,
            explore_more_cancel: None,
            home_feed: HomeFeedState::default(),
            home_feed_auto_started: false,
            home_feed_cancel: None,
            liked_tracks,
            liked_ids,
            history,
            status_msg: String::new(),
            error_msg: None,
            is_searching: false,
            search_cancel: None,
            search_tx,
            search_rx,
            suggest_cancel: None,
            suggest_tx,
            suggest_rx,
            history_backfill_started: false,
            history_backfill_tx,
            history_backfill_rx,
            db_ui_tx,
            bg_tx,
            bg_rx,
            account,
            feed_state: FeedState::default(),
            startup_auth_pending,
            signin_rx: None,
            auth_tx,
            auth_rx,
            auth_gen: 0,
            account_cancel: None,
            feed_cancel: None,
            likes_sync_cancel: None,
            playlists_cancel: None,
            followings_cancel: None,
            ram_sampling_in_flight: false,
            auto_vibe_cancel: None,
            auto_vibe_req_gen: 0,
            auto_vibe_seed_id: None,
            auto_vibe_loading: false,
            auto_vibe_play_on_arrival: false,
            auto_vibe_last_triggered: None,
            np_related_cache: HashMap::new(),
            np_related_order: VecDeque::new(),
            np_related_loading_for: None,
            np_related_cancel: None,
            was_playing_last_frame: false,
            last_playing_track_id: None,
            last_active_track_id: None,
            ram: read_process_memory_mb(),
            last_ram_sample: now,
            last_history_gen: 0,
            listening_stats_last_tick: None,
            listening_stats_accum_secs: 0.0,
            listening_stats_track_play_secs: 0.0,
            listening_stats_last_track_id: None,
            listening_stats_counted_track_id: None,
            listening_stats_pending_secs: 0,
            listening_stats_pending_tracks: 0,
            listening_stats_last_flush: now,
            gpu_adapter_name,
            smtc_tx,
            smtc_worker,
            smtc_track_id: None,
            smtc_status: SmtcPlaybackStatus::Stopped,
            smtc_last_pos_ms: 0,
            smtc_last_sync: now,
            last_screen_rect: None,
            disc_motion_active_last_frame: false,
            equalizer_active_last_frame: false,
            last_applied_dsp,
            pending_toggle_mini_player: false,
        }
    }

    #[inline]
    fn lang(&self) -> bong::config::AppLanguage {
        self.shell.classic().appearance.language
    }

    #[inline]
    fn tr<'a>(&self, vi: &'a str, en: &'a str) -> &'a str {
        crate::ui::i18n::tr(self.lang(), vi, en)
    }

    pub fn taskbar_thumbbar_enabled(&self) -> bool {
        self.shell.classic().appearance.audio_dsp.taskbar_thumbbar
    }

    pub fn close_action(&self) -> bong::config::CloseAction {
        self.shell.classic().appearance.system.close_action
    }

    pub fn mini_player_pos(&self) -> Option<(i32, i32)> {
        self.shell.classic().appearance.system.mini_player_pos
    }

    pub fn set_mini_player_pos(&mut self, pos: Option<(i32, i32)>) {
        let classic = self.shell.classic_mut();
        if classic.appearance.system.mini_player_pos != pos {
            classic.appearance.system.mini_player_pos = pos;
            classic.save_config();
        }
    }

    pub fn is_mini_player(&self) -> bool {
        self.shell.classic().mini_player
    }

    pub fn set_mini_player(&mut self, enabled: bool, ctx: &egui::Context) {
        let classic = self.shell.classic_mut();
        classic.mini_player = enabled;
        let target_zoom = if enabled {
            1.0
        } else {
            classic.appearance.ui_zoom
        };
        ctx.set_zoom_factor(target_zoom);
        classic.applied_zoom = target_zoom;
    }

    pub fn save_config(&mut self) {
        self.shell.classic_mut().save_config();
    }

    pub fn shutdown_audio(&mut self) {
        self.engine.set_paused(true);
    }

    pub fn tray_state(&self, visible: bool) -> crate::tray::TrayState {
        let snap = self.engine.snapshot();
        let track = snap.active_track.as_ref().or(snap.loading_track.as_ref());
        crate::tray::TrayState {
            visible,
            mini_player: self.is_mini_player(),
            is_playing: snap.is_playing,
            track_title: track.map(|t| t.title.clone()),
            track_artist: track.map(|t| t.artist.clone()),
            lang: self.lang(),
        }
    }

    pub fn handle_tray_media_cmd(&mut self, ctx: &egui::Context, cmd: crate::tray::TrayCmd) {
        match cmd {
            crate::tray::TrayCmd::PlayPause => {
                self.was_playing_last_frame = false;
                self.engine.toggle_pause();
            }
            crate::tray::TrayCmd::Prev => {
                self.shell.classic_mut().seek_latch.clear();
                self.engine.prev();
            }
            crate::tray::TrayCmd::Next => {
                let state = self.engine.snapshot();
                self.advance_next_or_auto_vibe(ctx, &state);
            }
            crate::tray::TrayCmd::ToggleShow
            | crate::tray::TrayCmd::ToggleMiniPlayer
            | crate::tray::TrayCmd::Quit => {}
        }
    }

    pub fn set_download_repaint_wakeup(&self, wakeup: Arc<dyn Fn() + Send + Sync>) {
        self.download_mgr.set_ui_wakeup(wakeup);
    }

    fn show_toast(
        &mut self,
        ctx: &egui::Context,
        message: impl Into<String>,
        undo: Option<ToastUndoAction>,
    ) {
        self.shell.classic_mut().toast.show(message, undo, Instant::now());
        ctx.request_repaint();
    }

    fn remove_queue_track_with_toast(
        &mut self,
        ctx: &egui::Context,
        index: usize,
        expected_id: Option<u64>,
    ) {
        let state = self.engine.snapshot();
        let Some(track) = state.queue.get(index).filter(|track| {
            expected_id.is_none_or(|id| track.id == id)
        }) else {
            return;
        };
        let track = track.clone();
        self.engine.remove_from_queue(index);
        self.auto_vibe_last_triggered = None;
        let post = self.engine.snapshot();
        self.maybe_trigger_auto_vibe(ctx, &post);
        let msg = format!(
            "{}: \"{}\"",
            crate::ui::i18n::m3e_text(self.lang(), crate::ui::i18n::M3eTextKey::RemovedFromQueue),
            track.title,
        );
        self.show_toast(ctx, msg, Some(ToastUndoAction::RestoreQueueTrack { index, track }));
    }

    fn poll_download_events(&mut self, ctx: &egui::Context) {
        while let Ok(ev) = self.download_rx.try_recv() {
            match &ev {
                DownloadEvent::Completed { item } => {
                    if let Some(ref cover) = item.cover_path {
                        self.artwork.register_local_cover(
                            item.artwork_url.as_deref(),
                            Path::new(cover),
                        );
                    }
                    let msg = format!("{}: {}", self.tr("Đã tải xong", "Downloaded"), item.title);
                    self.show_toast(ctx, msg, None);
                }
                DownloadEvent::Failed { title, error, .. } => {
                    let msg = format!(
                        "{} ({title}): {error}",
                        self.tr("Tải thất bại", "Download failed")
                    );
                    self.show_toast(ctx, msg, None);
                }
                DownloadEvent::Removed { track_id } => {
                    if let Some(prev) = self
                        .downloads_ui
                        .items
                        .iter()
                        .find(|d| d.track_id == *track_id)
                    {
                        self.artwork.unregister_local_cover(
                            prev.artwork_url.as_deref(),
                            prev.cover_path.as_deref().map(Path::new),
                        );
                    }
                }
                DownloadEvent::ClearedAll { removed_count } => {
                    self.artwork.clear_local_covers();
                    let msg = match self.lang() {
                        bong::config::AppLanguage::Vi => {
                            format!("Đã xóa {removed_count} bài hát đã tải")
                        }
                        bong::config::AppLanguage::En => {
                            format!("Removed {removed_count} downloaded tracks")
                        }
                    };
                    self.show_toast(ctx, msg, None);
                }
                DownloadEvent::Queued { track } => {
                    let lang = self.lang();
                    self.shell.classic_mut().toast.show_download_lang(
                        lang,
                        track.id,
                        &track.title,
                        0.0,
                        Instant::now(),
                    );
                    ctx.request_repaint();
                }
                DownloadEvent::Progress {
                    track_id, progress, ..
                } => {
                    let lang = self.lang();
                    let toast = &mut self.shell.classic_mut().toast;
                    if toast.download.is_some_and(|(id, _)| id == *track_id) {
                        let job = self.downloads_ui.active.iter().find(|j| j.track.id == *track_id);
                        if let Some(job) = job {
                            toast.show_download_lang(
                                lang,
                                *track_id,
                                &job.track.title,
                                *progress,
                                Instant::now(),
                            );
                            ctx.request_repaint();
                        }
                    }
                }
                DownloadEvent::Cancelled { track_id } => {
                    let toast = &mut self.shell.classic_mut().toast;
                    if toast.download.is_some_and(|(id, _)| id == *track_id) {
                        toast.clear();
                        ctx.request_repaint();
                    }
                }
            }
            self.downloads_ui.apply_event(&ev);
        }
    }

    fn reveal_download(&self, track_id: u64) {
        let audio = self
            .downloads_ui
            .items
            .iter()
            .find(|d| d.track_id == track_id)
            .map(|d| PathBuf::from(&d.audio_path))
            .unwrap_or_default();
        bong::downloads::reveal_in_explorer(&audio, &self.downloads_ui.downloads_dir);
    }

    pub fn audio_engine(&self) -> AudioEngine {
        self.engine.clone()
    }

    #[inline]
    fn is_m3e_active(&self) -> bool {
        self.shell.classic().appearance.ui_family == bong::config::UiFamily::M3eExpressive
            && !self.is_mini_player()
    }

    pub fn cancel_row_drag(&mut self, ctx: &egui::Context) {
        self.row_drag = None;
        self.shell.classic_mut().row_drag_active = false;
        ctx.stop_dragging();
    }

    pub fn set_window_visibility(&mut self, visible: bool, minimized: bool) {
        self.window_visible = visible;
        self.window_minimized = minimized;
        self.engine.set_window_hidden(!visible || minimized);
        if !visible || minimized {
            self.m3e_shell.release_wallpaper_buffers();
        }
    }

    pub fn evict_non_pinned_artwork(&mut self) {
        self.artwork.evict_non_pinned();
    }

    /// Clears and shrinks cached detail pages, inactive explore/search results, and related
    /// track caches without disturbing the active playback queue or current track.
    pub fn trim_for_minimize(&mut self) {
        self.artist_cache.clear();
        self.artist_cache.shrink_to_fit();
        self.artist_cache_order.clear();
        self.artist_cache_order.shrink_to_fit();

        self.playlist_cache.clear();
        self.playlist_cache.shrink_to_fit();
        self.playlist_cache_order.clear();
        self.playlist_cache_order.shrink_to_fit();

        let nav = self.shell.classic().nav;
        let active_explore_key = (nav == NavDestination::Explore && self.playlist_page.is_none())
            .then_some((self.explore_state.kind, self.explore_state.selected_genre_id));
        self.explore_state.trim_inactive_pages(active_explore_key);

        self.np_related_cache.clear();
        self.np_related_cache.shrink_to_fit();
        self.np_related_order.clear();
        self.np_related_order.shrink_to_fit();

        if nav != NavDestination::Search {
            self.search_state.results = UnifiedSearchResults::default();
            self.search_state.tracks_next_href = None;
            self.search_state.playlists_next_href = None;
            self.search_state.artists_next_href = None;
            self.search_state.tracks_loaded = false;
            self.search_state.playlists_loaded = false;
            self.search_state.artists_loaded = false;
        }

        self.m3e_shell.release_wallpaper_buffers();
    }

    pub fn set_window_fullscreen(&mut self, fullscreen: bool) {
        self.window_fullscreen = fullscreen;
    }

    pub fn apply_initial_ui(&self, ctx: &egui::Context) {
        self.shell.apply_initial(ctx);
    }

    /// Drops all GPU-backed texture handles and forces font atlas re-upload after D3D11 device loss.
    pub fn on_gpu_device_reset(&mut self, ctx: &egui::Context) {
        self.artwork.clear_gpu_textures();
        self.wallpaper_backdrop.clear();
        self.m3e_shell.on_gpu_device_reset();
        self.shell.classic_mut().clear_gpu_textures(ctx);
        self.apply_initial_ui(ctx);
    }

    pub fn clear_rgba(&self) -> [f32; 4] {
        if self.is_m3e_active() {
            self.m3e_shell.clear_rgba()
        } else {
            self.shell.clear_rgba()
        }
    }

    pub fn smooth_scroll(&self) -> bool {
        self.shell.smooth_scroll()
    }

    pub fn has_active_animation(&self) -> bool {
        if self.is_m3e_active() {
            self.m3e_shell.needs_repaint() || self.shell.classic().arrive_active
        } else {
            self.shell.has_active_animation()
        }
    }

    pub fn has_active_scroll(&self) -> bool {
        self.shell.has_active_scroll()
    }

    pub fn is_backdrop_animating(&self) -> bool {
        if self.is_m3e_active() {
            false
        } else {
            self.shell.classic().is_backdrop_animating()
        }
    }

    pub fn is_shader_only_animating(&self) -> bool {
        if self.is_m3e_active() {
            self.was_playing_last_frame
        } else {
            self.shell.classic().is_shader_only_animating() || self.was_playing_last_frame
        }
    }

    pub fn is_disc_motion_active(&self) -> bool {
        self.disc_motion_active_last_frame
    }

    pub fn is_equalizer_active(&self) -> bool {
        self.equalizer_active_last_frame
    }

    pub fn is_playing_live(&self) -> bool {
        self.engine.snapshot().is_playing
    }

    pub fn take_tab_changed(&mut self) -> bool {
        self.shell.take_tab_changed()
    }

    fn tick_listening_stats(&mut self, ctx: Option<&egui::Context>, state: &AudioState, now: Instant) {
        let cur_track_id = state.active_track.as_ref().map(|t| t.id);
        if cur_track_id != self.listening_stats_last_track_id {
            self.listening_stats_last_track_id = cur_track_id;
            self.listening_stats_track_play_secs = 0.0;
            self.listening_stats_counted_track_id = None;
        }

        let actively_playing =
            state.is_playing && !state.is_buffering && cur_track_id.is_some();
        if actively_playing {
            if let Some(prev) = self.listening_stats_last_tick {
                let dt = now.saturating_duration_since(prev).as_secs_f64().min(2.0);
                if dt > 0.0 {
                    self.listening_stats_accum_secs += dt;
                    self.listening_stats_track_play_secs += dt;
                    let whole_secs = self.listening_stats_accum_secs.floor() as u64;
                    if whole_secs > 0 {
                        self.listening_stats_accum_secs -= whole_secs as f64;
                        self.listening_stats_pending_secs =
                            self.listening_stats_pending_secs.saturating_add(whole_secs);
                    }
                    if let Some(tid) = cur_track_id {
                        if self.listening_stats_counted_track_id != Some(tid)
                            && self.listening_stats_track_play_secs >= 3.0
                        {
                            self.listening_stats_counted_track_id = Some(tid);
                            self.listening_stats_pending_tracks =
                                self.listening_stats_pending_tracks.saturating_add(1);
                        }
                    }
                }
            }
            self.listening_stats_last_tick = Some(now);
        } else {
            self.listening_stats_last_tick = None;
        }

        let due = self.listening_stats_pending_tracks > 0
            || self.listening_stats_pending_secs >= 15
            || (!actively_playing && self.listening_stats_pending_secs > 0);
        if due && now.saturating_duration_since(self.listening_stats_last_flush) >= Duration::from_secs(2)
        {
            self.flush_listening_stats_async(ctx, now);
        }
    }

    fn flush_listening_stats_async(&mut self, ctx: Option<&egui::Context>, now: Instant) {
        let add_secs = self.listening_stats_pending_secs;
        let add_tracks = self.listening_stats_pending_tracks;
        if add_secs == 0 && add_tracks == 0 {
            return;
        }
        self.listening_stats_pending_secs = 0;
        self.listening_stats_pending_tracks = 0;
        self.listening_stats_last_flush = now;
        let bg_tx = self.bg_tx.clone();
        let repaint_ctx = ctx.cloned();
        let _ = self.db_ui_tx.send(Box::new(move |db| {
            let today = bong::db::today_ymd();
            if db
                .increment_daily_listening_stats(&today, add_secs, add_tracks)
                .is_ok()
            {
                if let Ok(snap) = db.get_listening_stats_snapshot(&today, 112) {
                    let _ = bg_tx.send(BgOutcome::ListeningStatsLoaded(snap));
                    if let Some(ctx) = repaint_ctx {
                        ctx.request_repaint();
                    }
                }
            }
        }));
    }

    fn refresh_liked(&self, ctx: &egui::Context) {
        let bg_tx = self.bg_tx.clone();
        let repaint_ctx = ctx.clone();
        let _ = self.db_ui_tx.send(Box::new(move |db| {
            let res = db.list_liked_tracks().map_err(|err| err.to_string());
            let _ = bg_tx.send(BgOutcome::LikedLoaded(res));
            repaint_ctx.request_repaint();
        }));
    }

    fn refresh_history(&self, ctx: &egui::Context) {
        let bg_tx = self.bg_tx.clone();
        let repaint_ctx = ctx.clone();
        let _ = self.db_ui_tx.send(Box::new(move |db| {
            let res = db.list_play_history(50).map_err(|err| err.to_string());
            let _ = bg_tx.send(BgOutcome::HistoryLoaded(res));
            repaint_ctx.request_repaint();
        }));
    }

    fn spawn_ram_sample(&mut self, ctx: &egui::Context) {
        if self.ram_sampling_in_flight {
            return;
        }
        self.ram_sampling_in_flight = true;
        let bg_tx = self.bg_tx.clone();
        let repaint_ctx = ctx.clone();
        self.rt.spawn_blocking(move || {
            let sample = read_process_memory_mb();
            let _ = bg_tx.send(BgOutcome::RamSampled(sample));
            repaint_ctx.request_repaint();
        });
    }

    fn maybe_start_history_backfill(&mut self, ctx: &egui::Context) {
        if self.history_backfill_started {
            return;
        }
        self.history_backfill_started = true;
        let cancel = CancellationToken::new();
        let sc = self.sc.clone();
        let db = self.db.clone();
        let tx = self.history_backfill_tx.clone();
        let ctx_bg = ctx.clone();
        self.rt.spawn(async move {
            let db_ids = db.clone();
            let missing_ids =
                tokio::task::spawn_blocking(move || db_ids.list_history_ids_missing_metadata(50))
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .unwrap_or_default();
            if missing_ids.is_empty() {
                return;
            }
            match sc.fetch_tracks_by_ids(&missing_ids, &cancel).await {
                Ok(tracks) if !tracks.is_empty() => {
                    let db_res = tokio::task::spawn_blocking(move || {
                        let updated = db.backfill_history_metadata(&tracks)?;
                        if updated > 0 {
                            Ok(Some(db.list_play_history(50)?))
                        } else {
                            Ok::<_, bong::db::DbError>(None)
                        }
                    })
                    .await;
                    match db_res {
                        Ok(Ok(Some(entries))) => {
                            let _ = tx.send(entries);
                            ctx_bg.request_repaint();
                        }
                        Ok(Ok(None)) => {}
                        Ok(Err(err)) => {
                            tracing::warn!("history metadata backfill DB update failed: {err}");
                        }
                        Err(err) => {
                            tracing::warn!("history metadata backfill join failed: {err}");
                        }
                    }
                }
                Ok(_) => {}
                Err(err) => {
                    tracing::warn!("history metadata backfill fetch failed: {err}");
                }
            }
        });
    }

    fn maybe_start_home_feed(&mut self, ctx: &egui::Context, force: bool) {
        let now = Instant::now();
        if !force
            && !self.account.is_signed_in()
            && self.history.is_empty()
            && self.liked_tracks.is_empty()
        {
            return;
        }
        if self.home_feed.is_loading {
            if !force {
                return;
            }
        } else if !force
            && (self.home_feed.is_fresh(now, FEED_CACHE_TTL)
                || (self.home_feed_auto_started && self.home_feed.last_fetched_at.is_none())
                || (self.home_feed.error_msg.is_some()
                    && self
                        .home_feed
                        .last_attempted_at
                        .is_some_and(|at| now.saturating_duration_since(at) < HOME_ERROR_BACKOFF)))
        {
            return;
        }
        self.home_feed_auto_started = true;
        self.home_feed.is_loading = true;
        self.home_feed.last_attempted_at = Some(now);
        self.home_feed.error_msg = None;
        self.home_feed.request_gen = self.home_feed.request_gen.wrapping_add(1);
        let gen_id = self.home_feed.request_gen;

        if let Some(prev) = self.home_feed_cancel.take() {
            prev.cancel();
        }
        let cancel = CancellationToken::new();
        self.home_feed_cancel = Some(cancel.clone());

        let sc = self.sc.clone();
        let db = self.db.clone();
        let tx = self.search_tx.clone();
        let auth_tx = self.auth_tx.clone();
        let auth_gen = self.auth_gen;
        let repaint_ctx = ctx.clone();

        self.rt.spawn(async move {
            let db_res = tokio::task::spawn_blocking(move || {
                let hist = db.list_play_history(50).unwrap_or_default();
                let liked = db.list_liked_tracks().unwrap_or_default();
                (hist, liked)
            })
            .await;
            if cancel.is_cancelled() {
                return;
            }
            let (hist, liked) = db_res.unwrap_or_default();

            let mut seed_ids = Vec::with_capacity(3);
            let mut seen_seeds = HashSet::new();
            let mut local_playable = Vec::new();
            let mut seen_local = HashSet::new();
            let mut artist_seeds: Vec<(String, Option<String>)> = Vec::new();
            let mut seen_artists = HashSet::new();

            for entry in &hist {
                let t = entry.to_track();
                if seen_seeds.insert(t.id) && seed_ids.len() < 3 {
                    seed_ids.push(t.id);
                }
                if is_playable_track(&t) && seen_local.insert(t.id) {
                    local_playable.push(t.clone());
                }
                let artist_key = entry.artist.trim().to_ascii_lowercase();
                if !artist_key.is_empty()
                    && seen_artists.insert(artist_key)
                    && artist_seeds.len() < 3
                {
                    artist_seeds.push((
                        entry.artist.trim().to_string(),
                        extract_sc_user_profile_url(&entry.permalink_url),
                    ));
                }
            }
            for t in &liked {
                if seen_seeds.insert(t.id) && seed_ids.len() < 3 {
                    seed_ids.push(t.id);
                }
                if is_playable_track(t) && seen_local.insert(t.id) {
                    local_playable.push(t.clone());
                }
                let artist_key = t.artist.trim().to_ascii_lowercase();
                if !artist_key.is_empty()
                    && seen_artists.insert(artist_key)
                    && artist_seeds.len() < 3
                {
                    artist_seeds.push((
                        t.artist.trim().to_string(),
                        extract_sc_user_profile_url(&t.permalink_url),
                    ));
                }
            }

            let related_fut = async {
                if seed_ids.is_empty() {
                    sc.fetch_charts(ChartKind::Top, &EXPLORE_GENRES[0], 18, &cancel)
                        .await
                        .map(|p| p.items)
                } else {
                    match sc.fetch_home_recommendations(&seed_ids, 20, &cancel).await {
                        Ok(list) if !list.is_empty() => Ok(list),
                        Ok(_) => sc
                            .fetch_charts(ChartKind::Top, &EXPLORE_GENRES[0], 18, &cancel)
                            .await
                            .map(|p| p.items),
                        Err(ScError::Cancelled) => Err(ScError::Cancelled),
                        Err(_) => sc
                            .fetch_charts(ChartKind::Top, &EXPLORE_GENRES[0], 18, &cancel)
                            .await
                            .map(|p| p.items),
                    }
                }
            };
            let mixed_fut = sc.fetch_mixed_selections(12, &cancel);
            let artists_fut = async {
                let fetched: Vec<_> = fut_stream::iter(artist_seeds)
                    .map(|(name, url)| {
                        let sc = &sc;
                        let cancel = &cancel;
                        async move {
                            resolve_artist_and_tracks(sc, &name, url.as_deref(), cancel).await
                        }
                    })
                    .buffer_unordered(3)
                    .collect()
                    .await;
                fetched
            };

            let (related_res, mixed_res, artist_res_list) =
                tokio::join!(related_fut, mixed_fut, artists_fut);

            if cancel.is_cancelled() || matches!(related_res, Err(ScError::Cancelled)) {
                return;
            }
            if matches!(mixed_res, Err(ScError::Unauthorized))
                || matches!(related_res, Err(ScError::Unauthorized))
            {
                let _ = auth_tx.send(AuthOutcome::SessionExpired { auth_gen });
            }

            let related_err = related_res.as_ref().err().map(ToString::to_string);
            let mixed_err = mixed_res.as_ref().err().map(ToString::to_string);

            let mut quick_picks = Vec::with_capacity(18);
            let mut quick_seen = HashSet::new();
            if let Ok(rel) = related_res {
                for t in rel {
                    if is_playable_track(&t) && quick_seen.insert(t.id) {
                        quick_picks.push(t);
                        if quick_picks.len() >= 15 {
                            break;
                        }
                    }
                }
            }
            for t in local_playable {
                if quick_picks.len() >= 18 {
                    break;
                }
                if quick_seen.insert(t.id) {
                    quick_picks.push(t);
                }
            }

            let mixed_selections = mixed_res.unwrap_or_default();

            let mut artist_picks = Vec::new();
            let mut artist_pick_names = Vec::new();
            let mut artist_track_seen = quick_seen;
            for (profile, tracks) in artist_res_list.into_iter().flatten() {
                let mut added = false;
                for t in tracks.into_iter().filter(is_playable_track).take(6) {
                    if artist_track_seen.insert(t.id) {
                        artist_picks.push(t);
                        added = true;
                        if artist_picks.len() >= 15 {
                            break;
                        }
                    }
                }
                if added && !profile.username.is_empty() {
                    artist_pick_names.push(profile.username);
                }
                if artist_picks.len() >= 15 {
                    break;
                }
            }

            let had_network_error = related_err.is_some() || mixed_err.is_some();
            let msg = if quick_picks.is_empty() && mixed_selections.is_empty() && artist_picks.is_empty() {
                related_err.or(mixed_err)
            } else {
                None
            };
            let outcome = if let Some(message) = msg {
                SearchOutcome::HomeFeedError { gen_id, message }
            } else {
                SearchOutcome::HomeFeedLoaded {
                    gen_id,
                    quick_picks,
                    mixed_selections,
                    artist_picks,
                    artist_pick_names,
                    had_network_error,
                }
            };
            let _ = tx.send(outcome);
            repaint_ctx.request_repaint();
        });
    }

    fn select_explore_chart(
        &mut self,
        ctx: &egui::Context,
        kind: ChartKind,
        genre_id: &'static str,
        force: bool,
    ) {
        self.explore_state.kind = kind;
        self.explore_state.selected_genre_id = genre_id;
        self.explore_state.error_msg = None;

        let now = Instant::now();
        if !force {
            let is_fresh = self
                .explore_state
                .pages
                .get(&(kind, genre_id))
                .is_some_and(|page| {
                    page.fetched_at
                        .is_some_and(|at| now.saturating_duration_since(at) < FEED_CACHE_TTL)
                });
            if is_fresh {
                if let Some(prev) = self.explore_cancel.take() {
                    prev.cancel();
                }
                if let Some(prev) = self.explore_more_cancel.take() {
                    prev.cancel();
                }
                for p in self.explore_state.pages.values_mut() {
                    p.is_loading_more = false;
                }
                self.explore_state.request_gen = self.explore_state.request_gen.wrapping_add(1);
                self.explore_state.touch_page((kind, genre_id));
                self.explore_state.loading_key = None;
                return;
            }
        }

        let genre = EXPLORE_GENRES
            .iter()
            .find(|g| g.id == genre_id)
            .unwrap_or(&EXPLORE_GENRES[0]);
        let target_genre = genre.id;

        if let Some(prev) = self.explore_cancel.take() {
            prev.cancel();
        }
        if let Some(prev) = self.explore_more_cancel.take() {
            prev.cancel();
        }
        for p in self.explore_state.pages.values_mut() {
            p.is_loading_more = false;
        }
        self.explore_state.request_gen = self.explore_state.request_gen.wrapping_add(1);
        let gen_id = self.explore_state.request_gen;
        self.explore_state.loading_key = Some((kind, target_genre));

        let sc = self.sc.clone();
        let tx = self.search_tx.clone();
        let repaint_ctx = ctx.clone();
        let cancel = CancellationToken::new();
        self.explore_cancel = Some(cancel.clone());

        self.rt.spawn(async move {
            let outcome = match sc.fetch_charts(kind, genre, 50, &cancel).await {
                Ok(page) => SearchOutcome::ExploreChartLoaded {
                    gen_id,
                    kind,
                    genre_id: target_genre,
                    page,
                },
                Err(ScError::Cancelled) => return,
                Err(err) => SearchOutcome::ExploreChartError {
                    gen_id,
                    kind,
                    genre_id: target_genre,
                    message: err.to_string(),
                },
            };
            let _ = tx.send(outcome);
            repaint_ctx.request_repaint();
        });
    }

    fn select_explore_vibe(&mut self, ctx: &egui::Context, vibe_id: &'static str) {
        let explore = &mut self.explore_state;
        explore.selected_vibe_id = vibe_id;
        explore.error_msg = None;
        explore.vibe_error_msg = None;
        let vibe = explore.selected_vibe();
        if explore.loading_vibe == Some(vibe.id) {
            return;
        }

        if let Some(prev) = self.explore_vibe_cancel.take() {
            prev.cancel();
        }
        if explore
            .tracks_by_vibe
            .get(vibe.id)
            .is_some_and(|tracks| !tracks.is_empty())
        {
            explore.loading_vibe = None;
            return;
        }

        explore.vibe_request_gen = explore.vibe_request_gen.wrapping_add(1);
        let gen_id = explore.vibe_request_gen;
        explore.loading_vibe = Some(vibe.id);
        let cancel = CancellationToken::new();
        self.explore_vibe_cancel = Some(cancel.clone());
        let sc = self.sc.clone();
        let tx = self.search_tx.clone();
        let repaint_ctx = ctx.clone();
        self.rt.spawn(async move {
            let result = match sc.search_tracks(vibe.query, 30, &cancel).await {
                Ok(tracks) => Ok(tracks),
                Err(ScError::Cancelled) => return,
                Err(err) => Err(err.to_string()),
            };
            let _ = tx.send(SearchOutcome::ExploreVibeFinished {
                gen_id,
                vibe_id: vibe.id,
                result,
            });
            repaint_ctx.request_repaint();
        });
    }

    fn load_more_explore(&mut self, ctx: &egui::Context) {
        let key = (self.explore_state.kind, self.explore_state.selected_genre_id);
        let Some(next_href) = self
            .explore_state
            .pages
            .get_mut(&key)
            .and_then(|p| {
                if p.is_loading_more {
                    None
                } else {
                    p.next_href.clone().inspect(|_| {
                        p.is_loading_more = true;
                    })
                }
            })
        else {
            return;
        };

        if let Some(prev) = self.explore_more_cancel.take() {
            prev.cancel();
        }
        let cancel = CancellationToken::new();
        self.explore_more_cancel = Some(cancel.clone());
        let gen_id = self.explore_state.request_gen;

        let sc = self.sc.clone();
        let tx = self.search_tx.clone();
        let repaint_ctx = ctx.clone();

        self.rt.spawn(async move {
            let outcome = match sc.fetch_next_page::<Track>(&next_href, &cancel).await {
                Ok(page) => SearchOutcome::ExploreMoreLoaded {
                    gen_id,
                    kind: key.0,
                    genre_id: key.1,
                    page,
                },
                Err(ScError::Cancelled) => return,
                Err(err) => SearchOutcome::ExploreMoreError {
                    gen_id,
                    kind: key.0,
                    genre_id: key.1,
                    message: err.to_string(),
                },
            };
            let _ = tx.send(outcome);
            repaint_ctx.request_repaint();
        });
    }

    fn apply_local_like_state(&mut self, track: &Track, liked: bool) {
        if liked {
            self.liked_ids.insert(track.id);
            self.liked_tracks.retain(|t| t.id != track.id);
            self.liked_tracks.insert(0, track.clone());
        } else {
            self.liked_ids.remove(&track.id);
            self.liked_tracks.retain(|t| t.id != track.id);
        }
    }

    fn toggle_like_track_with_toast(
        &mut self,
        ctx: &egui::Context,
        track: &Track,
        show_toast: bool,
    ) {
        let was_liked = self.liked_ids.contains(&track.id);
        let now_liked = !was_liked;
        self.apply_local_like_state(track, now_liked);
        if now_liked {
            self.shell.classic_mut().mascot.on_track_liked();
        }
        if show_toast {
            let msg = if now_liked {
                format!("{} \"{}\"", self.tr("Đã thích", "Liked"), track.title)
            } else {
                self.tr("Đã bỏ khỏi bài hát đã thích", "Removed from likes")
                    .to_string()
            };
            self.show_toast(
                ctx,
                msg,
                Some(ToastUndoAction::RestoreLike {
                    track: track.clone(),
                    was_liked,
                }),
            );
        }
        let track_db = track.clone();
        let bg_tx = self.bg_tx.clone();
        let repaint_ctx = ctx.clone();
        let _ = self.db_ui_tx.send(Box::new(move |db| {
            match db.toggle_like(&track_db) {
                Ok(_) => {
                    let res = db.list_liked_tracks().map_err(|e| e.to_string());
                    let _ = bg_tx.send(BgOutcome::LikedLoaded(res));
                }
                Err(err) => {
                    let _ = bg_tx.send(BgOutcome::LikeToggleFailed(err.to_string()));
                    let res = db.list_liked_tracks().map_err(|e| e.to_string());
                    let _ = bg_tx.send(BgOutcome::LikedLoaded(res));
                }
            }
            repaint_ctx.request_repaint();
        }));
    }

    #[cfg(test)]
    fn apply_theme_preset(&mut self, ctx: &egui::Context, preset: ThemePreset) {
        self.theme_preset = preset;
        let _ = self.db.set_setting("theme_preset", preset.as_str());
        if preset == ThemePreset::LinuxRice {
            let seed = self
                .wallpaper_backdrop
                .ensure_loaded(ctx, self.wallpaper_path.as_deref());
            self.shell.classic_mut().theme = BongTheme::linux_rice_from_seed(seed);
        } else {
            self.wallpaper_backdrop.clear();
            self.shell.classic_mut().theme = BongTheme::from_preset(preset);
        }
        self.shell.classic().theme.apply(ctx);
        ctx.request_repaint();
    }

    fn open_artist_page_by_summary(
        &mut self,
        ctx: &egui::Context,
        artist: ArtistSummary,
        force_refresh: bool,
    ) {
        let now = Instant::now();
        let classic = self.shell.classic();
        let previous_nav = if classic.nav == NavDestination::Artist && self.playlist_page.is_none()
        {
            self.artist_page
                .as_ref()
                .map_or(NavDestination::Home, |p| p.previous_nav)
        } else if self.playlist_page.is_some() {
            self.playlist_page
                .as_ref()
                .map_or(NavDestination::Home, |p| p.previous_nav)
        } else {
            classic.nav
        };
        if let Some(prev) = self.playlist_cancel.take() {
            prev.cancel();
        }
        self.playlist_page = None;

        if !force_refresh {
            if let Some(cached) = self.artist_cache.get(&artist.id) {
                if now.saturating_duration_since(cached.fetched_at) < FEED_CACHE_TTL {
                    if let Some(prev) = self.artist_cancel.take() {
                        prev.cancel();
                    }
                    if let Some(prev) = self.artist_tab_cancel.take() {
                        prev.cancel();
                    }
                    let mut restored = cached.state.clone();
                    restored.previous_nav = previous_nav;
                    self.artist_page = Some(restored);
                    let classic = self.shell.classic_mut();
                    classic.nav = NavDestination::Artist;
                    classic.now_playing_open = false;
                    classic.pending_scroll_reset = true;
                    classic.tab_changed_this_frame = true;
                    ctx.request_repaint();
                    return;
                }
            }
        }

        self.artist_req_gen = self.artist_req_gen.wrapping_add(1);
        let gen_id = self.artist_req_gen;

        if let Some(prev) = self.artist_cancel.take() {
            prev.cancel();
        }
        if let Some(prev) = self.artist_tab_cancel.take() {
            prev.cancel();
        }
        let cancel = CancellationToken::new();
        self.artist_cancel = Some(cancel.clone());

        self.artist_page = Some(ArtistPageState {
            artist: artist.clone(),
            bio: None,
            active_tab: ArtistSubTab::TopTracks,
            top_tracks: PagedListState {
                loading: true,
                ..Default::default()
            },
            latest_tracks: PagedListState::default(),
            playlists: PagedListState::default(),
            reposts: PagedListState::default(),
            is_profile_loading: true,
            error_msg: None,
            previous_nav,
            request_gen: gen_id,
        });
        {
            let classic = self.shell.classic_mut();
            classic.nav = NavDestination::Artist;
            classic.now_playing_open = false;
            classic.pending_scroll_reset = true;
            classic.tab_changed_this_frame = true;
        }

        let sc = self.sc.clone();
        let tx = self.search_tx.clone();
        let repaint_ctx = ctx.clone();

        self.rt.spawn(async move {
            let (profile_res, top_res) = tokio::join!(
                sc.fetch_user_profile(artist.id, &cancel),
                sc.fetch_user_top_tracks_paged(artist.id, 30, &cancel),
            );
            if cancel.is_cancelled()
                || matches!(profile_res, Err(ScError::Cancelled))
                || matches!(top_res, Err(ScError::Cancelled))
            {
                return;
            }
            let (updated_artist, bio) = match profile_res {
                Ok(prof) => (prof.summary, prof.bio),
                Err(_) => (artist, None),
            };
            let outcome = match top_res {
                Ok(top_tracks) => SearchOutcome::ArtistProfileAndTopLoaded {
                    gen_id,
                    artist: updated_artist,
                    bio,
                    top_tracks,
                },
                Err(err) => SearchOutcome::ArtistPageError {
                    gen_id,
                    message: err.to_string(),
                },
            };
            let _ = tx.send(outcome);
            repaint_ctx.request_repaint();
        });
        ctx.request_repaint();
    }

    fn open_artist_page_by_name(
        &mut self,
        ctx: &egui::Context,
        artist_name: String,
        track_permalink_url: String,
    ) {
        let trimmed = artist_name.trim().to_string();
        if trimmed.is_empty() {
            return;
        }
        if let Some(existing) = self
            .search_state
            .results
            .artists
            .iter()
            .find(|a| a.username.eq_ignore_ascii_case(&trimmed))
            .cloned()
        {
            self.open_artist_page_by_summary(ctx, existing, false);
            return;
        }

        let previous_nav = {
            let classic = self.shell.classic();
            if let Some(ref pl) = self.playlist_page {
                pl.previous_nav
            } else if classic.nav == NavDestination::Artist {
                self.artist_page
                    .as_ref()
                    .map_or(NavDestination::Home, |p| p.previous_nav)
            } else {
                classic.nav
            }
        };
        if let Some(prev) = self.playlist_cancel.take() {
            prev.cancel();
        }
        self.playlist_page = None;

        self.artist_req_gen = self.artist_req_gen.wrapping_add(1);
        let gen_id = self.artist_req_gen;

        if let Some(prev) = self.artist_cancel.take() {
            prev.cancel();
        }
        if let Some(prev) = self.artist_tab_cancel.take() {
            prev.cancel();
        }
        let cancel = CancellationToken::new();
        self.artist_cancel = Some(cancel.clone());

        let profile_url = extract_sc_user_profile_url(&track_permalink_url);
        let placeholder = ArtistSummary {
            id: 0,
            username: trimmed.clone(),
            avatar_url: None,
            permalink_url: profile_url.clone().unwrap_or_default(),
            followers_count: 0,
            track_count: 0,
        };
        self.artist_page = Some(ArtistPageState {
            artist: placeholder,
            bio: None,
            active_tab: ArtistSubTab::TopTracks,
            top_tracks: PagedListState {
                loading: true,
                ..Default::default()
            },
            latest_tracks: PagedListState::default(),
            playlists: PagedListState::default(),
            reposts: PagedListState::default(),
            is_profile_loading: true,
            error_msg: None,
            previous_nav,
            request_gen: gen_id,
        });
        {
            let classic = self.shell.classic_mut();
            classic.nav = NavDestination::Artist;
            classic.now_playing_open = false;
            classic.pending_scroll_reset = true;
            classic.tab_changed_this_frame = true;
        }

        let sc = self.sc.clone();
        let tx = self.search_tx.clone();
        let repaint_ctx = ctx.clone();

        self.rt.spawn(async move {
            match resolve_artist_and_tracks_paged(&sc, &trimmed, profile_url.as_deref(), &cancel)
                .await
            {
                Ok((artist, bio, top_tracks)) => {
                    let _ = tx.send(SearchOutcome::ArtistProfileAndTopLoaded {
                        gen_id,
                        artist,
                        bio,
                        top_tracks,
                    });
                    repaint_ctx.request_repaint();
                }
                Err(ScError::Cancelled) => {}
                Err(err) => {
                    let _ = tx.send(SearchOutcome::ArtistPageError {
                        gen_id,
                        message: err.to_string(),
                    });
                    repaint_ctx.request_repaint();
                }
            }
        });
        ctx.request_repaint();
    }

    fn select_artist_tab(&mut self, ctx: &egui::Context, tab: ArtistSubTab, force: bool) {
        let Some(page) = self.artist_page.as_mut() else {
            return;
        };
        page.active_tab = tab;
        let artist_id = page.artist.id;
        let gen_id = page.request_gen;
        if artist_id == 0 {
            return;
        }
        let needs_fetch = match tab {
            ArtistSubTab::TopTracks => force || (!page.top_tracks.loaded && !page.top_tracks.loading),
            ArtistSubTab::LatestTracks => {
                force || (!page.latest_tracks.loaded && !page.latest_tracks.loading)
            }
            ArtistSubTab::Playlists => force || (!page.playlists.loaded && !page.playlists.loading),
            ArtistSubTab::Reposts => force || (!page.reposts.loaded && !page.reposts.loading),
        };
        if !needs_fetch {
            return;
        }
        // Clear all tab loading flags before cancelling the shared tab token so a superseded
        // tab never remains wedged in `loading = true` / `loading_more = true`.
        page.top_tracks.loading = false;
        page.top_tracks.loading_more = false;
        page.latest_tracks.loading = false;
        page.latest_tracks.loading_more = false;
        page.playlists.loading = false;
        page.playlists.loading_more = false;
        page.reposts.loading = false;
        page.reposts.loading_more = false;
        match tab {
            ArtistSubTab::TopTracks => page.top_tracks.loading = true,
            ArtistSubTab::LatestTracks => page.latest_tracks.loading = true,
            ArtistSubTab::Playlists => page.playlists.loading = true,
            ArtistSubTab::Reposts => page.reposts.loading = true,
        }

        if let Some(prev) = self.artist_tab_cancel.take() {
            prev.cancel();
        }
        let cancel = CancellationToken::new();
        self.artist_tab_cancel = Some(cancel.clone());
        let sc = self.sc.clone();
        let tx = self.search_tx.clone();
        let repaint_ctx = ctx.clone();

        self.rt.spawn(async move {
            let outcome = match tab {
                ArtistSubTab::TopTracks => match sc.fetch_user_top_tracks_paged(artist_id, 30, &cancel).await {
                    Ok(p) => SearchOutcome::ArtistTabLoaded {
                        gen_id,
                        tab,
                        tracks: Some(p),
                        playlists: None,
                    },
                    Err(ScError::Cancelled) => return,
                    Err(e) => SearchOutcome::ArtistTabError {
                        gen_id,
                        tab,
                        message: e.to_string(),
                    },
                },
                ArtistSubTab::LatestTracks => match sc.fetch_user_tracks_paged(artist_id, 30, &cancel).await {
                    Ok(p) => SearchOutcome::ArtistTabLoaded {
                        gen_id,
                        tab,
                        tracks: Some(p),
                        playlists: None,
                    },
                    Err(ScError::Cancelled) => return,
                    Err(e) => SearchOutcome::ArtistTabError {
                        gen_id,
                        tab,
                        message: e.to_string(),
                    },
                },
                ArtistSubTab::Playlists => match sc.fetch_user_playlists_and_albums_paged(artist_id, 30, &cancel).await {
                    Ok(p) => SearchOutcome::ArtistTabLoaded {
                        gen_id,
                        tab,
                        tracks: None,
                        playlists: Some(p),
                    },
                    Err(ScError::Cancelled) => return,
                    Err(e) => SearchOutcome::ArtistTabError {
                        gen_id,
                        tab,
                        message: e.to_string(),
                    },
                },
                ArtistSubTab::Reposts => match sc.fetch_user_reposts_paged(artist_id, 30, &cancel).await {
                    Ok(p) => SearchOutcome::ArtistTabLoaded {
                        gen_id,
                        tab,
                        tracks: Some(p),
                        playlists: None,
                    },
                    Err(ScError::Cancelled) => return,
                    Err(e) => SearchOutcome::ArtistTabError {
                        gen_id,
                        tab,
                        message: e.to_string(),
                    },
                },
            };
            let _ = tx.send(outcome);
            repaint_ctx.request_repaint();
        });
    }

    fn load_more_artist_tab(&mut self, ctx: &egui::Context, tab: ArtistSubTab) {
        let Some(page) = self.artist_page.as_mut() else {
            return;
        };
        let gen_id = page.request_gen;
        let next_href = match tab {
            ArtistSubTab::TopTracks => {
                if page.top_tracks.loading_more {
                    None
                } else {
                    page.top_tracks.next_href.clone().inspect(|_| {
                        page.top_tracks.loading_more = true;
                    })
                }
            }
            ArtistSubTab::LatestTracks => {
                if page.latest_tracks.loading_more {
                    None
                } else {
                    page.latest_tracks.next_href.clone().inspect(|_| {
                        page.latest_tracks.loading_more = true;
                    })
                }
            }
            ArtistSubTab::Playlists => {
                if page.playlists.loading_more {
                    None
                } else {
                    page.playlists.next_href.clone().inspect(|_| {
                        page.playlists.loading_more = true;
                    })
                }
            }
            ArtistSubTab::Reposts => {
                if page.reposts.loading_more {
                    None
                } else {
                    page.reposts.next_href.clone().inspect(|_| {
                        page.reposts.loading_more = true;
                    })
                }
            }
        };
        let Some(next_href) = next_href else {
            return;
        };
        // Reset loading flags on sibling tabs before cancelling the shared tab token.
        page.top_tracks.loading = false;
        page.latest_tracks.loading = false;
        page.playlists.loading = false;
        page.reposts.loading = false;
        if tab != ArtistSubTab::TopTracks {
            page.top_tracks.loading_more = false;
        }
        if tab != ArtistSubTab::LatestTracks {
            page.latest_tracks.loading_more = false;
        }
        if tab != ArtistSubTab::Playlists {
            page.playlists.loading_more = false;
        }
        if tab != ArtistSubTab::Reposts {
            page.reposts.loading_more = false;
        }

        if let Some(prev) = self.artist_tab_cancel.take() {
            prev.cancel();
        }
        let cancel = CancellationToken::new();
        self.artist_tab_cancel = Some(cancel.clone());
        let sc = self.sc.clone();
        let tx = self.search_tx.clone();
        let repaint_ctx = ctx.clone();

        self.rt.spawn(async move {
            let outcome = match tab {
                ArtistSubTab::Playlists => {
                    match sc.fetch_next_page::<PlaylistSummary>(&next_href, &cancel).await {
                        Ok(p) => SearchOutcome::ArtistMoreLoaded {
                            gen_id,
                            tab,
                            tracks: None,
                            playlists: Some(p),
                        },
                        Err(ScError::Cancelled) => return,
                        Err(e) => SearchOutcome::ArtistTabError {
                            gen_id,
                            tab,
                            message: e.to_string(),
                        },
                    }
                }
                _ => match sc.fetch_next_page::<Track>(&next_href, &cancel).await {
                    Ok(p) => SearchOutcome::ArtistMoreLoaded {
                        gen_id,
                        tab,
                        tracks: Some(p),
                        playlists: None,
                    },
                    Err(ScError::Cancelled) => return,
                    Err(e) => SearchOutcome::ArtistTabError {
                        gen_id,
                        tab,
                        message: e.to_string(),
                    },
                },
            };
            let _ = tx.send(outcome);
            repaint_ctx.request_repaint();
        });
    }

    fn submit_query(&mut self, ctx: &egui::Context, raw_query: &str, auto_play_first: bool) {
        let query = raw_query.trim().to_string();
        if query.is_empty() {
            return;
        }
        if let Some(prev) = self.playlist_cancel.take() {
            prev.cancel();
        }
        self.playlist_page = None;
        if let Some(prev) = self.artist_cancel.take() {
            prev.cancel();
        }
        if let Some(prev) = self.artist_tab_cancel.take() {
            prev.cancel();
        }
        self.artist_page = None;
        {
            let classic = self.shell.classic_mut();
            classic.search_bar.query_input = query.clone();
            classic.search_bar.suggestions_open = false;
            classic.search_bar.suggestion_selected = None;
            classic.search_bar.pending_suggest_query = None;
        }
        if let Some(prev_sug) = self.suggest_cancel.take() {
            prev_sug.cancel();
        }
        if let Some(prev) = self.search_cancel.take() {
            prev.cancel();
        }
        if let Some(prev) = self.search_tab_cancel.take() {
            prev.cancel();
        }
        if let Some(prev) = self.search_more_cancel.take() {
            prev.cancel();
        }
        let gen_id = self.search_state.start_new_query(&query);
        self.error_msg = None;
        {
            let classic = self.shell.classic_mut();
            classic.nav = NavDestination::Search;
            classic.now_playing_open = false;
            classic.pending_scroll_reset = true;
            classic.tab_changed_this_frame = true;
        }

        let cancel = CancellationToken::new();
        self.search_cancel = Some(cancel.clone());
        self.is_searching = true;

        let sc = self.sc.clone();
        let tx = self.search_tx.clone();
        let repaint_ctx = ctx.clone();

        let lang = self.lang();
        if looks_like_soundcloud_url(&query) {
            self.status_msg = crate::ui::i18n::tr(
                lang,
                "Đang giải mã link SoundCloud...",
                "Resolving SoundCloud URL...",
            )
            .to_string();
            self.rt.spawn(async move {
                let outcome = match sc.resolve_url(&query, &cancel).await {
                    Ok(ResolvedResource::Track(track)) => SearchOutcome::UnifiedSearch {
                        gen_id,
                        query,
                        status: format!(
                            "{}: {} — {}",
                            crate::ui::i18n::tr(lang, "Đã tải bài", "Loaded track"),
                            track.artist,
                            track.title
                        ),
                        results: UnifiedSearchResults {
                            top_track: Some(track.clone()),
                            tracks: vec![track],
                            artists: Vec::new(),
                            playlists: Vec::new(),
                        },
                        tracks_next_href: None,
                        playlists_next_href: None,
                        artists_next_href: None,
                        auto_play_first,
                    },
                    Ok(ResolvedResource::Playlist {
                        id,
                        system_urn,
                        title,
                        creator,
                        tracks,
                    }) => {
                        let top_track = tracks.first().cloned();
                        let playlists = vec![PlaylistSummary {
                            id,
                            system_urn,
                            title: title.clone(),
                            creator: creator.clone(),
                            artwork_url: top_track.as_ref().and_then(|t| t.artwork_url.clone()),
                            permalink_url: query.clone(),
                            track_count: tracks.len() as u64,
                            is_album: false,
                        }];
                        SearchOutcome::UnifiedSearch {
                            gen_id,
                            query,
                            status: format!(
                                "Playlist \"{title}\" • {creator} ({} {})",
                                tracks.len(),
                                crate::ui::i18n::tr(lang, "bài", "tracks")
                            ),
                            results: UnifiedSearchResults {
                                top_track,
                                tracks,
                                artists: Vec::new(),
                                playlists,
                            },
                            tracks_next_href: None,
                            playlists_next_href: None,
                            artists_next_href: None,
                            auto_play_first,
                        }
                    }
                    Ok(ResolvedResource::User {
                        id,
                        username,
                        tracks,
                    }) => {
                        let top_track = tracks.first().cloned();
                        let artists = vec![ArtistSummary {
                            id,
                            username: username.clone(),
                            avatar_url: top_track.as_ref().and_then(|t| t.artwork_url.clone()),
                            permalink_url: query.clone(),
                            followers_count: 0,
                            track_count: tracks.len() as u64,
                        }];
                        SearchOutcome::UnifiedSearch {
                            gen_id,
                            query,
                            status: format!(
                                "{} \"{username}\" ({} {})",
                                crate::ui::i18n::tr(lang, "Nghệ sĩ", "Artist"),
                                tracks.len(),
                                crate::ui::i18n::tr(lang, "bài", "tracks")
                            ),
                            results: UnifiedSearchResults {
                                top_track,
                                tracks,
                                artists,
                                playlists: Vec::new(),
                            },
                            tracks_next_href: None,
                            playlists_next_href: None,
                            artists_next_href: None,
                            auto_play_first,
                        }
                    }
                    Err(ScError::Cancelled) => SearchOutcome::Cancelled(gen_id),
                    Err(err) => SearchOutcome::Error {
                        gen_id,
                        message: err.to_string(),
                    },
                };

                let _ = tx.send(outcome);
                repaint_ctx.request_repaint();
            });
        } else {
            self.status_msg = format!(
                "{} \"{query}\"...",
                crate::ui::i18n::tr(lang, "Đang tìm", "Searching")
            );
            self.rt.spawn(async move {
                let outcome = match sc.search_all_paged(&query, &cancel).await {
                    Ok((results, tracks_next, artists_next, playlists_next)) => {
                        let status = format!(
                            "\"{query}\": {} {} • {} {} • {} {}",
                            results.tracks.len(),
                            crate::ui::i18n::tr(lang, "bài hát", "tracks"),
                            results.artists.len(),
                            crate::ui::i18n::tr(lang, "nghệ sĩ", "artists"),
                            results.playlists.len(),
                            crate::ui::i18n::tr(lang, "playlist", "playlists")
                        );
                        SearchOutcome::UnifiedSearch {
                            gen_id,
                            query,
                            results,
                            tracks_next_href: tracks_next,
                            playlists_next_href: playlists_next,
                            artists_next_href: artists_next,
                            status,
                            auto_play_first,
                        }
                    }
                    Err(ScError::Cancelled) => SearchOutcome::Cancelled(gen_id),
                    Err(err) => SearchOutcome::Error {
                        gen_id,
                        message: err.to_string(),
                    },
                };
                let _ = tx.send(outcome);
                repaint_ctx.request_repaint();
            });
        }
    }

    fn select_search_tab(&mut self, ctx: &egui::Context, tab: SearchTab) {
        self.search_state.active_tab = tab;
        if self.is_searching {
            return;
        }
        let query = self.search_state.last_query.trim().to_string();
        if query.is_empty() || looks_like_soundcloud_url(&query) || tab == SearchTab::All {
            return;
        }
        let needs_fetch = match tab {
            SearchTab::Tracks => !self.search_state.tracks_loaded && self.search_state.results.tracks.is_empty(),
            SearchTab::Playlists => !self.search_state.playlists_loaded && self.search_state.results.playlists.is_empty(),
            SearchTab::Artists => !self.search_state.artists_loaded && self.search_state.results.artists.is_empty(),
            SearchTab::All => false,
        };
        if !needs_fetch {
            return;
        }

        if let Some(prev) = self.search_tab_cancel.take() {
            prev.cancel();
        }
        let cancel = CancellationToken::new();
        self.search_tab_cancel = Some(cancel.clone());
        self.search_state.tab_loading = Some(tab);
        let gen_id = self.search_state.request_gen;
        let sc = self.sc.clone();
        let tx = self.search_tx.clone();
        let repaint_ctx = ctx.clone();

        self.rt.spawn(async move {
            let outcome = match tab {
                SearchTab::Tracks => match sc.search_tracks_paged(&query, 30, &cancel).await {
                    Ok(p) => SearchOutcome::SearchTabLoaded {
                        gen_id,
                        tab,
                        tracks: Some(p),
                        playlists: None,
                        artists: None,
                    },
                    Err(ScError::Cancelled) => return,
                    Err(e) => SearchOutcome::SearchMoreError {
                        gen_id,
                        tab,
                        message: e.to_string(),
                    },
                },
                SearchTab::Playlists => match sc.search_playlists_paged(&query, 30, &cancel).await {
                    Ok(p) => SearchOutcome::SearchTabLoaded {
                        gen_id,
                        tab,
                        tracks: None,
                        playlists: Some(p),
                        artists: None,
                    },
                    Err(ScError::Cancelled) => return,
                    Err(e) => SearchOutcome::SearchMoreError {
                        gen_id,
                        tab,
                        message: e.to_string(),
                    },
                },
                SearchTab::Artists => match sc.search_users_paged(&query, 30, &cancel).await {
                    Ok(p) => SearchOutcome::SearchTabLoaded {
                        gen_id,
                        tab,
                        tracks: None,
                        playlists: None,
                        artists: Some(p),
                    },
                    Err(ScError::Cancelled) => return,
                    Err(e) => SearchOutcome::SearchMoreError {
                        gen_id,
                        tab,
                        message: e.to_string(),
                    },
                },
                SearchTab::All => return,
            };
            let _ = tx.send(outcome);
            repaint_ctx.request_repaint();
        });
    }

    fn load_more_search(&mut self, ctx: &egui::Context, tab: SearchTab) {
        if self.search_state.loading_more_tab.is_some() {
            return;
        }
        let next_href = match tab {
            SearchTab::All | SearchTab::Tracks => self.search_state.tracks_next_href.clone(),
            SearchTab::Playlists => self.search_state.playlists_next_href.clone(),
            SearchTab::Artists => self.search_state.artists_next_href.clone(),
        };
        let Some(next_href) = next_href else {
            return;
        };

        if let Some(prev) = self.search_more_cancel.take() {
            prev.cancel();
        }
        let cancel = CancellationToken::new();
        self.search_more_cancel = Some(cancel.clone());
        self.search_state.loading_more_tab = Some(tab);
        let gen_id = self.search_state.request_gen;
        let sc = self.sc.clone();
        let tx = self.search_tx.clone();
        let repaint_ctx = ctx.clone();

        self.rt.spawn(async move {
            let outcome = match tab {
                SearchTab::All | SearchTab::Tracks => {
                    match sc.fetch_next_page::<Track>(&next_href, &cancel).await {
                        Ok(p) => SearchOutcome::SearchMoreLoaded {
                            gen_id,
                            tab,
                            tracks: Some(p),
                            playlists: None,
                            artists: None,
                        },
                        Err(ScError::Cancelled) => return,
                        Err(e) => SearchOutcome::SearchMoreError {
                            gen_id,
                            tab,
                            message: e.to_string(),
                        },
                    }
                }
                SearchTab::Playlists => {
                    match sc.fetch_next_page::<PlaylistSummary>(&next_href, &cancel).await {
                        Ok(p) => SearchOutcome::SearchMoreLoaded {
                            gen_id,
                            tab,
                            tracks: None,
                            playlists: Some(p),
                            artists: None,
                        },
                        Err(ScError::Cancelled) => return,
                        Err(e) => SearchOutcome::SearchMoreError {
                            gen_id,
                            tab,
                            message: e.to_string(),
                        },
                    }
                }
                SearchTab::Artists => {
                    match sc.fetch_next_page::<ArtistSummary>(&next_href, &cancel).await {
                        Ok(p) => SearchOutcome::SearchMoreLoaded {
                            gen_id,
                            tab,
                            tracks: None,
                            playlists: None,
                            artists: Some(p),
                        },
                        Err(ScError::Cancelled) => return,
                        Err(e) => SearchOutcome::SearchMoreError {
                            gen_id,
                            tab,
                            message: e.to_string(),
                        },
                    }
                }
            };
            let _ = tx.send(outcome);
            repaint_ctx.request_repaint();
        });
    }

    fn open_playlist_page(
        &mut self,
        ctx: &egui::Context,
        playlist: PlaylistSummary,
        force_refresh: bool,
    ) {
        let now = Instant::now();
        let previous_nav = if let Some(ref cur) = self.playlist_page {
            cur.previous_nav
        } else {
            self.shell.classic().nav
        };
        self.shell.classic_mut().now_playing_open = false;
        self.shell.classic_mut().pending_scroll_reset = true;
        self.shell.classic_mut().tab_changed_this_frame = true;

        if !force_refresh {
            if let Some(cached) = self.playlist_cache.get(&playlist.id) {
                if now.saturating_duration_since(cached.fetched_at) < FEED_CACHE_TTL {
                    if let Some(prev) = self.playlist_cancel.take() {
                        prev.cancel();
                    }
                    let mut restored = cached.state.clone();
                    restored.previous_nav = previous_nav;
                    self.playlist_page = Some(restored);
                    ctx.request_repaint();
                    return;
                }
            }
        }

        if let Some(prev) = self.playlist_cancel.take() {
            prev.cancel();
        }
        let cancel = CancellationToken::new();
        self.playlist_cancel = Some(cancel.clone());
        self.playlist_req_gen = self.playlist_req_gen.wrapping_add(1);
        let gen_id = self.playlist_req_gen;
        let playlist_id = playlist.id;
        let system_urn = playlist.system_urn.clone();
        let total_expected = playlist.track_count as usize;

        self.playlist_page = Some(PlaylistPageState {
            playlist,
            slots: Vec::new(),
            tracks: Vec::new(),
            hydrated_map: HashMap::new(),
            total_expected,
            hydrated_count: 0,
            is_initial_loading: true,
            is_hydrating_more: false,
            error_msg: None,
            previous_nav,
            request_gen: gen_id,
        });

        let sc = self.sc.clone();
        let tx = self.search_tx.clone();
        let repaint_ctx = ctx.clone();

        self.rt.spawn(async move {
            let raw_res = if let Some(ref urn) = system_urn {
                sc.fetch_system_playlist_raw(urn, &cancel).await
            } else {
                sc.fetch_playlist_raw(playlist_id, &cancel).await
            };
            let raw = match raw_res {
                Ok(raw) => raw,
                Err(ScError::Cancelled) => return,
                Err(err) => {
                    let _ = tx.send(SearchOutcome::PlaylistPageError {
                        gen_id,
                        playlist_id,
                        message: err.to_string(),
                    });
                    repaint_ctx.request_repaint();
                    return;
                }
            };
            let missing_ids = raw.missing_ids.clone();
            let _ = tx.send(SearchOutcome::PlaylistRawLoaded {
                gen_id,
                playlist_id,
                raw,
            });
            repaint_ctx.request_repaint();

            if !missing_ids.is_empty() {
                let chunks: Vec<Vec<u64>> = missing_ids
                    .chunks(HYDRATE_BATCH_SIZE)
                    .map(|c| c.to_vec())
                    .collect();
                let mut stream = fut_stream::iter(chunks)
                    .map(|chunk| {
                        let sc = &sc;
                        let cancel = &cancel;
                        async move { sc.hydrate_tracks_by_ids(&chunk, cancel).await }
                    })
                    .buffer_unordered(3);

                while let Some(res) = stream.next().await {
                    if cancel.is_cancelled() {
                        return;
                    }
                    match res {
                        Ok(tracks) if !tracks.is_empty() => {
                            let _ = tx.send(SearchOutcome::PlaylistBatchHydrated {
                                gen_id,
                                playlist_id,
                                tracks,
                            });
                            repaint_ctx.request_repaint();
                        }
                        Ok(_) => {}
                        Err(ScError::Cancelled) => return,
                        Err(err) => {
                            tracing::warn!("playlist {playlist_id} batch hydrate warning: {err}");
                        }
                    }
                }
            }

            if !cancel.is_cancelled() {
                let _ = tx.send(SearchOutcome::PlaylistHydrationDone {
                    gen_id,
                    playlist_id,
                });
                repaint_ctx.request_repaint();
            }
        });
        ctx.request_repaint();
    }

    fn cancel_pending_play_playlist(&mut self) {
        if let Some(prev) = self.play_playlist_cancel.take() {
            prev.cancel();
        }
        self.play_playlist_req_gen = self.play_playlist_req_gen.wrapping_add(1);
    }

    fn play_playlist_immediately(&mut self, ctx: &egui::Context, playlist: PlaylistSummary) {
        self.cancel_pending_play_playlist();
        let now = Instant::now();
        let cached_tracks = self.playlist_cache.get(&playlist.id).and_then(|cached| {
            (now.saturating_duration_since(cached.fetched_at) < FEED_CACHE_TTL
                && !cached.state.tracks.is_empty())
            .then(|| cached.state.tracks.clone())
        });
        if let Some(tracks) = cached_tracks {
            self.shell.classic_mut().seek_latch.clear();
            self.cancel_auto_vibe_refill();
            self.auto_vibe_last_triggered = None;
            self.engine.set_queue_and_play(tracks, 0);
            ctx.request_repaint();
            return;
        }

        let cancel = CancellationToken::new();
        self.play_playlist_cancel = Some(cancel.clone());
        let gen_id = self.play_playlist_req_gen;
        let sc = self.sc.clone();
        let tx = self.search_tx.clone();
        let repaint_ctx = ctx.clone();

        self.rt.spawn(async move {
            let res = if let Some(ref urn) = playlist.system_urn {
                sc.fetch_system_playlist(urn, &cancel).await
            } else {
                sc.fetch_playlist_tracks(playlist.id, &cancel)
                    .await
                    .map(|tracks| (playlist.clone(), tracks))
            };
            match res {
                Ok((summary, tracks)) => {
                    let _ = tx.send(SearchOutcome::PlayPlaylistLoaded {
                        gen_id,
                        playlist: summary,
                        tracks,
                    });
                    repaint_ctx.request_repaint();
                }
                Err(ScError::Cancelled) => {}
                Err(err) => {
                    let _ = tx.send(SearchOutcome::PlayPlaylistError {
                        gen_id,
                        message: err.to_string(),
                    });
                    repaint_ctx.request_repaint();
                }
            }
        });
    }

    fn spawn_background_resolve_and_play(&self, ctx: &egui::Context, permalink_url: &str) {
        let url = permalink_url.to_string();
        let sc = self.sc.clone();
        let tx = self.search_tx.clone();
        let repaint_ctx = ctx.clone();
        let cancel = CancellationToken::new();

        self.rt.spawn(async move {
            if let Ok(ResolvedResource::Track(track)) = sc.resolve_url(&url, &cancel).await {
                let _ = tx.send(SearchOutcome::BackgroundPlayTrack(track));
                repaint_ctx.request_repaint();
            }
        });
    }

    fn has_queued_next_track(state: &AudioState) -> bool {
        let Some(idx) = state.queue_index else {
            return false;
        };
        if state.queue.is_empty() || idx >= state.queue.len() {
            return false;
        }
        idx + 1 < state.queue.len() || state.repeat_mode != RepeatMode::Off
    }

    fn cancel_auto_vibe_refill(&mut self) {
        if let Some(prev) = self.auto_vibe_cancel.take() {
            prev.cancel();
        }
        self.auto_vibe_loading = false;
        self.auto_vibe_play_on_arrival = false;
        self.auto_vibe_seed_id = None;
    }

    fn maybe_trigger_auto_vibe(&mut self, ctx: &egui::Context, state: &AudioState) {
        if !should_trigger_auto_vibe(state) {
            if self.auto_vibe_loading && !self.auto_vibe_play_on_arrival {
                self.cancel_auto_vibe_refill();
            }
            return;
        }
        let Some(seed) = state.loading_track.as_ref().or(state.active_track.as_ref()) else {
            return;
        };
        if self.auto_vibe_last_triggered.is_some_and(|(id, at)| {
            id == seed.id && at.elapsed() < Duration::from_secs(30)
        }) {
            return;
        }
        self.auto_vibe_last_triggered = Some((seed.id, Instant::now()));
        let seed_cloned = seed.clone();
        self.spawn_auto_vibe_refill(ctx, &seed_cloned, false);
    }

    fn insert_np_related_cache(&mut self, seed_id: u64, tracks: Vec<Track>) {
        let mut seen = std::collections::HashSet::with_capacity(tracks.len());
        let deduped: Vec<Track> = tracks
            .into_iter()
            .filter(|t| t.id != seed_id && seen.insert(t.id))
            .collect();
        if !self.np_related_cache.contains_key(&seed_id) {
            if self.np_related_order.len() >= 16 {
                if let Some(oldest) = self.np_related_order.pop_front() {
                    self.np_related_cache.remove(&oldest);
                }
            }
            self.np_related_order.push_back(seed_id);
        }
        self.np_related_cache.insert(seed_id, deduped);
    }

    fn maybe_fetch_np_related(&mut self, ctx: &egui::Context, state: &AudioState) {
        let tab_open = {
            let classic = self.shell.classic();
            classic.now_playing_open && classic.np_tab == NpTab::Related
        };
        let Some(seed_id) = related_fetch_target(
            tab_open,
            state.active_track.as_ref().map(|t| t.id),
            state.loading_track.as_ref().map(|t| t.id),
            |id| self.np_related_cache.contains_key(&id),
            self.np_related_loading_for,
        ) else {
            return;
        };
        if let Some(prev) = self.np_related_cancel.take() {
            prev.cancel();
        }
        let cancel = CancellationToken::new();
        self.np_related_cancel = Some(cancel.clone());
        self.np_related_loading_for = Some(seed_id);
        let sc = self.sc.clone();
        let tx = self.search_tx.clone();
        let ctx_clone = ctx.clone();
        self.rt.spawn(async move {
            match sc
                .fetch_related_tracks(seed_id, bong::sc_api::AUTO_VIBE_RELATED_LIMIT, &cancel)
                .await
            {
                Ok(tracks) if !cancel.is_cancelled() => {
                    let _ = tx.send(SearchOutcome::NowPlayingRelated { seed_id, tracks });
                    ctx_clone.request_repaint();
                }
                _ => {
                    if !cancel.is_cancelled() {
                        let _ = tx.send(SearchOutcome::NowPlayingRelatedError { seed_id });
                        ctx_clone.request_repaint();
                    }
                }
            }
        });
    }

    fn collect_np_artist_tracks(&self, active: &Track, related_tracks: &[Track]) -> Vec<Track> {
        let target = active.artist.trim();
        if target.is_empty() {
            return Vec::new();
        }
        let mut seen = HashSet::new();
        seen.insert(active.id);
        let mut out = Vec::new();
        let mut push_if_match = |t: &Track| {
            if out.len() < 10
                && t.artist.trim().eq_ignore_ascii_case(target)
                && seen.insert(t.id)
            {
                out.push(t.clone());
            }
        };
        for t in related_tracks {
            push_if_match(t);
        }
        if let Some(ref page) = self.artist_page {
            for t in &page.top_tracks.items {
                push_if_match(t);
            }
            for t in &page.latest_tracks.items {
                push_if_match(t);
            }
        }
        for t in &self.home_feed.quick_picks {
            push_if_match(t);
        }
        for t in &self.home_feed.artist_picks {
            push_if_match(t);
        }
        for t in &self.liked_tracks {
            push_if_match(t);
        }
        for t in &self.search_state.results.tracks {
            push_if_match(t);
        }
        for page in self.explore_state.pages.values() {
            for t in &page.tracks {
                push_if_match(t);
            }
        }
        for entry in &self.history {
            if out.len() >= 10 {
                break;
            }
            if entry.artist.trim().eq_ignore_ascii_case(target) && seen.insert(entry.track_id) {
                out.push(entry.to_track());
            }
        }
        out
    }

    fn spawn_auto_vibe_refill(
        &mut self,
        ctx: &egui::Context,
        seed_track: &Track,
        play_on_arrival: bool,
    ) {
        let seed_id = seed_track.id;
        if self.auto_vibe_loading && self.auto_vibe_seed_id == Some(seed_id) {
            if play_on_arrival {
                self.auto_vibe_play_on_arrival = true;
            }
            return;
        }
        if let Some(prev) = self.auto_vibe_cancel.take() {
            prev.cancel();
        }
        self.auto_vibe_req_gen = self.auto_vibe_req_gen.wrapping_add(1);
        let gen_id = self.auto_vibe_req_gen;
        let cancel = CancellationToken::new();
        self.auto_vibe_cancel = Some(cancel.clone());
        self.auto_vibe_seed_id = Some(seed_id);
        self.auto_vibe_loading = true;
        self.auto_vibe_play_on_arrival = play_on_arrival;

        let snap = self.engine.snapshot();
        let existing_ids: HashSet<u64> = snap
            .queue
            .iter()
            .map(|t| t.id)
            .chain(std::iter::once(seed_id))
            .collect();
        let recent_ids: HashSet<u64> = self.history.iter().take(50).map(|e| e.track_id).collect();
        let existing_upcoming = snap
            .queue_index
            .map(|idx| snap.queue.len().saturating_sub(idx + 1))
            .unwrap_or(0);
        let fallback_seeds: Vec<u64> = snap
            .queue
            .iter()
            .rev()
            .map(|t| t.id)
            .chain(self.history.iter().take(10).map(|e| e.track_id))
            .filter(|&id| id != seed_id)
            .collect();

        let seed_tracks =
            collect_auto_vibe_seed_tracks(&snap.queue, snap.queue_index, seed_track);
        let sc = self.sc.clone();
        let tx = self.search_tx.clone();
        let ctx_clone = ctx.clone();
        self.rt.spawn(async move {
            let cancel_req = cancel.clone();
            let res = bong::sc_api::fetch_auto_vibe_backfill_with_seeds(
                &seed_tracks,
                &existing_ids,
                &recent_ids,
                existing_upcoming,
                &fallback_seeds,
                move |s, limit| {
                    let sc = sc.clone();
                    let cancel_req = cancel_req.clone();
                    async move { sc.fetch_related_tracks(s, limit, &cancel_req).await }
                },
            )
            .await;
            match res {
                Ok((tracks, first_page_raw)) if !cancel.is_cancelled() => {
                    let _ = tx.send(SearchOutcome::AutoVibeRefill {
                        gen_id,
                        seed_id,
                        tracks,
                        first_page_raw,
                    });
                    ctx_clone.request_repaint();
                }
                _ => {
                    if !cancel.is_cancelled() {
                        let _ = tx.send(SearchOutcome::AutoVibeError { gen_id });
                        ctx_clone.request_repaint();
                    }
                }
            }
        });
    }

    fn advance_next_or_auto_vibe(&mut self, ctx: &egui::Context, state: &AudioState) {
        self.shell.classic_mut().seek_latch.clear();
        if Self::has_queued_next_track(state) {
            self.engine.next();
        } else if state.queue_index.is_none() && !state.queue.is_empty() {
            self.engine.play_queue_index(0);
        } else if state.auto_radio_enabled {
            if let Some(seed) = state.loading_track.as_ref().or(state.active_track.as_ref()) {
                self.spawn_auto_vibe_refill(ctx, seed, true);
                ctx.request_repaint();
            } else {
                self.engine.next();
            }
        } else {
            self.engine.next();
        }
    }

    fn maybe_spawn_autocomplete(&mut self, ctx: &egui::Context) {
        let (gen_id, query) = {
            let search_bar = &mut self.shell.classic_mut().search_bar;
            let Some(ref typed_at) = search_bar.last_typed_at else {
                return;
            };
            if typed_at.elapsed() < Duration::from_millis(SEARCH_DEBOUNCE_MS) {
                return;
            }
            let Some(query) = search_bar.pending_suggest_query.take() else {
                return;
            };
            search_bar.last_typed_at = None;

            if query.trim().len() < 2 || looks_like_soundcloud_url(&query) {
                return;
            }

            search_bar.suggest_gen = search_bar.suggest_gen.wrapping_add(1);
            (search_bar.suggest_gen, query)
        };

        if let Some(prev) = self.suggest_cancel.take() {
            prev.cancel();
        }
        let cancel = CancellationToken::new();
        self.suggest_cancel = Some(cancel.clone());

        let sc = self.sc.clone();
        let tx = self.suggest_tx.clone();
        let repaint_ctx = ctx.clone();

        self.rt.spawn(async move {
            // Silent fallback on network or rate-limit errors (never blocks manual Enter search).
            if let Ok(suggestions) = sc
                .search_suggestions(&query, AUTOCOMPLETE_LIMIT, &cancel)
                .await
            {
                if !cancel.is_cancelled() {
                    let _ = tx.send(SuggestOutcome {
                        gen_id,
                        suggestions,
                    });
                    repaint_ctx.request_repaint();
                }
            }
        });
    }

    fn cache_active_artist_page(&mut self) {
        if let Some(ref page) = self.artist_page {
            if page.artist.id > 0 && !page.is_loading_any() {
                insert_lru_cache(
                    &mut self.artist_cache,
                    &mut self.artist_cache_order,
                    ARTIST_CACHE_CAP,
                    page.artist.id,
                    CachedArtistPage {
                        fetched_at: Instant::now(),
                        state: page.clone(),
                    },
                );
            }
        }
    }

    fn poll_async_results(&mut self) {
        while let Ok(msg) = self.search_rx.try_recv() {
            match msg {
                SearchOutcome::BackgroundPlayTrack(track) => {
                    self.engine.play_track_now(track);
                }
                SearchOutcome::Cancelled(gen_id) => {
                    if gen_id == self.search_state.request_gen {
                        self.is_searching = false;
                    }
                }
                SearchOutcome::UnifiedSearch {
                    gen_id,
                    query,
                    results,
                    tracks_next_href,
                    playlists_next_href,
                    artists_next_href,
                    status,
                    auto_play_first,
                } => {
                    if gen_id != self.search_state.request_gen {
                        continue;
                    }
                    self.is_searching = false;
                    self.status_msg = status;
                    self.search_state.last_query = query;
                    self.search_state.tracks_next_href = tracks_next_href;
                    self.search_state.playlists_next_href = playlists_next_href;
                    self.search_state.artists_next_href = artists_next_href;
                    self.search_state.tracks_loaded = true;
                    self.search_state.playlists_loaded = true;
                    self.search_state.artists_loaded = true;
                    self.search_state.tab_loading = None;
                    self.search_state.loading_more_tab = None;
                    if auto_play_first && !results.tracks.is_empty() {
                        self.engine.set_queue_and_play(results.tracks.clone(), 0);
                    }
                    self.search_state.results = results;
                }
                SearchOutcome::SearchTabLoaded {
                    gen_id,
                    tab,
                    tracks,
                    playlists,
                    artists,
                } => {
                    if gen_id != self.search_state.request_gen {
                        continue;
                    }
                    if self.search_state.tab_loading == Some(tab) {
                        self.search_state.tab_loading = None;
                    }
                    self.error_msg = None;
                    if let Some(p) = tracks {
                        self.search_state.results.tracks = p.items;
                        self.search_state.tracks_next_href = p.next_href;
                        self.search_state.tracks_loaded = true;
                    }
                    if let Some(p) = playlists {
                        self.search_state.results.playlists = p.items;
                        self.search_state.playlists_next_href = p.next_href;
                        self.search_state.playlists_loaded = true;
                    }
                    if let Some(p) = artists {
                        self.search_state.results.artists = p.items;
                        self.search_state.artists_next_href = p.next_href;
                        self.search_state.artists_loaded = true;
                    }
                }
                SearchOutcome::SearchMoreLoaded {
                    gen_id,
                    tab,
                    tracks,
                    playlists,
                    artists,
                } => {
                    if gen_id != self.search_state.request_gen {
                        continue;
                    }
                    if self.search_state.loading_more_tab == Some(tab) {
                        self.search_state.loading_more_tab = None;
                    }
                    self.error_msg = None;
                    if let Some(p) = tracks {
                        let mut seen: HashSet<u64> =
                            self.search_state.results.tracks.iter().map(|t| t.id).collect();
                        for t in p.items {
                            if self.search_state.results.tracks.len() >= MAX_PAGED_ITEMS {
                                break;
                            }
                            if seen.insert(t.id) {
                                self.search_state.results.tracks.push(t);
                            }
                        }
                        self.search_state.tracks_next_href =
                            if self.search_state.results.tracks.len() >= MAX_PAGED_ITEMS {
                                None
                            } else {
                                p.next_href
                            };
                    }
                    if let Some(p) = playlists {
                        let mut seen: HashSet<u64> = self
                            .search_state
                            .results
                            .playlists
                            .iter()
                            .map(|pl| pl.id)
                            .collect();
                        for pl in p.items {
                            if self.search_state.results.playlists.len() >= MAX_PAGED_ITEMS {
                                break;
                            }
                            if seen.insert(pl.id) {
                                self.search_state.results.playlists.push(pl);
                            }
                        }
                        self.search_state.playlists_next_href =
                            if self.search_state.results.playlists.len() >= MAX_PAGED_ITEMS {
                                None
                            } else {
                                p.next_href
                            };
                    }
                    if let Some(p) = artists {
                        let mut seen: HashSet<u64> =
                            self.search_state.results.artists.iter().map(|a| a.id).collect();
                        for a in p.items {
                            if self.search_state.results.artists.len() >= MAX_PAGED_ITEMS {
                                break;
                            }
                            if seen.insert(a.id) {
                                self.search_state.results.artists.push(a);
                            }
                        }
                        self.search_state.artists_next_href =
                            if self.search_state.results.artists.len() >= MAX_PAGED_ITEMS {
                                None
                            } else {
                                p.next_href
                            };
                    }
                }
                SearchOutcome::SearchMoreError {
                    gen_id,
                    tab,
                    message,
                } => {
                    if gen_id == self.search_state.request_gen {
                        if self.search_state.tab_loading == Some(tab) {
                            self.search_state.tab_loading = None;
                        }
                        if self.search_state.loading_more_tab == Some(tab) {
                            self.search_state.loading_more_tab = None;
                        }
                        self.error_msg = Some(message);
                    }
                }
                SearchOutcome::ArtistProfileAndTopLoaded {
                    gen_id,
                    artist,
                    bio,
                    top_tracks,
                } => {
                    if let Some(page) = self.artist_page.as_mut() {
                        if page.request_gen == gen_id {
                            page.artist = artist;
                            page.bio = bio;
                            page.is_profile_loading = false;
                            page.top_tracks = PagedListState {
                                items: top_tracks.items,
                                next_href: top_tracks.next_href,
                                loaded: true,
                                loading: false,
                                loading_more: false,
                            };
                            page.error_msg = None;
                        }
                    }
                    self.cache_active_artist_page();
                }
                SearchOutcome::ArtistTabLoaded {
                    gen_id,
                    tab,
                    tracks,
                    playlists,
                } => {
                    if let Some(page) = self.artist_page.as_mut() {
                        if page.request_gen == gen_id {
                            match tab {
                                ArtistSubTab::TopTracks => {
                                    if let Some(p) = tracks {
                                        page.top_tracks = PagedListState {
                                            items: p.items,
                                            next_href: p.next_href,
                                            loaded: true,
                                            loading: false,
                                            loading_more: false,
                                        };
                                    }
                                }
                                ArtistSubTab::LatestTracks => {
                                    if let Some(p) = tracks {
                                        page.latest_tracks = PagedListState {
                                            items: p.items,
                                            next_href: p.next_href,
                                            loaded: true,
                                            loading: false,
                                            loading_more: false,
                                        };
                                    }
                                }
                                ArtistSubTab::Reposts => {
                                    if let Some(p) = tracks {
                                        page.reposts = PagedListState {
                                            items: p.items,
                                            next_href: p.next_href,
                                            loaded: true,
                                            loading: false,
                                            loading_more: false,
                                        };
                                    }
                                }
                                ArtistSubTab::Playlists => {
                                    if let Some(p) = playlists {
                                        page.playlists = PagedListState {
                                            items: p.items,
                                            next_href: p.next_href,
                                            loaded: true,
                                            loading: false,
                                            loading_more: false,
                                        };
                                    }
                                }
                            }
                            page.error_msg = None;
                        }
                    }
                    self.cache_active_artist_page();
                }
                SearchOutcome::ArtistMoreLoaded {
                    gen_id,
                    tab,
                    tracks,
                    playlists,
                } => {
                    if let Some(page) = self.artist_page.as_mut() {
                        if page.request_gen == gen_id {
                            match tab {
                                ArtistSubTab::TopTracks => {
                                    page.top_tracks.loading_more = false;
                                    if let Some(p) = tracks {
                                        let mut seen: HashSet<u64> =
                                            page.top_tracks.items.iter().map(|t| t.id).collect();
                                        for t in p.items {
                                            if page.top_tracks.items.len() >= MAX_PAGED_ITEMS {
                                                break;
                                            }
                                            if seen.insert(t.id) {
                                                page.top_tracks.items.push(t);
                                            }
                                        }
                                        page.top_tracks.next_href =
                                            if page.top_tracks.items.len() >= MAX_PAGED_ITEMS {
                                                None
                                            } else {
                                                p.next_href
                                            };
                                    }
                                }
                                ArtistSubTab::LatestTracks => {
                                    page.latest_tracks.loading_more = false;
                                    if let Some(p) = tracks {
                                        let mut seen: HashSet<u64> =
                                            page.latest_tracks.items.iter().map(|t| t.id).collect();
                                        for t in p.items {
                                            if page.latest_tracks.items.len() >= MAX_PAGED_ITEMS {
                                                break;
                                            }
                                            if seen.insert(t.id) {
                                                page.latest_tracks.items.push(t);
                                            }
                                        }
                                        page.latest_tracks.next_href =
                                            if page.latest_tracks.items.len() >= MAX_PAGED_ITEMS {
                                                None
                                            } else {
                                                p.next_href
                                            };
                                    }
                                }
                                ArtistSubTab::Reposts => {
                                    page.reposts.loading_more = false;
                                    if let Some(p) = tracks {
                                        let mut seen: HashSet<u64> =
                                            page.reposts.items.iter().map(|t| t.id).collect();
                                        for t in p.items {
                                            if page.reposts.items.len() >= MAX_PAGED_ITEMS {
                                                break;
                                            }
                                            if seen.insert(t.id) {
                                                page.reposts.items.push(t);
                                            }
                                        }
                                        page.reposts.next_href =
                                            if page.reposts.items.len() >= MAX_PAGED_ITEMS {
                                                None
                                            } else {
                                                p.next_href
                                            };
                                    }
                                }
                                ArtistSubTab::Playlists => {
                                    page.playlists.loading_more = false;
                                    if let Some(p) = playlists {
                                        let mut seen: HashSet<u64> =
                                            page.playlists.items.iter().map(|pl| pl.id).collect();
                                        for pl in p.items {
                                            if page.playlists.items.len() >= MAX_PAGED_ITEMS {
                                                break;
                                            }
                                            if seen.insert(pl.id) {
                                                page.playlists.items.push(pl);
                                            }
                                        }
                                        page.playlists.next_href =
                                            if page.playlists.items.len() >= MAX_PAGED_ITEMS {
                                                None
                                            } else {
                                                p.next_href
                                            };
                                    }
                                }
                            }
                            page.error_msg = None;
                        }
                    }
                    self.cache_active_artist_page();
                }
                SearchOutcome::ArtistTabError {
                    gen_id,
                    tab,
                    message,
                } => {
                    if let Some(page) = self.artist_page.as_mut() {
                        if page.request_gen == gen_id {
                            match tab {
                                ArtistSubTab::TopTracks => {
                                    page.top_tracks.loading = false;
                                    page.top_tracks.loading_more = false;
                                }
                                ArtistSubTab::LatestTracks => {
                                    page.latest_tracks.loading = false;
                                    page.latest_tracks.loading_more = false;
                                }
                                ArtistSubTab::Playlists => {
                                    page.playlists.loading = false;
                                    page.playlists.loading_more = false;
                                }
                                ArtistSubTab::Reposts => {
                                    page.reposts.loading = false;
                                    page.reposts.loading_more = false;
                                }
                            }
                            page.error_msg = Some(message);
                        }
                    }
                }
                SearchOutcome::ArtistPageError { gen_id, message } => {
                    if let Some(page) = self.artist_page.as_mut() {
                        if page.request_gen == gen_id {
                            page.is_profile_loading = false;
                            page.top_tracks.loading = false;
                            page.error_msg = Some(message);
                        }
                    }
                }
                SearchOutcome::PlaylistRawLoaded {
                    gen_id,
                    playlist_id,
                    raw,
                } => {
                    let mut cache_now = None;
                    if let Some(page) = self.playlist_page.as_mut() {
                        if page.request_gen == gen_id && page.playlist.id == playlist_id {
                            let has_missing = !raw.missing_ids.is_empty();
                            page.playlist = raw.summary;
                            page.slots = raw.slots;
                            page.tracks =
                                merge_hydrated_playlist_tracks(&page.slots, &page.hydrated_map);
                            page.total_expected = page.slots.len();
                            page.hydrated_count = page.tracks.len();
                            page.is_initial_loading = false;
                            page.is_hydrating_more = has_missing;
                            page.error_msg = None;
                            if !has_missing {
                                page.deduplicate_hydrated();
                                cache_now = Some(page.clone());
                            }
                        }
                    }
                    if let Some(state) = cache_now {
                        insert_lru_cache(
                            &mut self.playlist_cache,
                            &mut self.playlist_cache_order,
                            PLAYLIST_CACHE_CAP,
                            playlist_id,
                            CachedPlaylistPage {
                                fetched_at: Instant::now(),
                                state,
                            },
                        );
                    }
                }
                SearchOutcome::PlaylistBatchHydrated {
                    gen_id,
                    playlist_id,
                    tracks,
                } => {
                    if let Some(page) = self.playlist_page.as_mut() {
                        if page.request_gen == gen_id && page.playlist.id == playlist_id {
                            for t in tracks {
                                page.hydrated_map.insert(t.id, t);
                            }
                            page.tracks =
                                merge_hydrated_playlist_tracks(&page.slots, &page.hydrated_map);
                            page.hydrated_count = page.tracks.len();
                        }
                    }
                }
                SearchOutcome::PlaylistHydrationDone {
                    gen_id,
                    playlist_id,
                } => {
                    let mut cache_now = None;
                    if let Some(page) = self.playlist_page.as_mut() {
                        if page.request_gen == gen_id && page.playlist.id == playlist_id {
                            page.is_initial_loading = false;
                            page.is_hydrating_more = false;
                            page.hydrated_count = page.tracks.len();
                            page.deduplicate_hydrated();
                            cache_now = Some(page.clone());
                        }
                    }
                    if let Some(state) = cache_now {
                        insert_lru_cache(
                            &mut self.playlist_cache,
                            &mut self.playlist_cache_order,
                            PLAYLIST_CACHE_CAP,
                            playlist_id,
                            CachedPlaylistPage {
                                fetched_at: Instant::now(),
                                state,
                            },
                        );
                    }
                }
                SearchOutcome::PlaylistPageError {
                    gen_id,
                    playlist_id,
                    message,
                } => {
                    if let Some(page) = self.playlist_page.as_mut() {
                        if page.request_gen == gen_id && page.playlist.id == playlist_id {
                            page.is_initial_loading = false;
                            page.is_hydrating_more = false;
                            page.error_msg = Some(message);
                        }
                    }
                }
                SearchOutcome::PlayPlaylistLoaded {
                    gen_id,
                    playlist,
                    tracks,
                } => {
                    if gen_id != self.play_playlist_req_gen {
                        continue;
                    }
                    self.play_playlist_cancel = None;
                    let total_expected = tracks.len();
                    let cached_state = PlaylistPageState {
                        playlist: playlist.clone(),
                        slots: Vec::new(),
                        tracks: tracks.clone(),
                        hydrated_map: HashMap::new(),
                        total_expected,
                        hydrated_count: total_expected,
                        is_initial_loading: false,
                        is_hydrating_more: false,
                        error_msg: None,
                        previous_nav: self.shell.classic().nav,
                        request_gen: 0,
                    };
                    insert_lru_cache(
                        &mut self.playlist_cache,
                        &mut self.playlist_cache_order,
                        PLAYLIST_CACHE_CAP,
                        playlist.id,
                        CachedPlaylistPage {
                            fetched_at: Instant::now(),
                            state: cached_state,
                        },
                    );
                    if !tracks.is_empty() {
                        self.shell.classic_mut().seek_latch.clear();
                        self.cancel_auto_vibe_refill();
                        self.auto_vibe_last_triggered = None;
                        self.engine.set_queue_and_play(tracks, 0);
                    }
                }
                SearchOutcome::PlayPlaylistError { gen_id, message } => {
                    if gen_id == self.play_playlist_req_gen {
                        self.play_playlist_cancel = None;
                        self.error_msg = Some(message);
                    }
                }
                SearchOutcome::HomeFeedLoaded {
                    gen_id,
                    quick_picks,
                    mixed_selections,
                    artist_picks,
                    artist_pick_names,
                    had_network_error,
                } => {
                    if gen_id != self.home_feed.request_gen {
                        continue;
                    }
                    if !quick_picks.is_empty() || !had_network_error {
                        self.home_feed.quick_picks = quick_picks;
                    }
                    if !mixed_selections.is_empty() || !had_network_error {
                        self.home_feed.mixed_selections = mixed_selections;
                    }
                    if !artist_picks.is_empty() || !had_network_error {
                        self.home_feed.artist_picks = artist_picks;
                        self.home_feed.artist_pick_names = artist_pick_names;
                    }
                    self.home_feed.is_loading = false;
                    self.home_feed.last_fetched_at = Some(Instant::now());
                    self.home_feed.error_msg = None;
                }
                SearchOutcome::HomeFeedError { gen_id, message } => {
                    if gen_id == self.home_feed.request_gen {
                        self.home_feed.is_loading = false;
                        self.home_feed.last_attempted_at = Some(Instant::now());
                        self.home_feed.error_msg = Some(message);
                    }
                }
                SearchOutcome::ExploreChartLoaded {
                    gen_id,
                    kind,
                    genre_id,
                    page,
                } => {
                    if gen_id != self.explore_state.request_gen {
                        continue;
                    }
                    if self.explore_state.loading_key == Some((kind, genre_id)) {
                        self.explore_state.loading_key = None;
                    }
                    self.explore_state.insert_page(
                        (kind, genre_id),
                        ExploreChartPage {
                            tracks: page.items,
                            next_href: page.next_href,
                            fetched_at: Some(Instant::now()),
                            is_loading_more: false,
                        },
                    );
                    self.explore_state.error_msg = None;
                }
                SearchOutcome::ExploreChartError {
                    gen_id,
                    kind,
                    genre_id,
                    message,
                } => {
                    if gen_id != self.explore_state.request_gen {
                        continue;
                    }
                    if self.explore_state.loading_key == Some((kind, genre_id)) {
                        self.explore_state.loading_key = None;
                    }
                    self.explore_state.error_msg = Some(message);
                }
                SearchOutcome::ExploreVibeFinished {
                    gen_id,
                    vibe_id,
                    result,
                } => {
                    let explore = &mut self.explore_state;
                    if gen_id != explore.vibe_request_gen || explore.loading_vibe != Some(vibe_id) {
                        continue;
                    }
                    self.explore_vibe_cancel = None;
                    explore.loading_vibe = None;
                    match result {
                        Ok(tracks) => {
                            explore.tracks_by_vibe.insert(vibe_id, tracks);
                        }
                        Err(message) => explore.vibe_error_msg = Some(message),
                    }
                }
                SearchOutcome::ExploreMoreLoaded {
                    gen_id,
                    kind,
                    genre_id,
                    page,
                } => {
                    if let Some(entry) = self.explore_state.pages.get_mut(&(kind, genre_id)) {
                        entry.is_loading_more = false;
                        if gen_id == self.explore_state.request_gen {
                            let mut seen: HashSet<u64> =
                                entry.tracks.iter().map(|t| t.id).collect();
                            for t in page.items {
                                if entry.tracks.len() >= MAX_PAGED_ITEMS {
                                    break;
                                }
                                if seen.insert(t.id) {
                                    entry.tracks.push(t);
                                }
                            }
                            entry.next_href = if entry.tracks.len() >= MAX_PAGED_ITEMS {
                                None
                            } else {
                                page.next_href
                            };
                            self.explore_state.error_msg = None;
                        }
                    }
                }
                SearchOutcome::ExploreMoreError {
                    gen_id,
                    kind,
                    genre_id,
                    message,
                } => {
                    if let Some(entry) = self.explore_state.pages.get_mut(&(kind, genre_id)) {
                        entry.is_loading_more = false;
                    }
                    if gen_id == self.explore_state.request_gen {
                        self.explore_state.error_msg = Some(message);
                    }
                }
                SearchOutcome::AutoVibeRefill {
                    gen_id,
                    seed_id,
                    tracks,
                    first_page_raw,
                } => {
                    self.insert_np_related_cache(seed_id, first_page_raw);
                    if gen_id != self.auto_vibe_req_gen {
                        continue;
                    }
                    let play_now = self.auto_vibe_play_on_arrival;
                    self.auto_vibe_loading = false;
                    self.auto_vibe_play_on_arrival = false;
                    self.auto_vibe_cancel = None;

                    let snap = self.engine.snapshot();
                    if !snap.auto_radio_enabled {
                        continue;
                    }
                    let cur_track = snap.loading_track.clone().or(snap.active_track.clone());
                    if cur_track.as_ref().is_some_and(|t| t.id != seed_id) {
                        continue;
                    }

                    let existing_ids: HashSet<u64> = snap
                        .queue
                        .iter()
                        .map(|t| t.id)
                        .chain(std::iter::once(seed_id))
                        .collect();
                    let mut seen = existing_ids;
                    let fresh_tracks: Vec<Track> = tracks
                        .into_iter()
                        .filter(|t| seen.insert(t.id))
                        .collect();

                    if fresh_tracks.is_empty() {
                        continue;
                    }

                    let track_ended = !snap.is_playing
                        && !snap.is_buffering
                        && snap.loading_track.is_none()
                        && snap.duration_ms > 0
                        && snap.position_ms + 1_500 >= snap.duration_ms;

                    let has_queued_ahead = snap
                        .queue_index
                        .is_some_and(|idx| idx + 1 < snap.queue.len())
                        || (snap.queue_index.is_none() && !snap.queue.is_empty());
                    if !play_now
                        && !track_ended
                        && (has_queued_ahead || snap.repeat_mode != RepeatMode::Off)
                    {
                        continue;
                    }

                    if play_now || track_ended {
                        self.engine.set_queue_and_play(fresh_tracks, 0);
                    } else if snap.queue_index.is_none() {
                        if let Some(seed) = cur_track {
                            let mut rebuilt = Vec::with_capacity(1 + fresh_tracks.len());
                            rebuilt.push(seed);
                            rebuilt.extend(fresh_tracks);
                            self.engine.set_queue_and_play(rebuilt, 0);
                        } else {
                            for t in fresh_tracks {
                                self.engine.enqueue(t);
                            }
                        }
                    } else {
                        for t in fresh_tracks {
                            self.engine.enqueue(t);
                        }
                    }
                }
                SearchOutcome::AutoVibeError { gen_id } => {
                    if gen_id == self.auto_vibe_req_gen {
                        self.auto_vibe_loading = false;
                        self.auto_vibe_play_on_arrival = false;
                        self.auto_vibe_cancel = None;
                    }
                }
                SearchOutcome::NowPlayingRelated { seed_id, tracks } => {
                    if self.np_related_loading_for == Some(seed_id) {
                        self.np_related_loading_for = None;
                        self.np_related_cancel = None;
                    }
                    self.insert_np_related_cache(seed_id, tracks);
                }
                SearchOutcome::NowPlayingRelatedError { seed_id } => {
                    if self.np_related_loading_for == Some(seed_id) {
                        self.np_related_loading_for = None;
                        self.np_related_cancel = None;
                    }
                }
                SearchOutcome::Error { gen_id, message } => {
                    if gen_id != self.search_state.request_gen {
                        continue;
                    }
                    self.is_searching = false;
                    self.search_state.tab_loading = None;
                    self.search_state.loading_more_tab = None;
                    self.error_msg = Some(message);
                    self.status_msg = self.tr("Yêu cầu thất bại.", "Request failed.").to_string();
                }
            }
        }

        while let Ok(sug) = self.suggest_rx.try_recv() {
            let search_bar = &mut self.shell.classic_mut().search_bar;
            if sug.gen_id != search_bar.suggest_gen {
                continue;
            }
            let query_ready = search_bar.query_input.trim().len() >= 2;
            search_bar.suggestions_open = query_ready && !sug.suggestions.is_empty();
            search_bar.suggestions = sug.suggestions;
            search_bar.suggestion_selected = None;
        }

        while let Ok(entries) = self.history_backfill_rx.try_recv() {
            self.history = entries;
        }

        let lang = self.lang();
        while let Ok(bg) = self.bg_rx.try_recv() {
            match bg {
                BgOutcome::LikedLoaded(Ok(tracks)) => {
                    self.liked_ids = tracks.iter().map(|t| t.id).collect();
                    self.liked_tracks = tracks;
                }
                BgOutcome::LikedLoaded(Err(err)) => {
                    self.error_msg = Some(format!(
                        "{}: {err}",
                        crate::ui::i18n::tr(
                            lang,
                            "Không tải được bài đã thích",
                            "Failed to load liked tracks"
                        )
                    ));
                }
                BgOutcome::HistoryLoaded(Ok(entries)) => {
                    self.history = entries;
                }
                BgOutcome::HistoryLoaded(Err(err)) => {
                    self.error_msg = Some(format!(
                        "{}: {err}",
                        crate::ui::i18n::tr(lang, "Không tải được lịch sử", "Failed to load history")
                    ));
                }
                BgOutcome::ListeningStatsLoaded(snap) => {
                    self.m3e_shell.set_listening_stats(snap);
                }
                BgOutcome::LikeToggleFailed(err) => {
                    self.error_msg = Some(format!(
                        "{}: {err}",
                        crate::ui::i18n::tr(lang, "Không cập nhật được thích", "Failed to update like")
                    ));
                }
                BgOutcome::RamSampled(ram) => {
                    self.ram = ram;
                    self.ram_sampling_in_flight = false;
                }
            }
        }
    }

    fn cancel_account_tasks(&mut self) {
        for slot in [
            &mut self.account_cancel,
            &mut self.feed_cancel,
            &mut self.likes_sync_cancel,
            &mut self.playlists_cancel,
            &mut self.followings_cancel,
        ] {
            if let Some(tok) = slot.take() {
                tok.cancel();
            }
        }
    }

    fn start_webview_signin(&mut self, ctx: &egui::Context) {
        if self.account.is_signing_in {
            return;
        }
        self.account.is_signing_in = true;
        self.account.status_error = None;
        let wv_dir = bong::auth::webview_data_dir(&self.data_dir);
        let repaint_ctx = ctx.clone();
        let wakeup: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            repaint_ctx.request_repaint();
        });
        self.signin_rx = Some(bong::auth::spawn_soundcloud_signin(wv_dir, Some(wakeup)));
        let msg = self
            .tr(
                "Đang mở cửa sổ đăng nhập SoundCloud...",
                "Opening SoundCloud sign-in window...",
            )
            .to_string();
        self.show_toast(ctx, msg, None);
    }

    fn complete_sign_in_with_token(&mut self, ctx: &egui::Context, token: SecretToken) {
        self.auth_gen = self.auth_gen.wrapping_add(1);
        self.cancel_account_tasks();
        self.sc.set_oauth_token(token.clone());
        let auth_path = bong::auth::auth_file_path(&self.data_dir);
        let _ = self.db_ui_tx.send(Box::new(move |_db| {
            if let Err(err) = bong::auth::save_token_at(&auth_path, token.as_str()) {
                tracing::warn!("Failed to persist DPAPI oauth token: {err}");
            }
        }));
        self.account.status_error = None;
        self.account.popover_open = false;
        self.account.manual_token_open = false;
        self.account.manual_token_input.clear();
        self.start_fetch_account_profile(ctx, true);
    }

    fn start_fetch_account_profile(&mut self, ctx: &egui::Context, is_fresh_login: bool) {
        if !self.sc.is_authenticated() {
            return;
        }
        if let Some(prev) = self.account_cancel.take() {
            prev.cancel();
        }
        let cancel = CancellationToken::new();
        self.account_cancel = Some(cancel.clone());
        self.account.is_loading_profile = true;
        let auth_gen = self.auth_gen;
        let lang = self.lang();
        let sc = self.sc.clone();
        let tx = self.auth_tx.clone();
        let repaint_ctx = ctx.clone();
        self.rt.spawn(async move {
            let outcome = match sc.fetch_me(&cancel).await {
                Ok(profile) => AuthOutcome::ProfileLoaded {
                    auth_gen,
                    profile,
                    is_fresh_login,
                },
                Err(ScError::Cancelled) => return,
                Err(ScError::Unauthorized) => AuthOutcome::SessionExpired { auth_gen },
                Err(err) => AuthOutcome::ProfileError {
                    auth_gen,
                    message: format!(
                        "{}: {err}",
                        crate::ui::i18n::tr(
                            lang,
                            "Không tải được hồ sơ SoundCloud",
                            "Failed to load SoundCloud profile"
                        )
                    ),
                },
            };
            let _ = tx.send(outcome);
            repaint_ctx.request_repaint();
        });
    }

    fn sync_all_account_data(&mut self, ctx: &egui::Context, force_home: bool) {
        let Some(uid) = self.account.profile.as_ref().map(|p| p.id) else {
            return;
        };
        self.account.is_syncing = true;
        if force_home {
            self.maybe_start_home_feed(ctx, true);
        }
        self.start_fetch_remote_likes(ctx, uid, false);
        self.start_fetch_my_playlists(ctx, uid, false);
        self.start_fetch_my_followings(ctx, uid, false);
        if self.shell.classic().nav == NavDestination::Feed || self.feed_state.loaded {
            self.start_fetch_feed(ctx, false);
        }
    }

    fn start_fetch_feed(&mut self, ctx: &egui::Context, load_more: bool) {
        if !self.account.is_signed_in() {
            return;
        }
        let next_href = if load_more {
            if self.feed_state.loading
                || self.feed_state.loading_more
                || self.feed_state.items.len() >= MAX_PAGED_ITEMS
            {
                return;
            }
            let Some(href) = self.feed_state.next_href.clone() else {
                return;
            };
            self.feed_state.loading_more = true;
            Some(href)
        } else {
            if self.feed_state.loading {
                return;
            }
            if let Some(prev) = self.feed_cancel.take() {
                prev.cancel();
            }
            self.feed_state.loading = true;
            self.feed_state.loading_more = false;
            self.feed_state.error_msg = None;
            self.feed_state.request_gen = self.feed_state.request_gen.wrapping_add(1);
            None
        };

        let cancel = CancellationToken::new();
        self.feed_cancel = Some(cancel.clone());
        let auth_gen = self.auth_gen;
        let req_gen = self.feed_state.request_gen;
        let lang = self.lang();
        let sc = self.sc.clone();
        let tx = self.auth_tx.clone();
        let repaint_ctx = ctx.clone();

        self.rt.spawn(async move {
            let outcome = match sc.fetch_stream(next_href.as_deref(), &cancel).await {
                Ok(page) => {
                    if load_more {
                        AuthOutcome::FeedMoreLoaded {
                            auth_gen,
                            req_gen,
                            page,
                        }
                    } else {
                        AuthOutcome::FeedLoaded {
                            auth_gen,
                            req_gen,
                            page,
                        }
                    }
                }
                Err(ScError::Cancelled) => return,
                Err(ScError::Unauthorized) => AuthOutcome::SessionExpired { auth_gen },
                Err(err) => AuthOutcome::FeedError {
                    auth_gen,
                    req_gen,
                    message: format!(
                        "{}: {err}",
                        crate::ui::i18n::tr(lang, "Không tải được Bảng tin", "Failed to load Feed")
                    ),
                },
            };
            let _ = tx.send(outcome);
            repaint_ctx.request_repaint();
        });
    }

    fn start_fetch_remote_likes(&mut self, ctx: &egui::Context, user_id: u64, load_more: bool) {
        let next_href = if load_more {
            if self.account.likes_loading
                || self.account.likes_loading_more
                || self.liked_tracks.len() >= MAX_PAGED_ITEMS
            {
                return;
            }
            let Some(href) = self.account.likes_next_href.clone() else {
                return;
            };
            self.account.likes_loading_more = true;
            Some(href)
        } else {
            if let Some(prev) = self.likes_sync_cancel.take() {
                prev.cancel();
            }
            self.account.likes_loading = true;
            self.account.likes_loading_more = false;
            None
        };

        let cancel = CancellationToken::new();
        self.likes_sync_cancel = Some(cancel.clone());
        let auth_gen = self.auth_gen;
        let sc = self.sc.clone();
        let db = self.db.clone();
        let tx = self.auth_tx.clone();
        let repaint_ctx = ctx.clone();

        self.rt.spawn(async move {
            let outcome = match sc.fetch_my_likes(user_id, next_href.as_deref(), &cancel).await {
                Ok(page) => {
                    let remote_items = page.items;
                    let next_href_out = page.next_href;
                    let merge_res = tokio::task::spawn_blocking(move || {
                        db.merge_remote_liked_tracks(&remote_items)
                    })
                    .await;
                    match merge_res {
                        Ok(Ok(merged)) => {
                            if load_more {
                                AuthOutcome::RemoteLikesMoreLoaded {
                                    auth_gen,
                                    tracks: merged,
                                    next_href: next_href_out,
                                }
                            } else {
                                AuthOutcome::RemoteLikesLoaded {
                                    auth_gen,
                                    tracks: merged,
                                    next_href: next_href_out,
                                }
                            }
                        }
                        Ok(Err(err)) => AuthOutcome::RemoteLikesError {
                            auth_gen,
                            message: err.to_string(),
                        },
                        Err(err) => AuthOutcome::RemoteLikesError {
                            auth_gen,
                            message: err.to_string(),
                        },
                    }
                }
                Err(ScError::Cancelled) => return,
                Err(ScError::Unauthorized) => AuthOutcome::SessionExpired { auth_gen },
                Err(err) => AuthOutcome::RemoteLikesError {
                    auth_gen,
                    message: err.to_string(),
                },
            };
            let _ = tx.send(outcome);
            repaint_ctx.request_repaint();
        });
    }

    fn start_fetch_my_playlists(&mut self, ctx: &egui::Context, user_id: u64, load_more: bool) {
        let next_href = if load_more {
            if self.account.playlists.loading
                || self.account.playlists.loading_more
                || self.account.playlists.items.len() >= MAX_PAGED_ITEMS
            {
                return;
            }
            let Some(href) = self.account.playlists.next_href.clone() else {
                return;
            };
            self.account.playlists.loading_more = true;
            Some(href)
        } else {
            if let Some(prev) = self.playlists_cancel.take() {
                prev.cancel();
            }
            self.account.playlists.loading = true;
            self.account.playlists.loading_more = false;
            None
        };

        let cancel = CancellationToken::new();
        self.playlists_cancel = Some(cancel.clone());
        let auth_gen = self.auth_gen;
        let sc = self.sc.clone();
        let tx = self.auth_tx.clone();
        let repaint_ctx = ctx.clone();

        self.rt.spawn(async move {
            let outcome = match sc
                .fetch_my_playlists(user_id, next_href.as_deref(), &cancel)
                .await
            {
                Ok(page) => {
                    if load_more {
                        AuthOutcome::PlaylistsMoreLoaded { auth_gen, page }
                    } else {
                        AuthOutcome::PlaylistsLoaded { auth_gen, page }
                    }
                }
                Err(ScError::Cancelled) => return,
                Err(ScError::Unauthorized) => AuthOutcome::SessionExpired { auth_gen },
                Err(err) => AuthOutcome::PlaylistsError {
                    auth_gen,
                    message: err.to_string(),
                },
            };
            let _ = tx.send(outcome);
            repaint_ctx.request_repaint();
        });
    }

    fn start_fetch_my_followings(&mut self, ctx: &egui::Context, user_id: u64, load_more: bool) {
        let next_href = if load_more {
            if self.account.followings.loading
                || self.account.followings.loading_more
                || self.account.followings.items.len() >= MAX_PAGED_ITEMS
            {
                return;
            }
            let Some(href) = self.account.followings.next_href.clone() else {
                return;
            };
            self.account.followings.loading_more = true;
            Some(href)
        } else {
            if let Some(prev) = self.followings_cancel.take() {
                prev.cancel();
            }
            self.account.followings.loading = true;
            self.account.followings.loading_more = false;
            None
        };

        let cancel = CancellationToken::new();
        self.followings_cancel = Some(cancel.clone());
        let auth_gen = self.auth_gen;
        let sc = self.sc.clone();
        let tx = self.auth_tx.clone();
        let repaint_ctx = ctx.clone();

        self.rt.spawn(async move {
            let outcome = match sc
                .fetch_my_followings(user_id, next_href.as_deref(), &cancel)
                .await
            {
                Ok(page) => {
                    if load_more {
                        AuthOutcome::FollowingsMoreLoaded { auth_gen, page }
                    } else {
                        AuthOutcome::FollowingsLoaded { auth_gen, page }
                    }
                }
                Err(ScError::Cancelled) => return,
                Err(ScError::Unauthorized) => AuthOutcome::SessionExpired { auth_gen },
                Err(err) => AuthOutcome::FollowingsError {
                    auth_gen,
                    message: err.to_string(),
                },
            };
            let _ = tx.send(outcome);
            repaint_ctx.request_repaint();
        });
    }

    fn handle_session_expired(&mut self, ctx: &egui::Context) {
        if !self.sc.is_authenticated() && !self.account.is_signed_in() {
            return;
        }
        self.auth_gen = self.auth_gen.wrapping_add(1);
        self.cancel_account_tasks();
        self.sc.clear_oauth_token();
        self.account.clear_session();
        self.feed_state.reset();
        let auth_path = bong::auth::auth_file_path(&self.data_dir);
        let _ = self.db_ui_tx.send(Box::new(move |_db| {
            let _ = bong::auth::delete_saved_token_at(&auth_path);
        }));
        let msg = self
            .tr(
                "Phiên đăng nhập SoundCloud đã hết hạn. Vui lòng đăng nhập lại.",
                "SoundCloud session expired. Please sign in again.",
            )
            .to_string();
        self.show_toast(ctx, msg, None);
    }

    fn sign_out(&mut self, ctx: &egui::Context) {
        self.auth_gen = self.auth_gen.wrapping_add(1);
        self.cancel_account_tasks();
        self.signin_rx = None;
        self.sc.clear_oauth_token();
        self.account.clear_session();
        self.account.popover_open = false;
        self.feed_state.reset();
        let data_dir = self.data_dir.clone();
        let _ = self.db_ui_tx.send(Box::new(move |_db| {
            bong::auth::clear_auth_data_at(&data_dir);
        }));
        self.maybe_start_home_feed(ctx, true);
        let msg = self
            .tr("Đã đăng xuất khỏi SoundCloud", "Signed out of SoundCloud")
            .to_string();
        self.show_toast(ctx, msg, None);
    }

    fn poll_auth_events(&mut self, ctx: &egui::Context) {
        if let Some(rx) = self.signin_rx.take() {
            match rx.try_recv() {
                Ok(SignInResult::Success(token)) => {
                    self.account.is_signing_in = false;
                    self.complete_sign_in_with_token(ctx, token);
                }
                Ok(SignInResult::Cancelled) => {
                    self.account.is_signing_in = false;
                    let msg = self
                        .tr("Đã hủy đăng nhập SoundCloud", "SoundCloud sign-in cancelled")
                        .to_string();
                    self.show_toast(ctx, msg, None);
                }
                Ok(SignInResult::Unavailable(reason)) => {
                    self.account.is_signing_in = false;
                    self.account.status_error = Some(reason.clone());
                    self.account.popover_open = true;
                    self.account.manual_token_open = true;
                    self.show_toast(ctx, reason, None);
                }
                Ok(SignInResult::Failed(reason)) => {
                    self.account.is_signing_in = false;
                    self.account.status_error = Some(reason.clone());
                    self.show_toast(ctx, reason, None);
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.account.is_signing_in = false;
                }
                Err(mpsc::TryRecvError::Empty) => {
                    self.signin_rx = Some(rx);
                }
            }
        }

        let mut expired = false;
        while let Ok(msg) = self.auth_rx.try_recv() {
            match msg {
                AuthOutcome::ProfileLoaded {
                    auth_gen,
                    profile,
                    is_fresh_login,
                } => {
                    if auth_gen != self.auth_gen {
                        continue;
                    }
                    let name = profile.display_name().to_string();
                    self.account.is_loading_profile = false;
                    self.account.status_error = None;
                    self.account.profile = Some(profile);
                    if is_fresh_login {
                        let msg = format!("{}: {name}", self.tr("Đã đăng nhập", "Signed in as"));
                        self.show_toast(ctx, msg, None);
                    }
                    self.sync_all_account_data(ctx, true);
                }
                AuthOutcome::ProfileError { auth_gen, message } => {
                    if auth_gen != self.auth_gen {
                        continue;
                    }
                    self.account.is_loading_profile = false;
                    self.account.status_error = Some(message.clone());
                    self.show_toast(ctx, message, None);
                }
                AuthOutcome::FeedLoaded {
                    auth_gen,
                    req_gen,
                    page,
                } => {
                    if auth_gen != self.auth_gen || req_gen != self.feed_state.request_gen {
                        continue;
                    }
                    self.feed_state.loading = false;
                    self.feed_state.loaded = true;
                    self.feed_state.error_msg = None;
                    let mut items = page.items;
                    items.truncate(MAX_PAGED_ITEMS);
                    self.feed_state.next_href = if items.len() >= MAX_PAGED_ITEMS {
                        None
                    } else {
                        page.next_href
                    };
                    self.feed_state.items = items;
                }
                AuthOutcome::FeedMoreLoaded {
                    auth_gen,
                    req_gen,
                    page,
                } => {
                    if auth_gen != self.auth_gen || req_gen != self.feed_state.request_gen {
                        continue;
                    }
                    self.feed_state.loading_more = false;
                    let mut seen: HashSet<(u8, u64, bool)> =
                        self.feed_state.items.iter().map(FeedItem::stable_key).collect();
                    for item in page.items {
                        if self.feed_state.items.len() >= MAX_PAGED_ITEMS {
                            break;
                        }
                        if seen.insert(item.stable_key()) {
                            self.feed_state.items.push(item);
                        }
                    }
                    self.feed_state.next_href = if self.feed_state.items.len() >= MAX_PAGED_ITEMS {
                        None
                    } else {
                        page.next_href
                    };
                }
                AuthOutcome::FeedError {
                    auth_gen,
                    req_gen,
                    message,
                } => {
                    if auth_gen != self.auth_gen || req_gen != self.feed_state.request_gen {
                        continue;
                    }
                    self.feed_state.loading = false;
                    self.feed_state.loading_more = false;
                    self.feed_state.error_msg = Some(message);
                }
                AuthOutcome::RemoteLikesLoaded {
                    auth_gen,
                    tracks,
                    next_href,
                } => {
                    if auth_gen != self.auth_gen {
                        continue;
                    }
                    self.account.likes_loading = false;
                    self.account.likes_next_href = if tracks.len() >= MAX_PAGED_ITEMS {
                        None
                    } else {
                        next_href
                    };
                    self.liked_ids = tracks.iter().map(|t| t.id).collect();
                    self.liked_tracks = tracks;
                }
                AuthOutcome::RemoteLikesMoreLoaded {
                    auth_gen,
                    tracks,
                    next_href,
                } => {
                    if auth_gen != self.auth_gen {
                        continue;
                    }
                    self.account.likes_loading_more = false;
                    self.account.likes_next_href = if tracks.len() >= MAX_PAGED_ITEMS {
                        None
                    } else {
                        next_href
                    };
                    self.liked_ids = tracks.iter().map(|t| t.id).collect();
                    self.liked_tracks = tracks;
                }
                AuthOutcome::RemoteLikesError { auth_gen, message } => {
                    if auth_gen != self.auth_gen {
                        continue;
                    }
                    self.account.likes_loading = false;
                    self.account.likes_loading_more = false;
                    tracing::warn!("Remote likes sync error: {message}");
                }
                AuthOutcome::PlaylistsLoaded { auth_gen, page } => {
                    if auth_gen != self.auth_gen {
                        continue;
                    }
                    self.account.playlists.loading = false;
                    self.account.playlists.loaded = true;
                    let mut items = page.items;
                    items.truncate(MAX_PAGED_ITEMS);
                    self.account.playlists.next_href = if items.len() >= MAX_PAGED_ITEMS {
                        None
                    } else {
                        page.next_href
                    };
                    self.account.playlists.items = items;
                }
                AuthOutcome::PlaylistsMoreLoaded { auth_gen, page } => {
                    if auth_gen != self.auth_gen {
                        continue;
                    }
                    self.account.playlists.loading_more = false;
                    let mut seen: HashSet<u64> =
                        self.account.playlists.items.iter().map(|p| p.id).collect();
                    for pl in page.items {
                        if self.account.playlists.items.len() >= MAX_PAGED_ITEMS {
                            break;
                        }
                        if seen.insert(pl.id) {
                            self.account.playlists.items.push(pl);
                        }
                    }
                    self.account.playlists.next_href =
                        if self.account.playlists.items.len() >= MAX_PAGED_ITEMS {
                            None
                        } else {
                            page.next_href
                        };
                }
                AuthOutcome::PlaylistsError { auth_gen, message } => {
                    if auth_gen != self.auth_gen {
                        continue;
                    }
                    self.account.playlists.loading = false;
                    self.account.playlists.loading_more = false;
                    tracing::warn!("Remote playlists load error: {message}");
                }
                AuthOutcome::FollowingsLoaded { auth_gen, page } => {
                    if auth_gen != self.auth_gen {
                        continue;
                    }
                    self.account.followings.loading = false;
                    self.account.followings.loaded = true;
                    let mut items = page.items;
                    items.truncate(MAX_PAGED_ITEMS);
                    self.account.followings.next_href = if items.len() >= MAX_PAGED_ITEMS {
                        None
                    } else {
                        page.next_href
                    };
                    self.account.followings.items = items;
                }
                AuthOutcome::FollowingsMoreLoaded { auth_gen, page } => {
                    if auth_gen != self.auth_gen {
                        continue;
                    }
                    self.account.followings.loading_more = false;
                    let mut seen: HashSet<u64> =
                        self.account.followings.items.iter().map(|a| a.id).collect();
                    for artist in page.items {
                        if self.account.followings.items.len() >= MAX_PAGED_ITEMS {
                            break;
                        }
                        if seen.insert(artist.id) {
                            self.account.followings.items.push(artist);
                        }
                    }
                    self.account.followings.next_href =
                        if self.account.followings.items.len() >= MAX_PAGED_ITEMS {
                            None
                        } else {
                            page.next_href
                        };
                }
                AuthOutcome::FollowingsError { auth_gen, message } => {
                    if auth_gen != self.auth_gen {
                        continue;
                    }
                    self.account.followings.loading = false;
                    self.account.followings.loading_more = false;
                    tracing::warn!("Remote followings load error: {message}");
                }
                AuthOutcome::SessionExpired { auth_gen } => {
                    if auth_gen == self.auth_gen {
                        expired = true;
                    }
                }
            }
        }
        if !self.account.likes_loading
            && !self.account.playlists.loading
            && !self.account.followings.loading
        {
            self.account.is_syncing = false;
        }
        if self.sc.take_session_expired() {
            expired = true;
        }
        if expired {
            self.handle_session_expired(ctx);
        }
    }

    fn apply_player_actions(
        &mut self,
        ctx: &egui::Context,
        state: &AudioState,
        actions: PlayerBarActions,
    ) {
        if actions.toggle_pause {
            self.was_playing_last_frame = false;
            self.engine.toggle_pause();
        }
        if actions.prev {
            self.shell.classic_mut().seek_latch.clear();
            self.engine.prev();
        }
        if actions.next {
            self.advance_next_or_auto_vibe(ctx, state);
        }
        if actions.toggle_shuffle {
            self.engine.set_shuffle_enabled(!state.shuffle_enabled);
            ctx.request_repaint();
        }
        if actions.cycle_repeat {
            let _ = self.engine.toggle_repeat_mode();
            ctx.request_repaint();
        }
        if let Some(target_ms) = actions.seek_commit_ms {
            let latch = &mut self.shell.classic_mut().seek_latch;
            latch.last_seek_prefetch = None;
            latch.pending_key_seek = None;
            let song = state.active_track.as_ref().map(|t| t.id);
            let now_secs = ctx.input(|i| i.time);
            self.seek_wheel_seeked(target_ms as f32 / 1000.0, now_secs, song);
            self.engine.seek(target_ms);
        } else if let Some(preview) = actions.seek_preview_ms {
            let now = Instant::now();
            let should_prefetch = {
                let latch = &mut self.shell.classic_mut().seek_latch;
                let ok = match latch.last_seek_prefetch {
                    None => true,
                    Some((last_ms, last_at)) => {
                        now.saturating_duration_since(last_at) >= Duration::from_millis(60)
                            && last_ms.abs_diff(preview) >= 250
                    }
                };
                if ok {
                    latch.last_seek_prefetch = Some((preview, now));
                }
                ok
            };
            if should_prefetch {
                self.engine.prefetch_seek_target(preview);
            }
        }
        if let Some(vol) = actions.set_volume {
            self.engine.set_volume(vol);
        }
        if let Some(track) = actions.toggle_like_track {
            self.toggle_like_track_with_toast(ctx, &track, true);
        }
        if let Some((artist_name, permalink)) = actions.open_artist {
            self.open_artist_page_by_name(ctx, artist_name, permalink);
        }
        if let Some(url) = actions.copy_url {
            ctx.copy_text(url);
            let msg = self
                .tr("Đã sao chép liên kết SoundCloud", "Copied SoundCloud link")
                .to_string();
            self.show_toast(ctx, msg, None);
        }
        if let Some(url) = actions.open_external_url {
            if let Ok(parsed) = reqwest::Url::parse(url.trim()) {
                if matches!(parsed.scheme(), "https" | "http") && parsed.host_str().is_some() {
                    let safe_url = parsed.as_str();
                    #[cfg(windows)]
                    let _ = std::process::Command::new("explorer.exe")
                        .arg(safe_url)
                        .spawn();
                    #[cfg(not(windows))]
                    let _ = std::process::Command::new("xdg-open")
                        .arg(safe_url)
                        .spawn();
                }
            }
        }
        if actions.toggle_queue_drawer {
            let classic = self.shell.classic_mut();
            if classic.now_playing_open {
                classic.np_tab = classic.np_tab.toggle(NpTab::UpNext);
            } else {
                classic.queue_drawer_open = !classic.queue_drawer_open;
            }
            ctx.request_repaint();
        }
        if actions.toggle_now_playing {
            let opened = {
                let classic = self.shell.classic_mut();
                classic.now_playing_open = !classic.now_playing_open;
                if classic.now_playing_open {
                    classic.queue_drawer_open = false;
                    classic.search_bar.suggestions_open = false;
                }
                classic.now_playing_open
            };
            if opened {
                close_active_row_menu(ctx);
                ctx.memory_mut(|m| {
                    if let Some(focused) = m.focused() {
                        m.surrender_focus(focused);
                    }
                });
            }
            ctx.request_repaint();
        }
        if let Some(track) = actions.download_track {
            self.download_mgr.enqueue(track, None);
        }
        if let Some(track_id) = actions.reveal_download {
            self.reveal_download(track_id);
        }
        if let Some(track_id) = actions.cancel_download {
            self.download_mgr.cancel_download(track_id);
        }
        if let Some(track_id) = actions.remove_download {
            self.download_mgr.remove_download(track_id);
            let msg = self
                .tr("Đã xóa bản tải xuống", "Removed download")
                .to_string();
            self.show_toast(ctx, msg, None);
        }
    }

    fn apply_views_actions(
        &mut self,
        ctx: &egui::Context,
        state: &AudioState,
        actions: ViewsActions,
    ) {
        if actions.toggle_pause {
            self.was_playing_last_frame = false;
            self.engine.toggle_pause();
        }
        if actions.prev {
            self.shell.classic_mut().seek_latch.clear();
            self.engine.prev();
        }
        if actions.next {
            self.advance_next_or_auto_vibe(ctx, state);
        }
        let mut queue_mutated = false;

        if let Some((tracks, idx)) = actions.set_queue_and_play {
            self.row_drag = None;
            self.cancel_pending_play_playlist();
            self.shell.classic_mut().seek_latch.clear();
            self.cancel_auto_vibe_refill();
            self.auto_vibe_last_triggered = None;
            for t in &tracks {
                bong::sc_api::record_track_vibe_snapshot(t, None, None);
            }
            self.engine.set_queue_and_play(tracks, idx);
            let post = self.engine.snapshot();
            self.maybe_trigger_auto_vibe(ctx, &post);
            queue_mutated = true;
        }
        if let Some(track) = actions.play_next {
            let title = track.title.clone();
            let can_update_live = (state.is_playing
                || state.is_buffering
                || state.loading_track.is_some())
                && (state.active_track.is_some() || state.loading_track.is_some());
            if can_update_live && !state.queue.is_empty() {
                let (updated, cur_idx) =
                    build_play_next_queue(&state.queue, state.queue_index, track);
                self.engine.set_queue_and_play(updated, cur_idx);
            } else {
                self.engine.enqueue(track);
            }
            let msg = format!("{}: \"{title}\"", self.tr("Sẽ phát tiếp theo", "Playing next"));
            self.show_toast(ctx, msg, None);
            queue_mutated = true;
        }
        if let Some(track) = actions.enqueue {
            let title = track.title.clone();
            self.engine.enqueue(track);
            let msg = format!(
                "{}: \"{title}\"",
                self.tr("Đã thêm vào hàng đợi", "Added to queue")
            );
            self.show_toast(ctx, msg, None);
            queue_mutated = true;
        }
        if let Some(url) = actions.copy_url {
            ctx.copy_text(url);
            let msg = self
                .tr("Đã sao chép liên kết SoundCloud", "Copied SoundCloud link")
                .to_string();
            self.show_toast(ctx, msg, None);
        }
        if let Some(track) = actions.toggle_like {
            self.toggle_like_track_with_toast(ctx, &track, true);
            queue_mutated = true;
        }
        if let Some(idx) = actions.play_queue_index {
            self.cancel_pending_play_playlist();
            self.shell.classic_mut().seek_latch.clear();
            self.auto_vibe_last_triggered = None;
            self.engine.play_queue_index(idx);
            let post = self.engine.snapshot();
            self.maybe_trigger_auto_vibe(ctx, &post);
            queue_mutated = true;
        }
        if let Some(idx) = actions.remove_queue_index {
            self.remove_queue_track_with_toast(ctx, idx, None);
        }
        if let Some((from, gap, expected_id)) = actions.reorder_queue {
            if self.engine.reorder_queue(from, gap, expected_id) {
                self.auto_vibe_last_triggered = None;
                let post = self.engine.snapshot();
                self.maybe_trigger_auto_vibe(ctx, &post);
                queue_mutated = true;
            }
        }
        if let Some((gap, track)) = actions.insert_queue_at {
            let title = track.title.clone();
            self.engine.insert_in_queue(gap, track);
            self.auto_vibe_last_triggered = None;
            let post = self.engine.snapshot();
            self.maybe_trigger_auto_vibe(ctx, &post);
            let msg = format!(
                "{}: \"{title}\"",
                self.tr("Đã thêm vào hàng đợi", "Added to queue")
            );
            self.show_toast(ctx, msg, None);
            queue_mutated = true;
        }
        if actions.clear_queue {
            self.row_drag = None;
            self.engine.clear_queue();
            self.auto_vibe_last_triggered = None;
            if state.auto_radio_enabled {
                if let Some(seed) = state.loading_track.as_ref().or(state.active_track.as_ref()) {
                    if state.is_playing || state.is_buffering || state.loading_track.is_some() {
                        self.auto_vibe_last_triggered = Some((seed.id, Instant::now()));
                        self.spawn_auto_vibe_refill(ctx, seed, false);
                    }
                }
            }
            queue_mutated = true;
        }
        if let Some(entry) = actions.play_history_entry {
            self.cancel_pending_play_playlist();
            self.shell.classic_mut().seek_latch.clear();
            self.auto_vibe_last_triggered = None;
            if let Some(q_idx) = state.queue.iter().position(|t| t.id == entry.track_id) {
                self.engine.play_queue_index(q_idx);
                let post = self.engine.snapshot();
                self.maybe_trigger_auto_vibe(ctx, &post);
                queue_mutated = true;
            } else if !entry.transcodings.is_empty()
                || self.download_mgr.index().contains(entry.track_id)
            {
                self.engine.play_track_now(entry.to_track());
                let post = self.engine.snapshot();
                self.maybe_trigger_auto_vibe(ctx, &post);
                queue_mutated = true;
            } else if let Some(track) = self
                .liked_tracks
                .iter()
                .chain(self.search_state.results.tracks.iter())
                .chain(self.home_feed.quick_picks.iter())
                .chain(self.home_feed.artist_picks.iter())
                .find(|t| t.id == entry.track_id)
                .cloned()
            {
                self.engine.play_track_now(track);
                let post = self.engine.snapshot();
                self.maybe_trigger_auto_vibe(ctx, &post);
                queue_mutated = true;
            } else if !entry.permalink_url.is_empty() {
                self.spawn_background_resolve_and_play(ctx, &entry.permalink_url);
            }
        }
        if actions.refresh_history {
            self.refresh_history(ctx);
        }
        let reset_subtab_scroll = !self.is_m3e_active();
        if let Some(sub) = actions.switch_library_subtab {
            {
                let classic = self.shell.classic_mut();
                classic.library_subtab = sub;
                classic.now_playing_open = false;
                classic.pending_scroll_reset |= reset_subtab_scroll;
            }
            match sub {
                LibrarySubTab::Liked => self.refresh_liked(ctx),
                LibrarySubTab::History => self.refresh_history(ctx),
                LibrarySubTab::Playlists => {
                    if let Some(uid) = self.account.profile.as_ref().map(|p| p.id) {
                        if !self.account.playlists.loaded && !self.account.playlists.loading {
                            self.start_fetch_my_playlists(ctx, uid, false);
                        }
                    }
                }
                LibrarySubTab::Followings => {
                    if let Some(uid) = self.account.profile.as_ref().map(|p| p.id) {
                        if !self.account.followings.loaded && !self.account.followings.loading {
                            self.start_fetch_my_followings(ctx, uid, false);
                        }
                    }
                }
                LibrarySubTab::Downloads => {}
            }
        }
        if let Some(vibe_id) = actions.select_explore_vibe {
            self.select_explore_vibe(ctx, vibe_id);
            ctx.request_repaint();
        }
        if let Some(kind) = actions.select_explore_kind {
            let genre_id = self.explore_state.selected_genre_id;
            self.select_explore_chart(ctx, kind, genre_id, false);
            {
                let classic = self.shell.classic_mut();
                classic.now_playing_open = false;
                classic.pending_scroll_reset |= reset_subtab_scroll;
            }
            ctx.request_repaint();
        }
        if let Some(genre_id) = actions.select_explore_genre {
            let kind = self.explore_state.kind;
            self.select_explore_chart(ctx, kind, genre_id, false);
            {
                let classic = self.shell.classic_mut();
                classic.now_playing_open = false;
                classic.pending_scroll_reset |= reset_subtab_scroll;
            }
            ctx.request_repaint();
        }
        if actions.load_more_explore {
            self.load_more_explore(ctx);
            ctx.request_repaint();
        }
        if let Some(tab) = actions.select_search_tab {
            self.select_search_tab(ctx, tab);
            self.shell.classic_mut().pending_scroll_reset |= reset_subtab_scroll;
            ctx.request_repaint();
        }
        if let Some(tab) = actions.load_more_search {
            self.load_more_search(ctx, tab);
            ctx.request_repaint();
        }
        if let Some(tab) = actions.select_artist_tab {
            self.select_artist_tab(ctx, tab, false);
            self.shell.classic_mut().pending_scroll_reset |= reset_subtab_scroll;
            ctx.request_repaint();
        }
        if let Some(tab) = actions.load_more_artist_tab {
            self.load_more_artist_tab(ctx, tab);
            ctx.request_repaint();
        }
        if let Some(tracks) = actions.enqueue_all {
            let count = tracks.len();
            if count > 0 {
                for t in tracks {
                    self.engine.enqueue(t);
                }
                let msg = match self.lang() {
                    bong::config::AppLanguage::Vi => format!("Đã thêm {count} bài vào hàng đợi"),
                    bong::config::AppLanguage::En => format!("Added {count} tracks to queue"),
                };
                self.show_toast(ctx, msg, None);
                queue_mutated = true;
            }
        }
        if actions.clear_error {
            self.error_msg = None;
        }
        if actions.clear_cache {
            self.evict_non_pinned_artwork();
            self.trim_for_minimize();
            self.cache_storage.clear(ctx, &self.data_dir);
            ctx.request_repaint();
        }
        if let Some(xfade) = actions.set_crossfade_ms {
            self.engine.set_crossfade_ms(xfade);
        }
        if let Some(style) = actions.set_crossfade_style {
            self.engine.set_crossfade_style(style);
        }
        if let Some(vol) = actions.set_volume {
            self.engine.set_volume(vol);
        }
        if let Some(enabled) = actions.set_auto_radio_enabled {
            self.engine.set_auto_radio_enabled(enabled);
            if enabled {
                self.auto_vibe_last_triggered = None;
                let post = self.engine.snapshot();
                self.maybe_trigger_auto_vibe(ctx, &post);
            } else {
                self.cancel_auto_vibe_refill();
            }
            queue_mutated = true;
        }
        if let Some(instant) = actions.set_instant_pause {
            self.engine.set_instant_pause(instant);
        }
        if actions.go_search {
            let classic = self.shell.classic_mut();
            classic.now_playing_open = false;
            classic.search_bar.focus_requested = true;
            ctx.request_repaint();
        }
        if let Some(artist) = actions.open_artist_detail {
            self.open_artist_page_by_summary(ctx, artist, false);
        }
        if let Some((artist_name, permalink)) = actions.open_artist_by_name {
            self.open_artist_page_by_name(ctx, artist_name, permalink);
        }
        if let Some(playlist) = actions.open_playlist_detail {
            self.open_playlist_page(ctx, playlist, false);
        }
        if let Some(playlist) = actions.play_playlist {
            self.play_playlist_immediately(ctx, playlist);
        }
        if actions.close_playlist_page || actions.close_search_detail {
            if let Some(prev) = self.playlist_cancel.take() {
                prev.cancel();
            }
            let target = self
                .playlist_page
                .as_ref()
                .map(|p| p.previous_nav);
            self.playlist_page = None;
            if target.is_some_and(|nav| nav != NavDestination::Artist) {
                if let Some(prev) = self.artist_cancel.take() {
                    prev.cancel();
                }
                if let Some(prev) = self.artist_tab_cancel.take() {
                    prev.cancel();
                }
                self.artist_page = None;
            }
            let classic = self.shell.classic_mut();
            if let Some(nav) = target {
                classic.nav = nav;
            }
            classic.pending_scroll_reset = true;
            classic.tab_changed_this_frame = true;
            ctx.request_repaint();
        }
        if actions.close_artist_page {
            if let Some(prev) = self.artist_cancel.take() {
                prev.cancel();
            }
            if let Some(prev) = self.artist_tab_cancel.take() {
                prev.cancel();
            }
            let target = self
                .artist_page
                .as_ref()
                .map_or(NavDestination::Home, |p| p.previous_nav);
            self.artist_page = None;
            let classic = self.shell.classic_mut();
            classic.nav = target;
            classic.pending_scroll_reset = true;
            classic.tab_changed_this_frame = true;
            ctx.request_repaint();
        }
        if actions.reload_page {
            if let Some(pl) = self.playlist_page.as_ref().map(|p| p.playlist.clone()) {
                self.open_playlist_page(ctx, pl, true);
            } else {
                match self.shell.classic().nav {
                    NavDestination::Home => {
                        self.refresh_history(ctx);
                        self.refresh_liked(ctx);
                        self.maybe_start_home_feed(ctx, true);
                    }
                    NavDestination::Explore => {
                        let kind = self.explore_state.kind;
                        let genre_id = self.explore_state.selected_genre_id;
                        self.select_explore_chart(ctx, kind, genre_id, true);
                    }
                    NavDestination::Feed => {
                        if self.account.is_signed_in() {
                            self.start_fetch_feed(ctx, false);
                        }
                    }
                    NavDestination::Library => {
                        self.refresh_history(ctx);
                        self.refresh_liked(ctx);
                        if self.account.is_signed_in() {
                            self.sync_all_account_data(ctx, false);
                        }
                    }
                    NavDestination::Search => {
                        let q = self.search_state.last_query.clone();
                        if !q.is_empty() {
                            self.submit_query(ctx, &q, false);
                        }
                    }
                    NavDestination::Artist => {
                        if let Some(artist) = self.artist_page.as_ref().map(|p| p.artist.clone()) {
                            self.open_artist_page_by_summary(ctx, artist, true);
                        }
                    }
                    NavDestination::Settings => {
                        self.refresh_history(ctx);
                        self.refresh_liked(ctx);
                    }
                }
            }
            ctx.request_repaint();
        }

        if actions.start_signin_webview {
            self.start_webview_signin(ctx);
        }
        if let Some(raw_token) = actions.submit_manual_token {
            if let Some(secret) = SecretToken::new(raw_token) {
                self.complete_sign_in_with_token(ctx, secret);
            } else {
                let msg = self
                    .tr("oauth_token không hợp lệ.", "Invalid oauth_token.")
                    .to_string();
                self.account.status_error = Some(msg.clone());
                self.show_toast(ctx, msg, None);
            }
        }
        if actions.sign_out {
            self.sign_out(ctx);
        }
        if actions.sync_account {
            self.sync_all_account_data(ctx, true);
        }
        if actions.open_my_profile {
            if let Some(prof) = self.account.profile.clone() {
                self.open_artist_page_by_summary(ctx, prof.to_artist_summary(), false);
            }
        }
        if actions.toggle_feed_reposts {
            self.feed_state.show_reposts = !self.feed_state.show_reposts;
            ctx.request_repaint();
        }
        if actions.load_more_feed {
            self.start_fetch_feed(ctx, true);
        }
        if actions.load_more_my_likes {
            if let Some(uid) = self.account.profile.as_ref().map(|p| p.id) {
                self.start_fetch_remote_likes(ctx, uid, true);
            }
        }
        if actions.load_more_my_playlists {
            if let Some(uid) = self.account.profile.as_ref().map(|p| p.id) {
                self.start_fetch_my_playlists(ctx, uid, true);
            }
        }
        if actions.load_more_my_followings {
            if let Some(uid) = self.account.profile.as_ref().map(|p| p.id) {
                self.start_fetch_my_followings(ctx, uid, true);
            }
        }

        if let Some(track) = actions.download_track {
            self.download_mgr.enqueue(track, None);
        }
        if let Some(track_id) = actions.reveal_download {
            self.reveal_download(track_id);
        }
        if let Some(track_id) = actions.cancel_download {
            self.download_mgr.cancel_download(track_id);
        }
        if actions.cancel_all_downloads {
            self.download_mgr.cancel_all();
        }
        if let Some(track_id) = actions.remove_download {
            self.download_mgr.remove_download(track_id);
            let msg = self
                .tr("Đã xóa bản tải xuống", "Removed download")
                .to_string();
            self.show_toast(ctx, msg, None);
        }
        if let Some((playlist_id, tracks)) = actions.download_playlist_tracks {
            let queued = self.download_mgr.enqueue_batch(tracks, Some(playlist_id));
            let msg = if queued > 0 {
                match self.lang() {
                    bong::config::AppLanguage::Vi => {
                        format!("Đã thêm {queued} bài hát vào hàng tải")
                    }
                    bong::config::AppLanguage::En => {
                        format!("Queued {queued} tracks for download")
                    }
                }
            } else {
                self.tr(
                    "Tất cả bài hát trong playlist đã tải hoặc đang tải",
                    "All tracks in this playlist are already downloaded or queued",
                )
                .to_string()
            };
            self.show_toast(ctx, msg, None);
        }
        if actions.open_downloads_dir {
            let dir = self.downloads_ui.downloads_dir.clone();
            let _ = std::fs::create_dir_all(&dir);
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                let _ = std::process::Command::new("explorer.exe")
                    .arg(&dir)
                    .creation_flags(CREATE_NO_WINDOW)
                    .spawn();
            }
            #[cfg(not(windows))]
            {
                let _ = std::process::Command::new("xdg-open").arg(&dir).spawn();
            }
        }
        if actions.clear_all_downloads {
            self.download_mgr.clear_all_downloads();
        }

        if queue_mutated {
            ctx.request_repaint();
        }
    }

    fn handle_keyboard_shortcuts(&mut self, ctx: &egui::Context, state: &AudioState) {
        let m3e_active = self.is_m3e_active();
        let hotkey_recording = ctx.data(|d| {
            d.get_temp::<bool>(egui::Id::new(crate::ui::hotkeys::HOTKEY_RECORDING_KEY))
                .unwrap_or(false)
        });
        let search_owns_keyboard = self.shell.classic().search_bar.focus_requested
            || (m3e_active && self.m3e_shell.search_pill_had_focus_last_frame());
        if m3e_active {
            if !hotkey_recording
                && self.shell.classic().search_bar.focus_requested
                && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
            {
                self.shell.classic_mut().search_bar.focus_requested = false;
                ctx.request_repaint();
            } else {
                let mut toggle_fs = false;
                if self.m3e_shell.handle_escape(
                    ctx,
                    &mut self.account,
                    self.window_fullscreen,
                    &mut toggle_fs,
                ) {
                    if toggle_fs {
                        self.pending_toggle_fullscreen = true;
                    }
                    ctx.request_repaint();
                }
            }
        } else if !hotkey_recording
            && !search_owns_keyboard
            && !ctx.wants_keyboard_input()
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            let classic = self.shell.classic_mut();
            if classic.queue_drawer_open && !classic.now_playing_open {
                classic.queue_drawer_open = false;
                ctx.request_repaint();
            } else if classic.now_playing_open {
                classic.now_playing_open = false;
                ctx.request_repaint();
            }
        }

        let active_hotkeys = self.shell.classic().appearance.m3e.hotkeys.clone();
        self.m3e_shell.set_queue_shortcut_down(
            m3e_active
                && !hotkey_recording
                && !search_owns_keyboard
                && queue_shortcut_held(ctx, &active_hotkeys),
        );
        for (action, repeat) in consume_shortcut_actions_with_config(
            ctx,
            &active_hotkeys,
            search_owns_keyboard,
            hotkey_recording,
        ) {
            match action {
                ShortcutAction::JumpToVibe
                | ShortcutAction::JumpToHome
                | ShortcutAction::NextTab
                | ShortcutAction::PrevTab
                | ShortcutAction::JumpToTab1
                | ShortcutAction::JumpToTab2
                | ShortcutAction::JumpToTab3
                | ShortcutAction::JumpToTab4 => {
                    if m3e_active && !repeat {
                        use crate::ui::m3e::shell::M3eDestination as D;
                        let nav_opt = match action {
                            ShortcutAction::JumpToVibe | ShortcutAction::JumpToTab1 => {
                                self.m3e_shell.jump_to_destination(D::Bento)
                            }
                            ShortcutAction::JumpToHome | ShortcutAction::JumpToTab2 => {
                                self.m3e_shell.jump_to_destination(D::Home)
                            }
                            ShortcutAction::JumpToTab3 => {
                                self.m3e_shell.jump_to_destination(D::Explore)
                            }
                            ShortcutAction::JumpToTab4 => {
                                self.m3e_shell.jump_to_destination(D::Library)
                            }
                            ShortcutAction::NextTab => self.m3e_shell.cycle_top_tab(1),
                            ShortcutAction::PrevTab => self.m3e_shell.cycle_top_tab(-1),
                            _ => None,
                        };
                        if let Some(nav) = nav_opt {
                            let classic = self.shell.classic_mut();
                            classic.nav = nav;
                            classic.pending_scroll_reset = true;
                            classic.tab_changed_this_frame = true;
                        }
                        self.pending_toggle_fullscreen |= self.window_fullscreen;
                        self.apply_views_actions(
                            ctx,
                            state,
                            ViewsActions {
                                close_playlist_page: self.playlist_page.is_some(),
                                close_artist_page: self.artist_page.is_some(),
                                ..Default::default()
                            },
                        );
                        ctx.request_repaint();
                    }
                }
                ShortcutAction::ToggleM3eStudio => {
                    if m3e_active && !repeat {
                        self.m3e_shell.toggle_settings();
                        ctx.request_repaint();
                    }
                }
                ShortcutAction::OpenFullSettings => {
                    if m3e_active && !repeat {
                        let detail_open =
                            self.playlist_page.is_some() || self.artist_page.is_some();
                        if self.m3e_shell.toggle_full_settings(detail_open) {
                            self.pending_toggle_fullscreen |= self.window_fullscreen;
                            self.apply_views_actions(ctx, state, ViewsActions {
                                close_playlist_page: self.playlist_page.is_some(),
                                close_artist_page: self.artist_page.is_some(),
                                ..Default::default()
                            });
                        }
                        ctx.request_repaint();
                    }
                }
                ShortcutAction::FocusSearch => {
                    if m3e_active {
                        self.m3e_shell.close_focus();
                    }
                    let classic = self.shell.classic_mut();
                    classic.now_playing_open = false;
                    classic.search_bar.focus_requested = true;
                    ctx.request_repaint();
                }
                ShortcutAction::ToggleMiniPlayer => {
                    self.pending_toggle_mini_player = true;
                }
                ShortcutAction::ToggleFullscreen => {
                    self.pending_toggle_fullscreen = true;
                    ctx.request_repaint();
                }
                ShortcutAction::TogglePause => {
                    self.was_playing_last_frame = false;
                    self.engine.toggle_pause();
                }
                ShortcutAction::SeekBackward => {
                    self.seek_by_key(ctx, state, true, repeat);
                }
                ShortcutAction::SeekForward => {
                    self.seek_by_key(ctx, state, false, repeat);
                }
                ShortcutAction::PreviousTrack => {
                    self.shell.classic_mut().seek_latch.clear();
                    self.engine.prev();
                }
                ShortcutAction::NextTrack => {
                    self.advance_next_or_auto_vibe(ctx, state);
                }
                ShortcutAction::VolumeUp => {
                    let step = self.shell.classic().appearance.volume_step as f32 / 100.0;
                    self.engine.set_volume((state.volume + step).clamp(0.0, 1.0));
                }
                ShortcutAction::VolumeDown => {
                    let step = self.shell.classic().appearance.volume_step as f32 / 100.0;
                    self.engine.set_volume((state.volume - step).clamp(0.0, 1.0));
                }
                ShortcutAction::ToggleMute => {
                    if state.volume > 0.01 {
                        self.last_non_zero_volume = state.volume;
                        self.engine.set_volume(0.0);
                    } else {
                        let restore = self.last_non_zero_volume.clamp(0.05, 1.0);
                        self.engine.set_volume(restore);
                    }
                    ctx.request_repaint();
                }
                ShortcutAction::ToggleQueue => {
                    if self.is_m3e_active() {
                        if repeat && self.m3e_shell.queue_shortcut_targets_vibe(self.window_fullscreen) {
                            continue;
                        }
                        self.m3e_shell.toggle_queue_in_context(self.window_fullscreen);
                    } else {
                        let classic = self.shell.classic_mut();
                        if classic.now_playing_open {
                            classic.np_tab = classic.np_tab.toggle(NpTab::UpNext);
                        } else {
                            classic.queue_drawer_open = !classic.queue_drawer_open;
                        }
                    }
                    ctx.request_repaint();
                }
                ShortcutAction::ToggleFocusView => {
                    if self.is_m3e_active() {
                        if self.window_fullscreen {
                            self.m3e_shell.close_focus();
                            self.pending_toggle_fullscreen = true;
                        } else {
                            self.m3e_shell.toggle_focus();
                        }
                    } else {
                        let classic = self.shell.classic_mut();
                        classic.now_playing_open = !classic.now_playing_open;
                        if classic.now_playing_open {
                            classic.queue_drawer_open = false;
                            classic.search_bar.suggestions_open = false;
                        }
                    }
                    ctx.request_repaint();
                }
                ShortcutAction::ZoomIn => {
                    let theme_preset = self.theme_preset;
                    let classic = self.shell.classic_mut();
                    classic.appearance.ui_zoom = (classic.appearance.ui_zoom + 0.05).clamp(0.8, 1.5);
                    let accent = classic.last_theme_accent;
                    classic.sync_appearance(ctx, accent, theme_preset, true);
                }
                ShortcutAction::ZoomOut => {
                    let theme_preset = self.theme_preset;
                    let classic = self.shell.classic_mut();
                    classic.appearance.ui_zoom = (classic.appearance.ui_zoom - 0.05).clamp(0.8, 1.5);
                    let accent = classic.last_theme_accent;
                    classic.sync_appearance(ctx, accent, theme_preset, true);
                }
                ShortcutAction::ZoomReset => {
                    let theme_preset = self.theme_preset;
                    let classic = self.shell.classic_mut();
                    classic.appearance.ui_zoom = 1.0;
                    let accent = classic.last_theme_accent;
                    classic.sync_appearance(ctx, accent, theme_preset, true);
                }
            }
        }
    }

    fn sync_smtc(&mut self, state: &AudioState) {
        let Some(ref smtc_tx) = self.smtc_tx else {
            return;
        };

        let cur_track_id = state.active_track.as_ref().map(|t| t.id);
        let track_changed = cur_track_id != self.smtc_track_id;
        let mut metadata = None;
        if track_changed {
            self.smtc_track_id = cur_track_id;
            if let Some(ref track) = state.active_track {
                let duration =
                    (track.duration_ms > 0).then(|| Duration::from_millis(track.duration_ms));
                metadata = Some(OwnedSmtcMetadata {
                    title: Some(track.title.clone()),
                    artist: Some(track.artist.clone()),
                    duration,
                    cover_url: track.artwork_url.clone(),
                });
            }
        }

        let desired_status = if state.active_track.is_none() {
            SmtcPlaybackStatus::Stopped
        } else if state.is_playing {
            SmtcPlaybackStatus::Playing
        } else {
            SmtcPlaybackStatus::Paused
        };

        let expected_pos = if self.smtc_status == SmtcPlaybackStatus::Playing {
            self.smtc_last_pos_ms
                .saturating_add(self.smtc_last_sync.elapsed().as_millis() as u64)
        } else {
            self.smtc_last_pos_ms
        };
        let pos_jumped = state.position_ms.abs_diff(expected_pos) > 2_000;

        let mut playback = None;
        if track_changed || desired_status != self.smtc_status || pos_jumped {
            self.smtc_status = desired_status;
            self.smtc_last_pos_ms = state.position_ms;
            self.smtc_last_sync = Instant::now();

            let progress = Some(MediaPosition(Duration::from_millis(state.position_ms)));
            playback = Some(match desired_status {
                SmtcPlaybackStatus::Stopped => MediaPlayback::Stopped,
                SmtcPlaybackStatus::Playing => MediaPlayback::Playing { progress },
                SmtcPlaybackStatus::Paused => MediaPlayback::Paused { progress },
            });
        }

        if metadata.is_some() || playback.is_some() {
            let _ = smtc_tx.send(SmtcCmd { metadata, playback });
        }
    }

    /// Runs one egui UI frame and returns `(window_actions, optional_next_repaint_delay)`.
    /// Returns `None` for the repaint delay when paused and idle (0 Hz).
    /// Headless background maintenance while minimized or occluded (0 FPS, no egui layout,
    /// no D3D11): drains async Auto-Vibe results, triggers Auto-Vibe refill on track change/end,
    /// and keeps Windows SMTC metadata & status synchronized.
    pub fn sync_background(&mut self, ctx: &egui::Context) {
        self.poll_async_results();
        self.poll_auth_events(ctx);
        self.poll_download_events(ctx);
        let state = self.engine.snapshot();
        self.maybe_trigger_auto_vibe(ctx, &state);
        if self.was_playing_last_frame
            && !state.is_playing
            && !state.is_buffering
            && state.loading_track.is_none()
            && state.auto_radio_enabled
            && !Self::has_queued_next_track(&state)
        {
            if let Some(ref seed) = state.active_track {
                if Some(seed.id) == self.last_playing_track_id
                    && state.duration_ms > 0
                    && state.position_ms + 1_500 >= state.duration_ms
                {
                    let seed_cloned = seed.clone();
                    self.spawn_auto_vibe_refill(ctx, &seed_cloned, true);
                }
            }
        }
        self.was_playing_last_frame = state.is_playing;
        if state.is_playing {
            self.last_playing_track_id = state.active_track.as_ref().map(|t| t.id);
        }
        self.tick_listening_stats(Some(ctx), &state, Instant::now());
        self.sync_smtc(&state);
    }

    fn update_view_arrival(&mut self, ctx: &egui::Context) {
        let classic = self.shell.classic();
        let previous = classic.last_view_key;
        let current = classic.current_view_key(
            &self.explore_state,
            &self.search_state,
            self.artist_page.as_ref(),
            self.playlist_page.as_ref(),
        );
        if current == previous {
            return;
        }

        let nav_changed = current.nav != previous.nav;
        let navigated = nav_changed || current.detail != previous.detail;
        if navigated {
            arrive::page(ctx, ctx.input(|i| i.time));
        } else if !self.reset_view_content_arrival(ctx, previous, current) {
            self.shell.classic_mut().last_view_key = current;
            return;
        }

        let m3e = self.is_m3e_active();
        let classic = self.shell.classic_mut();
        classic.last_view_key = current;
        classic.pending_scroll_reset |= navigated || !m3e;
        classic.tab_changed_this_frame |= nav_changed;
        classic.arrive_active = true;
        if current.nav != NavDestination::Settings {
            classic.cache_status = None;
        }
        ctx.request_repaint();
    }

    fn reset_view_content_arrival(
        &self,
        ctx: &egui::Context,
        previous: ViewKey,
        current: ViewKey,
    ) -> bool {
        let m3e = self.is_m3e_active();
        match current.nav {
            NavDestination::Explore
                if current.detail == DetailKindKey::None
                    && (previous.explore_kind, previous.explore_genre, previous.explore_vibe)
                        != (current.explore_kind, current.explore_genre, current.explore_vibe) =>
            {
                let explore = &self.explore_state;
                if m3e {
                    if previous.explore_vibe != current.explore_vibe {
                        arrive::reset_group(ctx, ("m3e_explore_vibe_content", current.explore_vibe));
                    }
                    if (previous.explore_kind, previous.explore_genre)
                        != (current.explore_kind, current.explore_genre)
                    {
                        for has_items in [false, true] {
                            arrive::reset_group(
                                ctx,
                                (
                                    "m3e_explore_content",
                                    current.explore_kind,
                                    current.explore_genre,
                                    has_items,
                                ),
                            );
                        }
                    }
                } else {
                    let kind = current.explore_kind.as_api_str();
                    let genre = explore.selected_genre().id;
                    arrive::reset_group(ctx, ("explore_highlights", kind, genre));
                    let list = format!("bong_explore_{kind}_{genre}");
                    reset_arrival_chunks(ctx, explore.current_tracks().len(), |chunk| {
                        ("track_list", list.as_str(), chunk)
                    });
                }
            }
            NavDestination::Search
                if current.detail == DetailKindKey::None
                    && (previous.search_tab, previous.search_gen)
                        != (current.search_tab, current.search_gen) =>
            {
                if m3e {
                    for empty in [false, true] {
                        arrive::reset_group(ctx, ("m3e_search_content", empty));
                    }
                } else {
                    let results = &self.search_state.results;
                    match current.search_tab {
                        SearchTab::All => {
                            for group in [
                                "search_top_section",
                                "search_artists_shelf_items",
                                "search_playlists_shelf_items",
                            ] {
                                arrive::reset_group(ctx, group);
                            }
                            arrive::reset_group(
                                ctx,
                                ("track_list", "search_featured_tracks", 0_usize),
                            );
                            reset_arrival_chunks(
                                ctx,
                                results.tracks.len().saturating_sub(4),
                                |chunk| ("track_list", "search_more_tracks", chunk),
                            );
                        }
                        SearchTab::Tracks => {
                            reset_arrival_chunks(ctx, results.tracks.len(), |chunk| {
                                ("search_tracks_tab_rows", chunk)
                            });
                        }
                        SearchTab::Playlists => {
                            reset_arrival_chunks(ctx, results.playlists.len(), |chunk| {
                                ("search_playlists_tab_rows", chunk)
                            });
                        }
                        SearchTab::Artists => {
                            reset_arrival_chunks(ctx, results.artists.len(), |chunk| {
                                ("search_artists_tab_rows", chunk)
                            });
                        }
                    }
                }
            }
            NavDestination::Library
                if current.detail == DetailKindKey::None
                    && previous.library_subtab != current.library_subtab =>
            {
                if m3e {
                    for has_items in [false, true] {
                        arrive::reset_group(
                            ctx,
                            (
                                "m3e_library_content",
                                std::mem::discriminant(&current.library_subtab),
                                has_items,
                            ),
                        );
                    }
                } else {
                    let (group, len) = match current.library_subtab {
                        LibrarySubTab::Liked => {
                            arrive::reset_group(ctx, "lib_liked_highlights");
                            reset_arrival_chunks(ctx, self.liked_tracks.len(), |chunk| {
                                ("track_list", "bong_lib_liked_rows", chunk)
                            });
                            return true;
                        }
                        LibrarySubTab::History => {
                            arrive::reset_group(ctx, "lib_history_highlights");
                            ("lib_history", self.history.len())
                        }
                        LibrarySubTab::Downloads => {
                            arrive::reset_group(ctx, "lib_downloads_active");
                            ("lib_downloads", self.downloads_ui.items.len())
                        }
                        LibrarySubTab::Playlists => {
                            ("lib_my_playlists", self.account.playlists.items.len())
                        }
                        LibrarySubTab::Followings => {
                            ("lib_my_followings", self.account.followings.items.len())
                        }
                    };
                    reset_arrival_chunks(ctx, len, |chunk| (group, chunk));
                }
            }
            NavDestination::Artist if previous.artist_tab != current.artist_tab => {
                let Some(page) = self.artist_page.as_ref() else {
                    return false;
                };
                let artist_id = page.artist.id;
                let tab = current.artist_tab;
                if m3e {
                    for has_items in [false, true] {
                        arrive::reset_group(
                            ctx,
                            (
                                "m3e_art_content",
                                artist_id,
                                std::mem::discriminant(&tab),
                                has_items,
                            ),
                        );
                    }
                } else if tab == ArtistSubTab::Playlists {
                    reset_arrival_chunks(ctx, page.playlists.items.len(), |chunk| {
                        ("artist_pl_rows", artist_id, chunk)
                    });
                } else {
                    let list = format!("artist_page_{artist_id}_{}", tab.label());
                    reset_arrival_chunks(ctx, page.active_tracks().len(), |chunk| {
                        ("track_list", list.as_str(), chunk)
                    });
                }
            }
            NavDestination::Settings
                if !m3e
                    && current.detail == DetailKindKey::None
                    && previous.settings_tab != current.settings_tab =>
            {
                arrive::reset_group(ctx, "settings_cards");
            }
            _ => return false,
        }
        true
    }

    pub fn update(
        &mut self,
        ctx: &egui::Context,
        window_maximized: bool,
    ) -> (WindowActions, Option<Duration>) {
        let now = Instant::now();
        let window_hidden = !self.window_visible || self.window_minimized;
        // Capture raw input events before shortcuts consume Key events.
        // Non-blocking pacing is owned by `FramePacer` in `main.rs` (no `thread::sleep` on UI thread).
        let input_activity = detect_input_activity(ctx, &mut self.last_screen_rect);

        self.maybe_start_history_backfill(ctx);
        if std::mem::take(&mut self.startup_auth_pending) {
            self.start_fetch_account_profile(ctx, false);
        }
        if !self.is_mini_player() {
            if self.shell.classic().nav == NavDestination::Home && self.playlist_page.is_none() {
                self.maybe_start_home_feed(ctx, false);
            } else if self.shell.classic().nav == NavDestination::Feed
                && self.playlist_page.is_none()
                && self.account.is_signed_in()
                && !self.feed_state.loaded
                && !self.feed_state.loading
                && self.feed_state.error_msg.is_none()
            {
                self.start_fetch_feed(ctx, false);
            }
        }
        self.poll_async_results();
        self.poll_auth_events(ctx);
        self.poll_download_events(ctx);
        if !self.is_mini_player() {
            self.maybe_spawn_autocomplete(ctx);

            if self.shell.classic().nav == NavDestination::Settings
                && self.last_ram_sample.elapsed() >= Duration::from_secs(2)
            {
                self.last_ram_sample = now;
                self.spawn_ram_sample(ctx);
            }
        }

        let state = self.engine.snapshot();
        let active_cover_url = state
            .active_track
            .as_ref()
            .or(state.loading_track.as_ref())
            .and_then(|t| t.artwork_url.as_deref());
        let backdrop_cover_url = self
            .shell
            .classic()
            .np_transition
            .prev_cover_url
            .as_deref();
        self.artwork
            .set_pinned(ctx, active_cover_url, backdrop_cover_url);
        self.artwork.poll(ctx);
        // Clear any stale seek latch the exact frame the audible active track changes (Auto-Advance or manual).
        let current_active_id = state.active_track.as_ref().map(|t| t.id);
        if current_active_id != self.last_active_track_id {
            let switched_tracks = current_active_id.is_some() && self.last_active_track_id.is_some();
            self.last_active_track_id = current_active_id;
            self.shell.classic_mut().seek_latch.clear();
            if switched_tracks {
                self.shell.classic_mut().mascot.on_track_changed();
            }
        }
        crate::ui::row_drag::cancel_if_requested(ctx, &mut self.row_drag);
        self.handle_keyboard_shortcuts(ctx, &state);
        self.maybe_fetch_np_related(ctx, &state);
        self.maybe_trigger_auto_vibe(ctx, &state);
        if self.was_playing_last_frame
            && !state.is_playing
            && !state.is_buffering
            && state.loading_track.is_none()
            && state.auto_radio_enabled
            && !Self::has_queued_next_track(&state)
        {
            if let Some(ref seed) = state.active_track {
                if Some(seed.id) == self.last_playing_track_id
                    && state.duration_ms > 0
                    && state.position_ms + 1_500 >= state.duration_ms
                {
                    let seed_cloned = seed.clone();
                    self.spawn_auto_vibe_refill(ctx, &seed_cloned, true);
                }
            }
        }
        self.was_playing_last_frame = state.is_playing;
        if state.is_playing {
            self.last_playing_track_id = state.active_track.as_ref().map(|t| t.id);
        }
        self.tick_listening_stats(Some(ctx), &state, now);
        self.sync_smtc(&state);

        if state.generation_id != self.last_history_gen
            && state.active_track.is_some()
            && state.loading_track.is_none()
        {
            self.last_history_gen = state.generation_id;
            self.refresh_history(ctx);
            if self.home_feed.quick_picks.is_empty() {
                self.home_feed_auto_started = false;
            }
        }



        // Keyboard actions can change the view before the shell compares its view key.
        self.update_view_arrival(ctx);
        let active_for_np = state
            .active_track
            .as_ref()
            .or(state.loading_track.as_ref());
        let np_related_tracks = active_for_np
            .and_then(|t| self.np_related_cache.get(&t.id))
            .map_or(&[][..], Vec::as_slice);
        let np_artist_tracks = active_for_np
            .map(|t| self.collect_np_artist_tracks(t, np_related_tracks))
            .unwrap_or_default();
        let np_related_loading = active_for_np
            .is_some_and(|t| self.np_related_loading_for == Some(t.id));

        let combined_search_err = self.error_msg.clone().or_else(|| state.last_error.clone());
        let frame_out = {
            let is_search = self.shell.classic().nav == NavDestination::Search;
            let active_lang = self.shell.classic().appearance.language;
            let status_msg = if self.status_msg.is_empty() {
                crate::ui::i18n::tr(
                    active_lang,
                    "Sẵn sàng. Tìm kiếm bài hát hoặc dán link SoundCloud.",
                    "Ready. Search for tracks or paste a SoundCloud URL.",
                )
            } else {
                &self.status_msg
            };
            let err_ref = if is_search {
                combined_search_err.as_deref()
            } else {
                self.error_msg.as_deref()
            };
            let UiShell::Classic(ref mut classic) = self.shell;
            let frame_input = ClassicFrameInput {
                state: &state,
                audio_level: self.engine.audio_level(),
                account: &mut self.account,
                feed_state: &self.feed_state,
                liked_ids: &self.liked_ids,
                liked_tracks: &self.liked_tracks,
                history: &self.history,
                home_feed: &self.home_feed,
                np_related_tracks,
                np_artist_tracks: &np_artist_tracks,
                np_related_loading,
                explore_state: &self.explore_state,
                search_state: &self.search_state,
                artist_page: self.artist_page.as_ref(),
                playlist_page: self.playlist_page.as_ref(),
                is_searching: self.is_searching,
                status_msg,
                error_msg: err_ref,
                has_dismissable_error: self.error_msg.is_some(),
                ram: self.ram,
                gpu_adapter_name: &self.gpu_adapter_name,
                window_maximized,
                window_fullscreen: self.window_fullscreen,
                window_visible: self.window_visible,
                window_minimized: self.window_minimized,
                theme_preset: self.theme_preset,
                wallpaper_path: self.wallpaper_path.as_deref(),
                wallpaper_backdrop: &mut self.wallpaper_backdrop,
                artwork: &mut self.artwork,
                row_drag: &mut self.row_drag,
                volume_wheel: &mut self.volume_wheel,
                seek_wheel: &mut self.seek_wheel,
                cache_storage: &mut self.cache_storage,
                data_dir: &self.data_dir,
                downloads: &mut self.downloads_ui,
            };
            let use_m3e = classic.appearance.ui_family == bong::config::UiFamily::M3eExpressive
                && !classic.mini_player;
            if use_m3e {
                self.m3e_shell.render_frame(ctx, classic, frame_input)
            } else {
                let output = classic.render_frame(ctx, frame_input);
                if self.row_drag.is_some() {
                    crate::ui::m3e::layers::enforce_m3e_layer_stack(ctx);
                }
                output
            }
        };
        // Sweep stale/over-budget covers AFTER render_frame updates `drawn` on visible covers.
        self.artwork.sweep(Instant::now());
        if self.shell.classic_mut().mascot.take_settings_dirty() {
            let prefs: bong::db::MascotDbSettings = self.shell.classic().mascot.settings.into();
            let _ = self.db_ui_tx.send(Box::new(move |db| {
                let _ = db.set_mascot_settings(&prefs);
            }));
        }

        if self.shell.classic().appearance.audio_dsp != self.last_applied_dsp {
            let dsp = self.shell.classic().appearance.audio_dsp.clone();
            self.engine.apply_dsp_config(&dsp);
            self.last_applied_dsp = dsp;
        }

        if let Some(dest) = frame_out.nav_switched {
            if let Some(prev) = self.playlist_cancel.take() {
                prev.cancel();
            }
            self.playlist_page = None;
            if dest != NavDestination::Artist {
                if let Some(prev) = self.artist_cancel.take() {
                    prev.cancel();
                }
                if let Some(prev) = self.artist_tab_cancel.take() {
                    prev.cancel();
                }
                self.artist_page = None;
            }
            match dest {
                NavDestination::Home => {
                    self.refresh_history(ctx);
                    self.refresh_liked(ctx);
                    self.maybe_start_home_feed(ctx, false);
                }
                NavDestination::Library => {
                    self.refresh_history(ctx);
                    self.refresh_liked(ctx);
                }
                NavDestination::Explore => {
                    let kind = self.explore_state.kind;
                    let genre_id = self.explore_state.selected_genre_id;
                    self.select_explore_chart(ctx, kind, genre_id, false);
                }
                NavDestination::Feed => {
                    if self.account.is_signed_in()
                        && !self.feed_state.loaded
                        && !self.feed_state.loading
                    {
                        self.start_fetch_feed(ctx, false);
                    }
                }
                NavDestination::Settings => {
                    self.last_ram_sample = now;
                    self.spawn_ram_sample(ctx);
                }
                NavDestination::Search | NavDestination::Artist => {}
            }
        } else if self.shell.classic().nav == NavDestination::Explore
            && self.playlist_page.is_none()
            && self.explore_state.current_page().is_none()
            && self.explore_state.loading_key.is_none()
            && self.explore_state.error_msg.is_none()
        {
            let kind = self.explore_state.kind;
            let genre_id = self.explore_state.selected_genre_id;
            self.select_explore_chart(ctx, kind, genre_id, false);
        }

        self.apply_player_actions(ctx, &state, frame_out.player_actions);
        self.apply_views_actions(ctx, &state, frame_out.view_actions);
        if let Some((idx, expected_id)) = self.m3e_shell.take_pending_drag_remove() {
            self.remove_queue_track_with_toast(ctx, idx, Some(expected_id));
        }
        if let Some(q) = frame_out.submit_search_query {
            self.submit_query(ctx, &q, false);
        }

        match frame_out.toast_undo {
            Some(ToastUndoAction::RestoreLike { track, was_liked }) => {
                if self.liked_ids.contains(&track.id) != was_liked {
                    self.toggle_like_track_with_toast(ctx, &track, false);
                }
                ctx.request_repaint();
            }
            Some(ToastUndoAction::RestoreQueueTrack { index, track }) => {
                let cur_len = self.engine.snapshot().queue.len();
                self.engine.insert_in_queue(index.min(cur_len), track);
                self.auto_vibe_last_triggered = None;
                let post = self.engine.snapshot();
                self.maybe_trigger_auto_vibe(ctx, &post);
                ctx.request_repaint();
            }
            None => {}
        }

        let now_time = ctx.input(|i| i.time);
        let seek_wait = if self.seek_wheel.has_pending()
            || self.shell.classic().seek_latch.wheel_target_ms.is_some()
        {
            let rest_state = self.engine.snapshot();
            self.seek_wheel_rest(&rest_state, now_time)
        } else {
            self.seek_wheel.now = now_time;
            None
        };

        self.update_view_arrival(ctx);

        let artist_loading = self
            .artist_page
            .as_ref()
            .is_some_and(|p| p.is_loading_any())
            || self
                .playlist_page
                .as_ref()
                .is_some_and(|p| p.is_loading_any())
            || self.feed_state.is_loading_any()
            || self.account.is_busy();
        let use_m3e = self.is_m3e_active();
        let disc_active = if use_m3e {
            self.m3e_shell.disc_motion_active()
        } else {
            self.shell.classic().disc_spin_active
                || (self.shell.classic().mascot.settings.enabled
                    && self.shell.classic().mascot.needs_repaint())
        };
        let eq_shown = if use_m3e {
            self.m3e_shell.playing_motion_active()
        } else {
            equalizer_shown(ctx)
        };
        self.disc_motion_active_last_frame = !window_hidden && disc_active && state.is_playing;
        self.equalizer_active_last_frame = !window_hidden && eq_shown && state.is_playing;
        let classic = self.shell.classic();
        let next_repaint = compute_next_repaint(RepaintScheduleInput {
            window_hidden,
            has_active_animation: if use_m3e {
                self.m3e_shell.needs_repaint() || classic.arrive_active
            } else {
                classic.has_active_animation()
            },
            active_scroll: classic.has_active_scroll(),
            active_interaction: input_activity.active_interaction,
            pointer_moved: input_activity.pointer_moved,
            bg_drift_active: if use_m3e {
                false
            } else {
                classic.bg_drift_active || classic.backdrop_animating
            },
            disc_spin_active: disc_active,
            skeleton_shown: skeleton_shown(ctx),
            equalizer_shown: eq_shown,
            pending_key_seek: classic.seek_latch.pending_key_seek.is_some(),
            debounce_repaint: frame_out.debounce_repaint,
            is_playing: state.is_playing,
            is_buffering: state.is_buffering,
            is_crossfading: state.is_crossfading,
            is_searching: self.is_searching || self.search_state.is_loading_any(),
            artist_loading,
            home_recs_loading: self.home_feed.is_loading,
            explore_loading: self.explore_state.is_loading_any(),
            auto_vibe_loading: self.auto_vibe_loading || self.np_related_loading_for.is_some(),
            pending_seek: classic.seek_latch.pending_seek.is_some(),
            toast_remaining: classic.toast.remaining(now),
        });
        let seek_wait = if window_hidden { None } else { seek_wait };
        let next_repaint = match (next_repaint, seek_wait) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        };

        let mut win_actions = frame_out.win_actions;
        win_actions.toggle_mini_player |= std::mem::take(&mut self.pending_toggle_mini_player);
        win_actions.toggle_fullscreen |= std::mem::take(&mut self.pending_toggle_fullscreen);
        (win_actions, next_repaint)
    }

    pub fn volume_by_wheel(
        &mut self,
        ctx: &egui::Context,
        events: &mut Vec<egui::Event>,
        phases: &mut VecDeque<egui::TouchPhase>,
        time: f64,
    ) -> bool {
        let (down, pointer) = ctx.input(|i| (i.pointer.any_down(), i.pointer.latest_pos()));
        if down {
            self.volume_wheel.cancel_active();
        }
        let step = self.shell.classic().appearance.volume_step;
        let (delta, consumed) = self.volume_wheel.take(
            events,
            phases,
            time,
            pointer,
            &self.seek_wheel.drawn,
            volume_wheel::per_px(step),
        );
        self.seek_wheel.drawn.clear();
        if delta != 0.0 {
            let vol = self.engine.snapshot().volume;
            let to = (vol + delta).clamp(0.0, 1.0);
            if (to - vol).abs() > f32::EPSILON {
                self.engine.set_volume(to);
            }
        }
        consumed
    }

    pub fn seek_by_wheel(
        &mut self,
        ctx: &egui::Context,
        events: &mut Vec<egui::Event>,
        phases: &mut VecDeque<egui::TouchPhase>,
        time: f64,
    ) -> bool {
        if !self.seek_wheel.is_over() {
            return false;
        }
        let state = self.engine.snapshot();
        let song = state.active_track.as_ref().map(|t| t.id);
        self.seek_wheel_keep(song);
        let total = Self::seek_length(&state);
        let pos = self
            .shell
            .classic()
            .seek_latch
            .wheel_target_ms
            .unwrap_or(state.position_ms) as f32
            / 1000.0;
        let (down, pointer) = ctx.input(|i| (i.pointer.any_down(), i.pointer.latest_pos()));
        if down || state.active_track.is_none() {
            self.seek_wheel.clear_over();
        }
        let consumed = self.seek_wheel.take(
            events,
            phases,
            time,
            pointer,
            pos.min(total.max(0.0)),
            total,
        );
        if consumed {
            if let Some(target_ms) = self.seek_wheel.target_ms() {
                self.shell.classic_mut().seek_latch.wheel_target_ms = Some(target_ms);
                self.engine.prefetch_seek_target(target_ms);
            }
        }
        consumed
    }

    fn seek_length(state: &AudioState) -> f32 {
        let ms = if state.duration_ms > 0 {
            state.duration_ms
        } else {
            state.active_track.as_ref().map_or(0, |t| t.duration_ms)
        };
        ms as f32 / 1000.0
    }

    fn seek_wheel_drop(&mut self) {
        self.shell.classic_mut().seek_latch.wheel_target_ms = None;
        self.seek_wheel.reset();
    }

    fn seek_wheel_keep(&mut self, song: Option<u64>) {
        let shown = self.shell.classic().seek_latch.wheel_target_ms;
        if self.seek_wheel.stale(shown, song) {
            self.seek_wheel_drop();
        }
        self.seek_wheel.set_song(song);
    }

    fn seek_wheel_seeked(&mut self, at_secs: f32, now: f64, song: Option<u64>) {
        self.seek_wheel.now = now;
        if self
            .seek_wheel
            .target()
            .is_some_and(|t| (t - at_secs).abs() > 0.01)
        {
            self.seek_wheel_drop();
        }
        if self.seek_wheel.target().is_none() && self.seek_wheel.hold(at_secs, song) {
            self.shell.classic_mut().seek_latch.wheel_target_ms = self.seek_wheel.target_ms();
        }
    }

    fn seek_by_key(&mut self, ctx: &egui::Context, state: &AudioState, back: bool, repeat: bool) {
        let (down, time) = ctx.input(|i| (i.pointer.any_down(), i.time));
        if state.active_track.is_none() || down {
            return;
        }
        let song = state.active_track.as_ref().map(|t| t.id);
        self.seek_wheel_keep(song);
        let total = Self::seek_length(state);
        let pos = self
            .shell
            .classic()
            .seek_latch
            .wheel_target_ms
            .unwrap_or(state.position_ms) as f32
            / 1000.0;
        let now_seek = self
            .seek_wheel
            .key(back, repeat, time, pos.min(total.max(0.0)), total);
        if let Some(target_ms) = self.seek_wheel.target_ms() {
            self.shell.classic_mut().seek_latch.wheel_target_ms = Some(target_ms);
            if let Some(t) = now_seek {
                self.engine.seek((t * 1000.0).round().max(0.0) as u64);
            } else {
                self.engine.prefetch_seek_target(target_ms);
            }
        }
        ctx.request_repaint();
    }

    fn seek_wheel_rest(&mut self, state: &AudioState, now: f64) -> Option<Duration> {
        self.seek_wheel.now = now;
        let song = state.active_track.as_ref().map(|t| t.id);
        self.seek_wheel_keep(song);
        if let Some(t) = self.seek_wheel.settled(now) {
            self.engine.seek((t * 1000.0).round().max(0.0) as u64);
        }
        if self
            .seek_wheel
            .landed(now, state.position_ms as f32 / 1000.0)
        {
            self.seek_wheel_drop();
        }
        self.seek_wheel
            .wait(now)
            .map(|wait| Duration::from_secs_f32(wait.max(0.0)))
    }
}

/// Picks the track whose `related` list should be fetched now, or `None` if cached/in flight.
/// Prefetches for the *playing* track even with the Related tab closed (so opening it is instant),
/// but only reaches for a still-loading track once the tab is actually open, so playback start
/// never competes with secondary network work.
fn related_fetch_target(
    tab_open: bool,
    active: Option<u64>,
    loading: Option<u64>,
    is_cached: impl Fn(u64) -> bool,
    in_flight: Option<u64>,
) -> Option<u64> {
    let seed = if tab_open { active.or(loading) } else { active }?;
    (!is_cached(seed) && in_flight != Some(seed)).then_some(seed)
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct InputActivity {
    pub active_interaction: bool,
    pub pointer_moved: bool,
}

pub(crate) fn detect_input_activity(
    ctx: &egui::Context,
    last_screen_rect: &mut Option<egui::Rect>,
) -> InputActivity {
    ctx.input(|i| {
        let screen = i.screen_rect();
        let geometry_changed = last_screen_rect
            .replace(screen)
            .is_some_and(|prev| prev != screen);
        let mut active_interaction = geometry_changed || i.pointer.any_down();
        let mut pointer_moved = false;
        for ev in &i.events {
            match ev {
                egui::Event::MouseWheel { .. }
                | egui::Event::PointerButton { .. }
                | egui::Event::Key { .. }
                | egui::Event::Text(_)
                | egui::Event::Ime(_)
                | egui::Event::Zoom(_)
                | egui::Event::Touch { .. } => {
                    active_interaction = true;
                }
                egui::Event::PointerMoved(_) => {
                    pointer_moved = true;
                }
                _ => {}
            }
        }
        InputActivity {
            active_interaction,
            pointer_moved,
        }
    })
}

fn reset_arrival_chunks<K: std::hash::Hash>(
    ctx: &egui::Context,
    len: usize,
    key: impl Fn(usize) -> K,
) {
    // Classic track lists and the tab-specific row cascades group six rows at a time.
    for chunk in 0..len.div_ceil(6) {
        arrive::reset_group(ctx, key(chunk));
    }
}

pub(crate) const HIDDEN_BOOKKEEPING_REPAINT: Duration = Duration::from_millis(1_000);
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) const POINTER_MOVE_REPAINT: Duration = Duration::from_millis(16);

#[cfg_attr(not(test), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FramePace {
    /// Paused & no active animations (0 FPS).
    Idle,
    /// Minimized / hidden / occluded bookkeeping only (1 FPS = 1000 ms, 0 D3D11 draws).
    HiddenBookkeeping,
    /// Playing idle with display pacing supplied by `FramePacer`.
    PlayingIdle,
    /// Pointer movement without active scroll/click/drag/key/resize (60 FPS = 16 ms).
    PointerMove,
    /// Active interaction, scroll, resize, or transitions with display pacing supplied by `FramePacer`.
    FullRate,
}

impl FramePace {
    #[cfg_attr(not(test), allow(dead_code))]
    pub const fn cadence(self) -> Option<Duration> {
        match self {
            Self::Idle => None,
            Self::HiddenBookkeeping => Some(HIDDEN_BOOKKEEPING_REPAINT),
            Self::PlayingIdle | Self::FullRate => Some(Duration::ZERO),
            Self::PointerMove => Some(POINTER_MOVE_REPAINT),
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct RepaintScheduleInput {
    pub window_hidden: bool,
    pub has_active_animation: bool,
    pub active_scroll: bool,
    pub active_interaction: bool,
    pub pointer_moved: bool,
    pub bg_drift_active: bool,
    pub disc_spin_active: bool,
    pub skeleton_shown: bool,
    pub equalizer_shown: bool,
    pub pending_key_seek: bool,
    pub debounce_repaint: Option<Duration>,
    pub is_playing: bool,
    pub is_buffering: bool,
    pub is_crossfading: bool,
    pub is_searching: bool,
    pub artist_loading: bool,
    pub home_recs_loading: bool,
    pub explore_loading: bool,
    pub auto_vibe_loading: bool,
    pub pending_seek: bool,
    pub toast_remaining: Option<Duration>,
}

fn has_background_bookkeeping(input: RepaintScheduleInput) -> bool {
    input.is_playing
        || input.is_buffering
        || input.is_crossfading
        || input.is_searching
        || input.artist_loading
        || input.home_recs_loading
        || input.explore_loading
        || input.auto_vibe_loading
        || input.pending_seek
        || input.pending_key_seek
        || input.toast_remaining.is_some()
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn compute_frame_pace(input: RepaintScheduleInput) -> FramePace {
    if input.window_hidden {
        return if has_background_bookkeeping(input) {
            FramePace::HiddenBookkeeping
        } else {
            FramePace::Idle
        };
    }
    if input.active_interaction || input.has_active_animation || input.active_scroll {
        FramePace::FullRate
    } else if input.pointer_moved {
        FramePace::PointerMove
    } else if input.is_playing || input.bg_drift_active || input.disc_spin_active || input.is_buffering
    {
        FramePace::PlayingIdle
    } else {
        FramePace::Idle
    }
}

pub(crate) fn compute_next_repaint(input: RepaintScheduleInput) -> Option<Duration> {
    if input.window_hidden {
        return has_background_bookkeeping(input).then_some(HIDDEN_BOOKKEEPING_REPAINT);
    }
    if input.has_active_animation
        || input.active_scroll
        || (input.disc_spin_active && input.is_playing)
        || input.bg_drift_active
        || input.is_buffering
    {
        return Some(Duration::ZERO);
    }
    if input.equalizer_shown && input.is_playing {
        return Some(Duration::from_millis(42));
    }
    if input.is_playing {
        return Some(Duration::from_millis(250));
    }
    if input.pending_key_seek {
        Some(Duration::from_millis(40))
    } else if let Some(deb) = input.debounce_repaint {
        Some(deb.max(Duration::from_millis(20)))
    } else if input.skeleton_shown {
        Some(Duration::from_millis(66))
    } else if input.is_crossfading
        || input.is_searching
        || input.artist_loading
        || input.home_recs_loading
        || input.explore_loading
        || input.auto_vibe_loading
        || input.pending_seek
    {
        Some(Duration::from_millis(500))
    } else {
        input
            .toast_remaining
            .map(|rem| rem.min(Duration::from_secs(5)))
    }
}

/// Extracts `https://soundcloud.com/<user_slug>` from a SoundCloud track permalink URL.
fn extract_sc_user_profile_url(permalink_url: &str) -> Option<String> {
    let parsed = reqwest::Url::parse(permalink_url.trim()).ok()?;
    let host = parsed.host_str()?.to_ascii_lowercase();
    if !host.ends_with("soundcloud.com") {
        return None;
    }
    let user_slug = parsed.path_segments()?.find(|s| !s.is_empty())?;
    if matches!(
        user_slug.to_ascii_lowercase().as_str(),
        "discover" | "charts" | "stream" | "search" | "sets" | "stations" | "you" | "upload" | "pages" | "terms-of-use"
    ) {
        return None;
    }
    Some(format!("https://soundcloud.com/{user_slug}"))
}

async fn resolve_artist_and_tracks_paged(
    sc: &ScClient,
    artist_name: &str,
    profile_url: Option<&str>,
    cancel: &CancellationToken,
) -> Result<(ArtistSummary, Option<String>, PagedResult<Track>), ScError> {
    let slug_hint = profile_url
        .and_then(|u| u.rsplit('/').next())
        .map(str::to_ascii_lowercase);

    if let Ok(users) = sc.search_users(artist_name, 6, cancel).await {
        let best = users
            .iter()
            .find(|u| {
                slug_hint
                    .as_deref()
                    .is_some_and(|slug| u.permalink_url.to_ascii_lowercase().ends_with(slug))
            })
            .or_else(|| {
                users
                    .iter()
                    .find(|u| u.username.eq_ignore_ascii_case(artist_name))
            })
            .or_else(|| users.first())
            .cloned();

        if let Some(artist) = best {
            let (profile_res, top_res) = tokio::join!(
                sc.fetch_user_profile(artist.id, cancel),
                sc.fetch_user_top_tracks_paged(artist.id, 30, cancel),
            );
            let (summary, bio) = match profile_res {
                Ok(p) => (p.summary, p.bio),
                Err(_) => (artist, None),
            };
            let top_tracks = top_res?;
            return Ok((summary, bio, top_tracks));
        }
    }

    if let Some(url) = profile_url {
        if let Ok(ResolvedResource::User {
            id,
            username,
            tracks,
        }) = sc.resolve_url(url, cancel).await
        {
            let summary = ArtistSummary {
                id,
                username,
                avatar_url: tracks.first().and_then(|t| t.artwork_url.clone()),
                permalink_url: url.to_string(),
                followers_count: 0,
                track_count: tracks.len() as u64,
            };
            return Ok((
                summary,
                None,
                PagedResult {
                    items: tracks,
                    next_href: None,
                },
            ));
        }
    }

    Err(ScError::ApiStatus(
        404,
        format!("Không tìm thấy nghệ sĩ \"{artist_name}\""),
    ))
}

async fn resolve_artist_and_tracks(
    sc: &ScClient,
    artist_name: &str,
    profile_url: Option<&str>,
    cancel: &CancellationToken,
) -> Result<(ArtistSummary, Vec<Track>), ScError> {
    let (summary, _, page) =
        resolve_artist_and_tracks_paged(sc, artist_name, profile_url, cancel).await?;
    Ok((summary, page.items))
}

/// Returns `true` only when Auto-Vibe is enabled, Repeat is Off, playback is active/loading,
/// and playback is currently on the last track of the queue (including single-track play) or an
/// empty queue — never prematurely appending recommendations while tracks remain ahead in a list.
pub(crate) fn should_trigger_auto_vibe(state: &AudioState) -> bool {
    if !state.auto_radio_enabled || state.repeat_mode != RepeatMode::Off {
        return false;
    }
    let live = state.is_playing || state.is_buffering || state.loading_track.is_some();
    if !live || (state.loading_track.is_none() && state.active_track.is_none()) {
        return false;
    }
    match state.queue_index {
        Some(idx) => idx < state.queue.len() && idx + 1 >= state.queue.len(),
        None => state.queue.is_empty(),
    }
}

/// Collects `[active_track]` plus up to 2 immediately preceding tracks in `queue` for
/// multi-seed Vibe-Affinity scoring when finishing a playlist or Liked track list.
pub(crate) fn collect_auto_vibe_seed_tracks(
    queue: &[Track],
    queue_index: Option<usize>,
    active_track: &Track,
) -> Vec<Track> {
    let mut seeds = vec![active_track.clone()];
    let Some(idx) = queue_index.filter(|&i| i < queue.len()) else {
        return seeds;
    };
    let start = idx.saturating_sub(2);
    for prev in queue[start..idx].iter().rev() {
        if !seeds.iter().any(|s| s.id == prev.id) {
            seeds.push(prev.clone());
        }
    }
    seeds
}

/// Inserts `track` immediately after `queue_index` without restarting the active track.
pub fn build_play_next_queue(
    queue: &[Track],
    queue_index: Option<usize>,
    track: Track,
) -> (Vec<Track>, usize) {
    if queue.is_empty() {
        return (vec![track], 0);
    }

    let Some(mut cur) = queue_index.map(|i| i.min(queue.len() - 1)) else {
        let mut out = Vec::with_capacity(queue.len() + 1);
        out.push(track);
        out.extend(queue.iter().cloned());
        return (out, 0);
    };

    if queue[cur].id == track.id {
        return (queue.to_vec(), cur);
    }

    let mut out = Vec::with_capacity(queue.len() + 1);
    for (idx, item) in queue.iter().enumerate() {
        if item.id == track.id {
            if idx < cur {
                cur = cur.saturating_sub(1);
            }
            continue;
        }
        out.push(item.clone());
    }

    let insert_at = (cur + 1).min(out.len());
    out.insert(insert_at, track);
    (out, cur)
}

/// Consumes in-app transport & search keyboard shortcuts (`Ctrl+K` / `F11` always available;
/// unmodified shortcuts suppressed whenever a `TextEdit` holds keyboard focus or recording is active).
#[cfg(test)]
pub fn consume_shortcut_actions(ctx: &egui::Context) -> Vec<ShortcutAction> {
    consume_shortcut_actions_with_repeat(ctx, false)
        .into_iter()
        .map(|(action, _)| action)
        .collect()
}

#[cfg(test)]
fn consume_shortcut_actions_with_repeat(
    ctx: &egui::Context,
    search_owns_keyboard: bool,
) -> Vec<(ShortcutAction, bool)> {
    consume_shortcut_actions_with_config(
        ctx,
        &bong::config::HotkeyConfig::default(),
        search_owns_keyboard,
        false,
    )
}

fn map_hotkey_action(action: bong::config::HotkeyAction) -> ShortcutAction {
    use bong::config::HotkeyAction as H;
    match action {
        H::JumpToVibe => ShortcutAction::JumpToVibe,
        H::JumpToHome => ShortcutAction::JumpToHome,
        H::NextTab => ShortcutAction::NextTab,
        H::PrevTab => ShortcutAction::PrevTab,
        H::JumpToTab1 => ShortcutAction::JumpToTab1,
        H::JumpToTab2 => ShortcutAction::JumpToTab2,
        H::JumpToTab3 => ShortcutAction::JumpToTab3,
        H::JumpToTab4 => ShortcutAction::JumpToTab4,
        H::FocusSearch => ShortcutAction::FocusSearch,
        H::ToggleFocusView => ShortcutAction::ToggleFocusView,
        H::ToggleFullscreen => ShortcutAction::ToggleFullscreen,
        H::ToggleMiniPlayer => ShortcutAction::ToggleMiniPlayer,
        H::TogglePause => ShortcutAction::TogglePause,
        H::SeekBackward => ShortcutAction::SeekBackward,
        H::SeekForward => ShortcutAction::SeekForward,
        H::PreviousTrack => ShortcutAction::PreviousTrack,
        H::NextTrack => ShortcutAction::NextTrack,
        H::VolumeUp => ShortcutAction::VolumeUp,
        H::VolumeDown => ShortcutAction::VolumeDown,
        H::ToggleMute => ShortcutAction::ToggleMute,
        H::ToggleM3eStudio => ShortcutAction::ToggleM3eStudio,
        H::OpenFullSettings => ShortcutAction::OpenFullSettings,
        H::ToggleQueue => ShortcutAction::ToggleQueue,
    }
}

pub(crate) fn queue_shortcut_held(ctx: &egui::Context, hotkeys: &bong::config::HotkeyConfig) -> bool {
    if ctx.wants_keyboard_input() {
        return false;
    }
    let binding = hotkeys.binding_for(bong::config::HotkeyAction::ToggleQueue);
    crate::ui::hotkeys::parse_egui_key(&binding.key).is_some_and(|key| {
        ctx.input(|i| {
            i.focused
                && i.key_down(key)
                && (i.modifiers.ctrl || i.modifiers.command) == binding.ctrl
                && i.modifiers.shift == binding.shift
                && i.modifiers.alt == binding.alt
        })
    })
}

fn consume_shortcut_actions_with_config(
    ctx: &egui::Context,
    hotkeys: &bong::config::HotkeyConfig,
    search_owns_keyboard: bool,
    recording: bool,
) -> Vec<(ShortcutAction, bool)> {
    if recording {
        return Vec::new();
    }
    let mut actions = Vec::new();
    ctx.input_mut(|i| {
        if i.consume_key(egui::Modifiers::CTRL, egui::Key::Equals)
            || i.consume_key(egui::Modifiers::CTRL, egui::Key::Plus)
        {
            actions.push((ShortcutAction::ZoomIn, false));
        }
        if i.consume_key(egui::Modifiers::CTRL, egui::Key::Minus) {
            actions.push((ShortcutAction::ZoomOut, false));
        }
        if i.consume_key(egui::Modifiers::CTRL, egui::Key::Num0) {
            actions.push((ShortcutAction::ZoomReset, false));
        }
    });
    for (hk, repeat) in
        crate::ui::hotkeys::consume_hotkey_actions(ctx, hotkeys, search_owns_keyboard, recording)
    {
        actions.push((map_hotkey_action(hk), repeat));
    }
    actions
}

/// Shared playback event dispatcher used by both Windows SMTC media keys and Taskbar ThumbBar.
pub fn dispatch_media_control_event(
    engine: &AudioEngine,
    ctx: &egui::Context,
    event: MediaControlEvent,
) {
    match event {
        MediaControlEvent::Play => engine.set_paused(false),
        MediaControlEvent::Pause => engine.set_paused(true),
        MediaControlEvent::Toggle => engine.toggle_pause(),
        MediaControlEvent::Next => engine.next(),
        MediaControlEvent::Previous => engine.prev(),
        MediaControlEvent::Stop => engine.set_paused(true),
        MediaControlEvent::Seek(SeekDirection::Forward) => {
            let snap = engine.snapshot();
            if snap.active_track.is_some() {
                let next_ms = snap.position_ms.saturating_add(SHORTCUT_SEEK_STEP_MS);
                let target = if snap.duration_ms > 0 {
                    next_ms.min(snap.duration_ms)
                } else {
                    next_ms
                };
                engine.seek(target);
            }
        }
        MediaControlEvent::Seek(SeekDirection::Backward) => {
            let snap = engine.snapshot();
            if snap.active_track.is_some() {
                engine.seek(snap.position_ms.saturating_sub(SHORTCUT_SEEK_STEP_MS));
            }
        }
        MediaControlEvent::SeekBy(dir, dur) => {
            let snap = engine.snapshot();
            if snap.active_track.is_some() {
                let delta = dur.as_millis() as u64;
                let target = match dir {
                    SeekDirection::Forward => {
                        let next_ms = snap.position_ms.saturating_add(delta);
                        if snap.duration_ms > 0 {
                            next_ms.min(snap.duration_ms)
                        } else {
                            next_ms
                        }
                    }
                    SeekDirection::Backward => snap.position_ms.saturating_sub(delta),
                };
                engine.seek(target);
            }
        }
        MediaControlEvent::SetPosition(pos) => {
            engine.seek(pos.0.as_millis() as u64);
        }
        _ => {}
    }
    ctx.request_repaint();
}

/// Wires Windows System Media Transport Controls (SMTC) using the `winit` Win32 `HWND` so
/// hardware keyboard/headset media keys work globally even when unfocused or minimized.
pub fn init_media_controls(
    window: &winit::window::Window,
    engine: AudioEngine,
    ctx: egui::Context,
) -> Option<MediaControls> {
    let hwnd = match window.window_handle() {
        Ok(handle) => match handle.as_raw() {
            RawWindowHandle::Win32(win32) => Some(win32.hwnd.get() as *mut core::ffi::c_void),
            _ => None,
        },
        Err(err) => {
            tracing::warn!("Could not obtain window handle for SMTC: {err}");
            None
        }
    };

    #[cfg(target_os = "windows")]
    if hwnd.is_none() {
        tracing::warn!("Skipping Windows SMTC initialization: Win32 HWND unavailable");
        return None;
    }

    let mut controls = match MediaControls::new(PlatformConfig {
        dbus_name: "bong",
        display_name: "Bông",
        hwnd,
    }) {
        Ok(c) => c,
        Err(err) => {
            tracing::warn!("Failed to initialize Windows SMTC media controls: {err:?}");
            return None;
        }
    };

    if let Err(err) = controls.attach(move |event| {
        dispatch_media_control_event(&engine, &ctx, event);
    }) {
        tracing::warn!("Failed to attach Windows SMTC media key callback: {err:?}");
        return None;
    }

    tracing::info!("Initialized Windows SMTC global media key controls");
    Some(controls)
}

#[cfg(test)]
mod tests {
    #[test]
    fn related_target_prefetches_dedups_and_hits_cache() {
        use super::related_fetch_target as t;
        // Tab closed: prefetch for playing track only, never for a loading one.
        assert_eq!(t(false, Some(1), Some(2), |_| false, None), Some(1));
        assert_eq!(t(false, None, Some(2), |_| false, None), None);
        // Tab open: loading track is fair game when nothing is active.
        assert_eq!(t(true, None, Some(2), |_| false, None), Some(2));
        // Cache hit and in-flight dedup.
        assert_eq!(t(true, Some(1), None, |id| id == 1, None), None);
        assert_eq!(t(false, Some(1), None, |_| false, Some(1)), None);
    }

    use super::*;
    use crate::ui::classic::player_bar::{PLAYER_BAR_HEIGHT, render_player_bar, step_top_edge_seek_bar};
    use crate::ui::classic::queue::render_queue_drawer;
    use crate::ui::classic::theme::BongTheme;
    use crate::ui::classic::widgets::shelf_scroll_offset_and_id;
    use crate::ui::fonts::{UiFontFamily, build_font_definitions, configure_vietnamese_fonts};
    use crate::ui::state::{MascotSlots, SeekLatchState};

    fn sample_track(id: u64, title: &str) -> Track {
        Track {
            id,
            title: title.into(),
            artist: "Bông".into(),
            duration_ms: 180_000,
            artwork_url: None,
            waveform_url: None,
            permalink_url: format!("https://soundcloud.com/bong/{id}"),
            transcodings: Vec::new(),
        }
    }

    fn app_for_toast_test() -> BongApp {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("tokio rt");
        let db = Db::open_in_memory().expect("in-memory db");
        let sc = ScClient::new(db.clone()).expect("sc client");
        let engine = AudioEngine::new(sc.clone(), db.clone(), rt.handle().clone());
        BongApp::new(rt, db, sc, engine, None, "Test GPU".into())
    }

    fn settled_egui_context() -> egui::Context {
        let ctx = egui::Context::default();
        for _ in 0..4 {
            let _ = ctx.run(egui::RawInput::default(), |_| {});
        }
        ctx
    }

    #[test]
    fn queue_remove_action_shows_localized_undo_and_requests_repaint() {
        let mut app = app_for_toast_test();
        let first = sample_track(1, "First");
        let removed = sample_track(2, "Second");
        app.engine.enqueue(first.clone());

        for (lang, expected) in [
            (bong::config::AppLanguage::En, "Removed from queue: \"Second\""),
            (bong::config::AppLanguage::Vi, "Đã xóa khỏi hàng đợi: \"Second\""),
        ] {
            app.shell.classic_mut().appearance.language = lang;
            app.engine.enqueue(removed.clone());
            let state = app.engine.snapshot();
            let ctx = settled_egui_context();
            let out = ctx.run(egui::RawInput::default(), |ctx| {
                app.apply_views_actions(ctx, &state, ViewsActions {
                    remove_queue_index: Some(1),
                    ..Default::default()
                });
            });

            assert_eq!(app.engine.snapshot().queue.as_ref(), std::slice::from_ref(&first));
            let toast = &app.shell.classic().toast;
            assert_eq!(toast.message.as_deref(), Some(expected));
            assert_eq!(toast.undo, Some(ToastUndoAction::RestoreQueueTrack {
                index: 1,
                track: removed.clone(),
            }));
            assert_eq!(out.viewport_output[&egui::ViewportId::ROOT].repaint_delay, Duration::ZERO);
        }
    }

    #[test]
    fn toast_shown_after_render_wakes_an_idle_frame_before_expiration() {
        let mut app = app_for_toast_test();
        let ctx = settled_egui_context();
        let idle = ctx.run(egui::RawInput::default(), |_| {});
        assert_eq!(idle.viewport_output[&egui::ViewportId::ROOT].repaint_delay, Duration::MAX);

        let out = ctx.run(egui::RawInput::default(), |ctx| {
            assert!(!app.shell.classic().toast.is_visible(Instant::now()));
            app.show_toast(ctx, "Test toast", None);
            let toast_remaining = app.shell.classic().toast.remaining(Instant::now());
            let expiration_repaint = compute_next_repaint(RepaintScheduleInput {
                toast_remaining,
                ..Default::default()
            }).expect("toast expiration repaint");
            assert!(expiration_repaint > Duration::ZERO);
            ctx.request_repaint_after(expiration_repaint);
        });
        assert!(app.shell.classic().toast.is_visible(Instant::now()));
        assert_eq!(out.viewport_output[&egui::ViewportId::ROOT].repaint_delay, Duration::ZERO);
    }

    #[test]
    fn loads_bundled_5_weight_fonts_for_inter_and_segoe_ui() {
        for family in [UiFontFamily::Inter, UiFontFamily::SegoeUi] {
            let fonts = build_font_definitions(family, false);
            let bundled: Vec<_> = fonts
                .font_data
                .iter()
                .filter(|(k, _)| !k.starts_with("sys_") && !k.starts_with("segoe_"))
                .collect();
            assert_eq!(bundled.len(), 7);
            assert!(!fonts.font_data.contains_key("Ubuntu-Light"));
            assert!(
                fonts
                    .font_data
                    .values()
                    .all(|data| matches!(data.font, std::borrow::Cow::Borrowed(_))),
                "All fonts (bundled + Win32 mapped) must use zero-copy Cow::Borrowed data"
            );
            for key in ["light", "regular", "medium", "semibold", "bold", "extrabold", "icons"] {
                assert!(
                    fonts
                        .families
                        .contains_key(&egui::FontFamily::Name(key.into())),
                    "missing weight/icon family {key}"
                );
            }
            let prop = fonts
                .families
                .get(&egui::FontFamily::Proportional)
                .expect("proportional family");
            assert!(prop.iter().any(|k| k == "inter_regular"));
            let mono = fonts
                .families
                .get(&egui::FontFamily::Monospace)
                .expect("monospace family");
            assert!(mono.contains(&"inter_regular".to_string()));
        }
    }

    #[test]
    fn paused_idle_with_active_voices_sleeps_at_zero_hz() {
        let idle = RepaintScheduleInput::default();
        assert_eq!(compute_frame_pace(idle), FramePace::Idle);
        assert_eq!(compute_next_repaint(idle), None);

        // Hidden while playing: 1 FPS (1000 ms) bookkeeping only; hidden while paused: 0 FPS.
        let hidden_playing = RepaintScheduleInput {
            window_hidden: true,
            is_playing: true,
            bg_drift_active: true,
            pointer_moved: true,
            ..Default::default()
        };
        assert_eq!(compute_frame_pace(hidden_playing), FramePace::HiddenBookkeeping);
        assert_eq!(
            compute_frame_pace(hidden_playing).cadence(),
            Some(Duration::from_millis(1_000))
        );
        assert_eq!(
            compute_next_repaint(hidden_playing),
            Some(Duration::from_millis(1_000))
        );
        let hidden_paused = RepaintScheduleInput {
            window_hidden: true,
            ..Default::default()
        };
        assert_eq!(compute_frame_pace(hidden_paused), FramePace::Idle);
        assert_eq!(compute_next_repaint(hidden_paused), None);

        // Playing idle: FramePacer owns disc cadence, while the non-disc equalizer/wave runs at
        // 42ms (~24 FPS), and plain seekbar-only playing at 250ms (4 FPS).
        let playing_disc = RepaintScheduleInput {
            is_playing: true,
            disc_spin_active: true,
            ..Default::default()
        };
        assert_eq!(compute_frame_pace(playing_disc), FramePace::PlayingIdle);
        assert_eq!(compute_next_repaint(playing_disc), Some(Duration::ZERO));

        let playing_wave = RepaintScheduleInput {
            is_playing: true,
            equalizer_shown: true,
            ..Default::default()
        };
        assert_eq!(compute_next_repaint(playing_wave), Some(Duration::from_millis(42)));

        let playing = RepaintScheduleInput {
            is_playing: true,
            ..Default::default()
        };
        assert_eq!(compute_frame_pace(playing), FramePace::PlayingIdle);
        assert_eq!(compute_next_repaint(playing), Some(Duration::from_millis(250)));

        let paused_eq = RepaintScheduleInput {
            is_playing: false,
            equalizer_shown: true,
            ..Default::default()
        };
        assert_eq!(compute_frame_pace(paused_eq), FramePace::Idle);
        assert_eq!(compute_next_repaint(paused_eq), None);

        let drift = RepaintScheduleInput {
            bg_drift_active: true,
            is_playing: true,
            ..Default::default()
        };
        assert_eq!(compute_frame_pace(drift), FramePace::PlayingIdle);
        assert_eq!(compute_next_repaint(drift), Some(Duration::ZERO));

        let buffering = RepaintScheduleInput {
            is_buffering: true,
            ..Default::default()
        };
        assert_eq!(compute_next_repaint(buffering), Some(Duration::ZERO));

        // Pointer movement without active scroll/click/drag/key/resize: capped to 60 FPS (16 ms).
        let pointer_only = RepaintScheduleInput {
            is_playing: true,
            pointer_moved: true,
            ..Default::default()
        };
        assert_eq!(compute_frame_pace(pointer_only), FramePace::PointerMove);
        assert_eq!(
            compute_frame_pace(pointer_only).cadence(),
            Some(Duration::from_millis(16))
        );

        // Active interaction leaves the cadence to the display pacer.
        let active_click = RepaintScheduleInput {
            is_playing: true,
            pointer_moved: true,
            active_interaction: true,
            ..Default::default()
        };
        assert_eq!(compute_frame_pace(active_click), FramePace::FullRate);
        assert_eq!(compute_frame_pace(active_click).cadence(), Some(Duration::ZERO));

        let active_scroll = RepaintScheduleInput {
            active_scroll: true,
            ..Default::default()
        };
        assert_eq!(compute_frame_pace(active_scroll), FramePace::FullRate);
        assert_eq!(compute_next_repaint(active_scroll), Some(Duration::ZERO));

        let panel_transition = RepaintScheduleInput {
            has_active_animation: true,
            ..Default::default()
        };
        assert_eq!(compute_frame_pace(panel_transition), FramePace::FullRate);
        assert_eq!(compute_next_repaint(panel_transition), Some(Duration::ZERO));
    }

    #[test]
    fn ctrl_k_blocks_space_before_the_search_edit_takes_focus() {
        let ctx = egui::Context::default();
        let key = |key, modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        let mut focus_requested = false;
        let _ = ctx.run(
            egui::RawInput {
                events: vec![
                    key(egui::Key::K, egui::Modifiers::CTRL),
                    key(egui::Key::Space, egui::Modifiers::NONE),
                ],
                ..Default::default()
            },
            |ctx| {
                let actions = consume_shortcut_actions_with_repeat(ctx, false);
                assert_eq!(actions, [(ShortcutAction::FocusSearch, false)]);
                focus_requested = true;
            },
        );
        let _ = ctx.run(
            egui::RawInput {
                events: vec![key(egui::Key::Space, egui::Modifiers::NONE)],
                ..Default::default()
            },
            |ctx| {
                assert!(!ctx.wants_keyboard_input());
                assert!(consume_shortcut_actions_with_repeat(ctx, focus_requested).is_empty());
                assert!(ctx.input(|i| i.key_pressed(egui::Key::Space)));
            },
        );
    }

    #[test]
    fn studio_and_settings_shortcuts_respect_keyboard_focus_and_ignore_auto_repeat() {
        let ctx = egui::Context::default();
        for (key, modifiers, action) in [
            (egui::Key::E, egui::Modifiers::NONE, ShortcutAction::ToggleM3eStudio),
            (egui::Key::Backtick, egui::Modifiers::CTRL, ShortcutAction::OpenFullSettings),
            (egui::Key::V, egui::Modifiers::NONE, ShortcutAction::JumpToVibe),
        ] {
            for (repeat, search_owns_keyboard, text_focus) in [
                (false, false, false),
                (true, false, false),
                (false, true, false),
                (false, false, true),
            ] {
                let raw = egui::RawInput {
                    events: vec![egui::Event::Key {
                        key, physical_key: None, pressed: true, repeat,
                        modifiers,
                    }],
                    ..Default::default()
                };
                let _ = ctx.run(raw, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        if text_focus {
                            ui.text_edit_singleline(&mut String::new()).request_focus();
                        } else {
                            ctx.memory_mut(|memory| {
                                if let Some(id) = memory.focused() {
                                    memory.surrender_focus(id);
                                }
                            });
                        }
                        let actions = consume_shortcut_actions_with_repeat(ctx, search_owns_keyboard);
                        if search_owns_keyboard || text_focus {
                            assert!(actions.is_empty());
                            assert!(ctx.input(|input| input.key_pressed(key)));
                        } else {
                            assert_eq!(actions, [(action, repeat)]);
                        }
                    });
                });
            }
        }
    }

    #[test]
    fn keyboard_shortcuts_fire_only_when_text_edit_unfocused() {
        let ctx = egui::Context::default();

        let raw = egui::RawInput {
            events: vec![
                egui::Event::Key {
                    key: egui::Key::Space,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::Key {
                    key: egui::Key::ArrowRight,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::Key {
                    key: egui::Key::ArrowLeft,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::CTRL,
                },
                egui::Event::Key {
                    key: egui::Key::ArrowUp,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::Key {
                    key: egui::Key::M,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::CTRL,
                },
            ],
            ..Default::default()
        };
        let mut captured = Vec::new();
        let _ = ctx.run(raw, |ctx| {
            captured = consume_shortcut_actions(ctx);
        });
        assert_eq!(
            captured,
            vec![
                ShortcutAction::ToggleMiniPlayer,
                ShortcutAction::PreviousTrack,
                ShortcutAction::TogglePause,
                ShortcutAction::SeekForward,
                ShortcutAction::VolumeUp,
            ]
        );

        let mut search_text = String::new();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let resp = ui.text_edit_singleline(&mut search_text);
                resp.request_focus();
            });
        });

        let focused_raw = egui::RawInput {
            events: vec![
                egui::Event::Key {
                    key: egui::Key::Space,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::Key {
                    key: egui::Key::M,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::CTRL,
                },
            ],
            ..Default::default()
        };
        let mut captured_while_focused = Vec::new();
        let _ = ctx.run(focused_raw, |ctx| {
            captured_while_focused = consume_shortcut_actions(ctx);
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.text_edit_singleline(&mut search_text);
            });
        });
        assert!(
            captured_while_focused.is_empty(),
            "Space/Arrow shortcuts must stay suppressed while search TextEdit has focus"
        );

        // Unfocused M / Q / F dispatch ToggleMute, ToggleQueue, ToggleFocusView,
        // and stay suppressed when a TextEdit has focus.
        let mqf_ctx = egui::Context::default();
        let mqf_raw = egui::RawInput {
            events: vec![
                egui::Event::Key {
                    key: egui::Key::M,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::Key {
                    key: egui::Key::Q,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::Key {
                    key: egui::Key::F,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            ..Default::default()
        };
        let mut mqf_unfocused = Vec::new();
        let _ = mqf_ctx.run(mqf_raw.clone(), |ctx| {
            mqf_unfocused = consume_shortcut_actions(ctx);
        });
        assert_eq!(
            mqf_unfocused,
            vec![
                ShortcutAction::ToggleFocusView,
                ShortcutAction::ToggleMute,
                ShortcutAction::ToggleQueue,
            ]
        );

        let _ = mqf_ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.text_edit_singleline(&mut search_text).request_focus();
            });
        });
        let mut mqf_focused = Vec::new();
        let _ = mqf_ctx.run(mqf_raw, |ctx| {
            mqf_focused = consume_shortcut_actions(ctx);
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.text_edit_singleline(&mut search_text);
            });
        });
        assert!(mqf_focused.is_empty());
    }

    #[test]
    fn seek_slider_click_and_drag_latch_prevents_jump_back_until_confirmed_or_timeout() {
        let ctx = egui::Context::default();
        crate::ui::fonts::install_fonts(&ctx, Default::default(), false);
        let theme = BongTheme::from_preset(ThemePreset::BongWarm);
        let dummy_track = sample_track(42, "Seek Latch Test");

        let mut state = AudioState {
            is_playing: true,
            is_buffering: false,
            is_crossfading: false,
            next_ready: true,
            position_ms: 10_000,
            duration_ms: 100_000,
            active_track: Some(dummy_track),
            loading_track: None,
            queue: Vec::new().into(),
            queue_index: Some(0),
            crossfade_ms: 3_500,
            crossfade_style: bong::audio::CrossfadeStyle::Smooth,
            repeat_mode: bong::audio::RepeatMode::Off,
            shuffle_enabled: false,
            volume: 1.0,
            auto_radio_enabled: true,
            instant_pause: false,
            generation_id: 1,
            confirmed_generation_id: 1,
            active_voices: 1,
            active_stream_preset: None,
            last_error: None,
        };

        let mut latch = SeekLatchState::default();
        let t0 = Instant::now();

        let bar_rect = egui::Rect::from_min_size(egui::pos2(0.0, 500.0), egui::vec2(800.0, 72.0));
        let mut slider_rect = egui::Rect::NOTHING;
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let (disp, commit, _preview, rect) =
                    step_top_edge_seek_bar(ui, bar_rect, true, &state, &mut latch, &theme, t0);
                assert_eq!(disp, 10_000);
                assert_eq!(commit, None);
                slider_rect = rect;
            });
        });

        let click_pos = egui::pos2(
            slider_rect.left() + slider_rect.width() * 0.75,
            slider_rect.center().y,
        );

        let press_input = egui::RawInput {
            events: vec![
                egui::Event::PointerMoved(click_pos),
                egui::Event::PointerButton {
                    pos: click_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            ..Default::default()
        };
        let mut pressed_disp = 0;
        let mut pressed_commit = None;
        let mut pressed_preview = None;
        let _ = ctx.run(press_input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                (pressed_disp, pressed_commit, pressed_preview, _) = step_top_edge_seek_bar(
                    ui,
                    bar_rect,
                    true,
                    &state,
                    &mut latch,
                    &theme,
                    t0 + Duration::from_millis(16),
                );
            });
        });
        assert!(
            pressed_disp > 60_000,
            "seek bar must jump to clicked point on press, got {pressed_disp}"
        );
        assert_eq!(pressed_commit, None, "must not spam seek while pointer held");
        assert_eq!(pressed_preview, Some(pressed_disp));
        assert_eq!(latch.seek_drag_ms, Some(pressed_disp));

        let release_input = egui::RawInput {
            events: vec![egui::Event::PointerButton {
                pos: click_pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        };
        let mut release_disp = 0;
        let mut release_commit = None;
        let _ = ctx.run(release_input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                (release_disp, release_commit, _, _) = step_top_edge_seek_bar(
                    ui,
                    bar_rect,
                    true,
                    &state,
                    &mut latch,
                    &theme,
                    t0 + Duration::from_millis(32),
                );
            });
        });
        let target_ms =
            release_commit.expect("stationary click must trigger seek immediately on release");
        assert!(target_ms > 60_000);
        assert_eq!(release_disp, target_ms);
        assert_eq!(latch.pending_seek.map(|(ms, _)| ms), Some(target_ms));
        assert_eq!(latch.pending_seek_gen, 2);

        state.generation_id = 2;
        state.confirmed_generation_id = 1;
        state.is_buffering = true;
        state.position_ms = 10_300;
        for f in 0..4u64 {
            let mut disp = 0;
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    (disp, _, _, _) = step_top_edge_seek_bar(
                        ui,
                        bar_rect,
                        true,
                        &state,
                        &mut latch,
                        &theme,
                        t0 + Duration::from_millis(100 + f * 100),
                    );
                });
            });
            assert_eq!(disp, target_ms);
            assert!(latch.pending_seek.is_some());
        }

        state.confirmed_generation_id = 2;
        state.is_buffering = false;
        state.position_ms = target_ms + 90;
        let mut confirmed_disp = 0;
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                (confirmed_disp, _, _, _) = step_top_edge_seek_bar(
                    ui,
                    bar_rect,
                    true,
                    &state,
                    &mut latch,
                    &theme,
                    t0 + Duration::from_millis(550),
                );
            });
        });
        assert!(latch.pending_seek.is_none());
        assert_eq!(confirmed_disp, target_ms + 90);

        latch.pending_seek = Some((80_000, t0));
        latch.pending_seek_gen = 99;
        state.position_ms = 25_000;
        let mut timeout_disp = 0;
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                (timeout_disp, _, _, _) = step_top_edge_seek_bar(
                    ui,
                    bar_rect,
                    true,
                    &state,
                    &mut latch,
                    &theme,
                    t0 + Duration::from_millis(1505),
                );
            });
        });
        assert!(latch.pending_seek.is_none());
        assert_eq!(timeout_disp, 25_000);
    }

    #[test]
    fn build_play_next_queue_inserts_after_current_and_dedups_safely() {
        let q = vec![
            sample_track(1, "A"),
            sample_track(2, "B"),
            sample_track(3, "C"),
        ];
        let (updated, cur) = build_play_next_queue(&q, Some(0), sample_track(3, "C"));
        assert_eq!(cur, 0);
        assert_eq!(
            updated.iter().map(|t| t.id).collect::<Vec<_>>(),
            vec![1, 3, 2]
        );

        let (updated2, cur2) = build_play_next_queue(&q, Some(2), sample_track(1, "A"));
        assert_eq!(cur2, 1);
        assert_eq!(
            updated2.iter().map(|t| t.id).collect::<Vec<_>>(),
            vec![2, 3, 1]
        );
    }

    #[test]
    fn player_bar_and_queue_drawer_render_cleanly_at_860x560() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let mut artwork = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let theme = BongTheme::from_preset(ThemePreset::BongWarm);
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        theme.apply(&ctx);
        let state = AudioState {
            is_playing: false,
            is_buffering: false,
            is_crossfading: false,
            next_ready: false,
            position_ms: 0,
            duration_ms: 180_000,
            active_track: Some(sample_track(10, "Track One")),
            loading_track: None,
            queue: vec![sample_track(11, "Queued Track")].into(),
            queue_index: Some(0),
            crossfade_ms: 3_500,
            crossfade_style: bong::audio::CrossfadeStyle::Smooth,
            repeat_mode: bong::audio::RepeatMode::Off,
            shuffle_enabled: false,
            volume: 0.8,
            auto_radio_enabled: true,
            instant_pause: false,
            generation_id: 1,
            confirmed_generation_id: 1,
            active_voices: 0,
            active_stream_preset: None,
            last_error: None,
        };
        let liked = HashSet::new();
        let mut latch = SeekLatchState::default();
        let mut slots = MascotSlots::default();
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(860.0, 560.0),
            )),
            ..Default::default()
        };
        let _ = ctx.run(raw, |ctx| {
            let p_actions = egui::TopBottomPanel::bottom("test_player_bar")
                .exact_height(PLAYER_BAR_HEIGHT)
                .frame(egui::Frame::NONE)
                .show(ctx, |ui| {
                    render_player_bar(
                        ui,
                        &theme,
                        &state,
                        &liked,
                        &mut artwork,
                        true,
                        false,
                        200.0,
                        &mut slots,
                        &mut latch,
                    )
                })
                .inner;
            assert!(!p_actions.toggle_queue_drawer);
            let mut test_win = WindowActions::default();
            let mut drawer_w = 340.0;
            let (q_actions, _, _, _) = render_queue_drawer(
                ctx,
                &theme,
                &state,
                &liked,
                &mut artwork,
                true,
                PLAYER_BAR_HEIGHT,
                &mut drawer_w,
                &mut test_win,
            );
            assert!(!q_actions.clear_queue);
        });
        assert!(slots.above_player_rect.is_some());
    }

    #[test]
    fn idle_paused_frame_requests_zero_repaints() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("tokio rt");
        let db = Db::open_in_memory().expect("in-memory db");
        let sc = ScClient::new(db.clone()).expect("sc client");
        let engine = AudioEngine::new(sc.clone(), db.clone(), rt.handle().clone());
        let mut app = BongApp::new(rt, db, sc, engine, None, "Test GPU".into());
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        app.shell.classic().theme.apply(&ctx);

        let mut next_repaint = Some(Duration::from_secs(1));
        let mut out = egui::FullOutput::default();
        for f in 0..8 {
            out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1000.0, 680.0),
                    )),
                    time: Some(f as f64 * 0.5),
                    ..Default::default()
                },
                |ctx| {
                    let (_, rep) = app.update(ctx, false);
                    next_repaint = rep;
                },
            );
        }

        assert_eq!(next_repaint, None, "idle paused frame must return None repaint delay");
        assert_eq!(
            out.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
            Duration::MAX,
            "idle egui context must stay at 0 Hz (Duration::MAX)"
        );
    }

    #[test]
    fn per_tab_scroll_isolation_resets_home_vertical_and_shelf_scroll_on_tab_switch() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("tokio rt");
        let db = Db::open_in_memory().expect("in-memory db");
        let sc = ScClient::new(db.clone()).expect("sc client");
        let engine = AudioEngine::new(sc.clone(), db.clone(), rt.handle().clone());
        let mut app = BongApp::new(rt, db, sc, engine, None, "Test GPU".into());
        app.home_feed.quick_picks = (1..=30)
            .map(|id| sample_track(id, &format!("Rec Track {id}")))
            .collect();
        app.history = (1..=8)
            .map(|id| PlayHistoryEntry {
                id: id as i64,
                track_id: id,
                title: format!("Hist Track {id}"),
                artist: "Artist".into(),
                duration_ms: 180_000,
                artwork_url: None,
                waveform_url: None,
                permalink_url: format!("https://soundcloud.com/bong/{id}"),
                played_at: 1_700_000_000 + id as i64,
                transcodings: Vec::new(),
            })
            .collect();

        // Distinct scroll salts across all 7 destinations.
        let all_salts: HashSet<&str> = [
            NavDestination::Home,
            NavDestination::Explore,
            NavDestination::Feed,
            NavDestination::Search,
            NavDestination::Library,
            NavDestination::Settings,
            NavDestination::Artist,
        ]
        .iter()
        .map(|d| d.scroll_id_salt())
        .collect();
        assert_eq!(all_salts.len(), 7);

        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        app.shell.classic().theme.apply(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 560.0));

        // Frame 1: render Home and locate the real scoped vertical ScrollArea id.
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.0),
                ..Default::default()
            },
            |ctx| {
                let _ = app.update(ctx, false);
            },
        );
        let home_scroll_id = app
            .shell
            .classic()
            .last_vertical_scroll_id
            .expect("Home vertical scroll id must be recorded");

        // Scroll Home down vertically inside CentralPanel.
        let center_pos = egui::pos2(600.0, 400.0);
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.2),
                events: vec![
                    egui::Event::PointerMoved(center_pos),
                    egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: egui::vec2(0.0, -320.0),
                        modifiers: Default::default(),
                    },
                ],
                ..Default::default()
            },
            |ctx| {
                let _ = app.update(ctx, false);
            },
        );
        let scrolled_y = egui::scroll_area::State::load(&ctx, home_scroll_id)
            .map(|s| s.offset.y)
            .unwrap_or(0.0);
        assert!(
            scrolled_y > 50.0,
            "Home vertical scroll offset must actually be > 50px before testing reset, got {scrolled_y}"
        );

        // Also seed a non-zero horizontal scroll offset on the real scoped `home_recent_shelf` child ScrollArea ID.
        let (_, shelf_scroll_id_opt) = shelf_scroll_offset_and_id(&ctx, "home_recent_shelf");
        let shelf_id = shelf_scroll_id_opt.expect("home_recent_shelf child ScrollArea id must be recorded");
        if let Some(mut st) = egui::scroll_area::State::load(&ctx, shelf_id) {
            st.offset.x = 240.0;
            st.store(&ctx, shelf_id);
        }

        // Switch away to Settings, then back to Home -> must reset vertical + shelf scroll to 0.0!
        app.shell.classic_mut().nav = NavDestination::Settings;
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.4),
                ..Default::default()
            },
            |ctx| {
                let _ = app.update(ctx, false);
            },
        );
        app.shell.classic_mut().nav = NavDestination::Home;
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.6),
                ..Default::default()
            },
            |ctx| {
                let _ = app.update(ctx, false);
            },
        );
        let saved_offset = egui::scroll_area::State::load(&ctx, home_scroll_id)
            .map(|s| s.offset.y)
            .unwrap_or(0.0);
        assert!(
            saved_offset.abs() <= 0.5,
            "returning to Trang chủ must reset real vertical scroll offset to 0.0, got {saved_offset}"
        );
        let shelf_offset_x = egui::scroll_area::State::load(&ctx, shelf_id)
            .map(|s| s.offset.x)
            .unwrap_or(0.0);
        assert!(
            shelf_offset_x.abs() <= 0.5,
            "returning to Trang chủ must reset home_recent_shelf horizontal offset to 0.0, got {shelf_offset_x}"
        );
        let (meta_offset_x, _) = shelf_scroll_offset_and_id(&ctx, "home_recent_shelf");
        assert!(
            meta_offset_x.abs() <= 0.5,
            "home_recent_shelf meta offset must reset to 0.0, got {meta_offset_x}"
        );
    }

    #[test]
    fn switching_tracks_with_now_playing_closed_keeps_search_header_visible() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("tokio rt");
        let db = Db::open_in_memory().expect("in-memory db");
        let sc = ScClient::new(db.clone()).expect("sc client");
        let engine = AudioEngine::new(sc.clone(), db.clone(), rt.handle().clone());
        let mut app = BongApp::new(rt, db, sc, engine, None, "Test GPU".into());
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        app.shell.classic().theme.apply(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 680.0));

        let t1 = sample_track(101, "First Song");
        let t2 = sample_track(202, "Second Song");
        app.engine.play_track_now(t1);
        for f in 0..3 {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(f as f64 * 0.1),
                    ..Default::default()
                },
                |ctx| {
                    let _ = app.update(ctx, false);
                },
            );
            assert!(
                app.shell.classic().last_search_header_visible,
                "search header must remain visible during initial track load (frame {f})"
            );
        }

        // Switch tracks while Now Playing stays closed; step past the 0.55s accent crossfade settle frame.
        app.engine.play_track_now(t2);
        for f in 0..16 {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(0.5 + f as f64 * 0.06),
                    ..Default::default()
                },
                |ctx| {
                    let _ = app.update(ctx, false);
                },
            );
            assert!(
                !app.shell.classic().now_playing_open,
                "Now Playing must remain closed on track switch"
            );
            assert!(
                app.shell.classic().last_search_header_visible,
                "Bug 1 regression: search header disappeared during track switch / settle frame {f}"
            );
        }
    }

    #[test]
    fn linux_rice_theme_renders_all_panels_above_backdrop_and_stays_zero_hz_idle() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("tokio rt");
        let db = Db::open_in_memory().expect("in-memory db");
        let sc = ScClient::new(db.clone()).expect("sc client");
        let engine = AudioEngine::new(sc.clone(), db.clone(), rt.handle().clone());
        let mut app = BongApp::new(rt, db, sc, engine, None, "Test GPU".into());
        app.shell.classic_mut().nav = NavDestination::Settings;

        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        app.apply_theme_preset(&ctx, ThemePreset::LinuxRice);

        let mut next_repaint = Some(Duration::from_secs(1));
        let mut out = egui::FullOutput::default();
        for f in 0..8 {
            out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1160.0, 740.0),
                    )),
                    time: Some(f as f64 * 0.5),
                    ..Default::default()
                },
                |ctx| {
                    let (_, rep) = app.update(ctx, false);
                    next_repaint = rep;
                },
            );
        }

        assert_eq!(app.shell.classic().theme.preset, ThemePreset::LinuxRice);
        let tex_id = app
            .wallpaper_backdrop
            .texture_id()
            .expect("LinuxRice backdrop texture must be loaded");
        let backdrop_idx = out
            .shapes
            .iter()
            .position(|cs| matches!(&cs.shape, egui::Shape::Mesh(m) if m.texture_id == tex_id))
            .expect("LinuxRice backdrop mesh must be emitted");
        assert_eq!(
            backdrop_idx, 0,
            "LinuxRice backdrop must be shape 0 on Order::Background underneath TopBar/NavRail/CentralPanel"
        );
        assert!(
            out.shapes.len() > 30,
            "full Settings UI must render on top of LinuxRice backdrop without occlusion"
        );
        assert_eq!(next_repaint, None);
        assert_eq!(
            out.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
            Duration::MAX
        );

        // Switching back to BongWarm from Settings drops the backdrop texture cleanly.
        app.apply_theme_preset(&ctx, ThemePreset::BongWarm);
        assert_eq!(app.shell.classic().theme.preset, ThemePreset::BongWarm);
        assert!(!app.wallpaper_backdrop.has_texture());
    }

    #[test]
    fn clear_queue_with_auto_vibe_triggers_refill_and_advances_to_next_track() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("tokio rt");
        let db = Db::open_in_memory().expect("in-memory db");
        let sc = ScClient::new(db.clone()).expect("sc client");
        let engine = AudioEngine::new(sc.clone(), db.clone(), rt.handle().clone());
        engine.set_auto_radio_enabled(true);
        let mut app = BongApp::new(rt, db, sc, engine, None, "Test GPU".into());
        let ctx = egui::Context::default();

        let seed = sample_track(101, "Seed Playing Track");
        let old_queued = sample_track(102, "Old Queued Track");
        app.engine
            .set_queue_and_play(vec![seed.clone(), old_queued], 0);

        let playing_state = AudioState {
            is_playing: true,
            is_buffering: false,
            is_crossfading: false,
            next_ready: false,
            position_ms: 42_000,
            duration_ms: 180_000,
            active_track: Some(seed.clone()),
            loading_track: None,
            queue: vec![seed.clone()].into(),
            queue_index: Some(0),
            crossfade_ms: 0,
            crossfade_style: bong::models::CrossfadeStyle::Smooth,
            repeat_mode: RepeatMode::Off,
            shuffle_enabled: false,
            volume: 1.0,
            auto_radio_enabled: true,
            instant_pause: false,
            generation_id: 1,
            confirmed_generation_id: 1,
            active_voices: 1,
            active_stream_preset: None,
            last_error: None,
        };

        // 1) Clearing queue while Auto-Vibe is enabled and a track is playing must immediately trigger refill.
        app.apply_views_actions(
            &ctx,
            &playing_state,
            ViewsActions {
                clear_queue: true,
                ..Default::default()
            },
        );
        assert!(
            app.engine.snapshot().queue.is_empty(),
            "clear_queue must immediately empty the engine queue"
        );
        assert!(
            app.auto_vibe_loading,
            "clear_queue with auto_vibe=true must immediately spawn related-tracks refill"
        );
        assert_eq!(app.auto_vibe_seed_id, Some(seed.id));
        assert!(!app.auto_vibe_play_on_arrival);

        // Cancel the background network task before injecting deterministic refill outcome on `search_tx`.
        if let Some(cancel) = app.auto_vibe_cancel.take() {
            cancel.cancel();
        }
        let gen_id = app.auto_vibe_req_gen;
        let rel_a = sample_track(201, "Related Vibe A");
        let rel_b = sample_track(202, "Related Vibe B");
        app.search_tx
            .send(SearchOutcome::AutoVibeRefill {
                gen_id,
                seed_id: seed.id,
                tracks: vec![seed.clone(), rel_a.clone(), rel_b.clone()],
                first_page_raw: Vec::new(),
            })
            .expect("send refill");
        app.poll_async_results();

        let refilled = app.engine.snapshot();
        assert!(!app.auto_vibe_loading);
        assert_eq!(
            refilled.queue.iter().map(|t| t.id).collect::<Vec<_>>(),
            vec![101, 201, 202],
            "refilled queue must anchor active seed at index 0 and append deduplicated related tracks"
        );
        assert_eq!(refilled.queue_index, Some(0));

        // 2) Pressing Next now advances smoothly to the first refilled Auto-Vibe track (201).
        app.apply_player_actions(
            &ctx,
            &refilled,
            PlayerBarActions {
                next: true,
                ..Default::default()
            },
        );
        let after_next = app.engine.snapshot();
        assert_eq!(after_next.queue_index, Some(1));
        assert_eq!(
            after_next.active_track.as_ref().map(|t| t.id),
            Some(rel_a.id)
        );

        // 3) On-demand Next when queue was cleared and refill hasn't arrived yet auto-plays first track on arrival.
        app.engine.clear_queue();
        let cleared_state = AudioState {
            queue: Vec::new().into(),
            queue_index: None,
            active_track: Some(rel_a.clone()),
            ..playing_state
        };
        app.apply_player_actions(
            &ctx,
            &cleared_state,
            PlayerBarActions {
                next: true,
                ..Default::default()
            },
        );
        assert!(app.auto_vibe_loading);
        assert!(
            app.auto_vibe_play_on_arrival,
            "pressing Next with empty queue and Auto-Vibe enabled must arm play-on-arrival"
        );
        if let Some(cancel) = app.auto_vibe_cancel.take() {
            cancel.cancel();
        }
        let next_gen = app.auto_vibe_req_gen;
        let rel_c = sample_track(301, "On-Demand Vibe C");
        app.search_tx
            .send(SearchOutcome::AutoVibeRefill {
                gen_id: next_gen,
                seed_id: rel_a.id,
                tracks: vec![rel_c.clone()],
                first_page_raw: Vec::new(),
            })
            .expect("send on-demand refill");
        app.poll_async_results();
        let on_demand_snap = app.engine.snapshot();
        assert_eq!(on_demand_snap.queue_index, Some(0));
        assert_eq!(
            on_demand_snap.active_track.as_ref().map(|t| t.id),
            Some(rel_c.id),
            "on-demand Auto-Vibe Next must auto-play the first returned track upon arrival"
        );
    }

    #[test]
    fn two_mode_queue_and_now_playing_auto_close_on_ctrl_k_search_and_navigation() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("tokio rt");
        let db = Db::open_in_memory().expect("in-memory db");
        let sc = ScClient::new(db.clone()).expect("sc client");
        let engine = AudioEngine::new(sc.clone(), db.clone(), rt.handle().clone());
        let mut app = BongApp::new(rt, db, sc, engine, None, "Test GPU".into());
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        let state = app.engine.snapshot();

        assert!(!app.shell.classic().queue_drawer_open);
        assert!(!app.shell.classic().now_playing_open);
        assert_eq!(
            app.shell.classic().np_tab,
            crate::ui::classic::now_playing::NpTab::UpNext,
            "integrated Now Playing queue defaults to UpNext"
        );

        // 1) Outside Now Playing: Queue button toggles side Queue Drawer.
        app.apply_player_actions(
            &ctx,
            &state,
            PlayerBarActions {
                toggle_queue_drawer: true,
                ..Default::default()
            },
        );
        assert!(app.shell.classic().queue_drawer_open);
        assert_eq!(
            app.shell.classic().np_tab,
            crate::ui::classic::now_playing::NpTab::UpNext
        );

        // 2) Opening Now Playing hides side Queue Drawer; Queue button now toggles `np_tab`.
        app.apply_player_actions(
            &ctx,
            &state,
            PlayerBarActions {
                toggle_now_playing: true,
                ..Default::default()
            },
        );
        assert!(app.shell.classic().now_playing_open);
        assert!(!app.shell.classic().queue_drawer_open, "side Queue Drawer must never coexist with Now Playing");

        app.apply_player_actions(
            &ctx,
            &state,
            PlayerBarActions {
                toggle_queue_drawer: true,
                ..Default::default()
            },
        );
        assert_eq!(
            app.shell.classic().np_tab,
            crate::ui::classic::now_playing::NpTab::Art,
            "Queue button inside Now Playing must toggle np_tab between UpNext and Art"
        );
        assert!(!app.shell.classic().queue_drawer_open);

        // 3) Ctrl+K immediately closes Now Playing and requests Search input focus.
        let _ = ctx.run(
            egui::RawInput {
                events: vec![egui::Event::Key {
                    key: egui::Key::K,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::CTRL,
                }],
                ..Default::default()
            },
            |ctx| {
                app.handle_keyboard_shortcuts(ctx, &state);
            },
        );
        assert!(!app.shell.classic().now_playing_open, "Ctrl+K must immediately close Now Playing");
        assert!(app.shell.classic().search_bar.focus_requested, "Ctrl+K must focus Search input");

        // 4) Submitting a search query closes Now Playing.
        app.shell.classic_mut().now_playing_open = true;
        app.submit_query(&ctx, "lofi chill", false);
        if let Some(cancel) = app.search_cancel.take() {
            cancel.cancel();
        }
        assert!(!app.shell.classic().now_playing_open, "submitting a search must close Now Playing");
        assert_eq!(app.shell.classic().nav, NavDestination::Search);

        // 5) Opening an artist page closes Now Playing.
        app.shell.classic_mut().now_playing_open = true;
        app.open_artist_page_by_name(
            &ctx,
            "Chill Artist".to_string(),
            "https://soundcloud.com/chill-artist/track".to_string(),
        );
        if let Some(cancel) = app.artist_cancel.take() {
            cancel.cancel();
        }
        assert!(!app.shell.classic().now_playing_open, "opening an artist must close Now Playing");
        assert_eq!(app.shell.classic().nav, NavDestination::Artist);
    }

    #[test]
    fn engine_play_queue_index_preserves_prior_tracks_and_allows_jumping_back_to_zero() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("tokio rt");
        let db = Db::open_in_memory().expect("in-memory db");
        let sc = ScClient::new(db.clone()).expect("sc client");
        let engine = AudioEngine::new(sc, db, rt.handle().clone());

        let tracks: Vec<Track> = (0..6_u64)
            .map(|i| sample_track(1000 + i, &format!("Track {i}")))
            .collect();
        engine.set_queue_and_play(tracks.clone(), 0);
        let init_snap = engine.snapshot();
        assert_eq!(init_snap.queue.len(), 6);
        assert_eq!(init_snap.queue_index, Some(0));

        // Jump forward to index 3: all prior tracks 0..3 must remain intact.
        engine.play_queue_index(3);
        let mid_snap = engine.snapshot();
        assert_eq!(mid_snap.queue.len(), 6, "play_queue_index must never drop prior tracks");
        assert_eq!(mid_snap.queue_index, Some(3));
        for (i, orig) in tracks.iter().enumerate() {
            assert_eq!(mid_snap.queue[i].id, orig.id);
        }

        // Jump back to index 0: queue stays intact and index moves cleanly to 0.
        engine.play_queue_index(0);
        let back_snap = engine.snapshot();
        assert_eq!(back_snap.queue.len(), 6);
        assert_eq!(back_snap.queue_index, Some(0));
    }

    #[test]
    fn adaptive_frame_pacing_detects_pointer_move_scroll_click_and_resize() {
        let ctx = egui::Context::default();
        let mut last_rect = None;
        let screen_a = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 760.0));
        let screen_b = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1440.0, 900.0));

        let mut run = |screen: egui::Rect, events: Vec<egui::Event>| {
            let mut act = InputActivity::default();
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    act = detect_input_activity(ctx, &mut last_rect);
                },
            );
            act
        };

        // First idle frame is not a resize.
        assert_eq!(run(screen_a, vec![]), InputActivity::default());

        // PointerMoved alone -> 60 FPS cap (not active_interaction).
        let moved = run(screen_a, vec![egui::Event::PointerMoved(egui::pos2(100.0, 100.0))]);
        assert!(moved.pointer_moved && !moved.active_interaction);

        // MouseWheel -> full rate.
        let wheel = run(
            screen_a,
            vec![egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, -40.0),
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(wheel.active_interaction);

        // PointerButton -> full rate.
        let click = run(
            screen_a,
            vec![egui::Event::PointerButton {
                pos: egui::pos2(100.0, 100.0),
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(click.active_interaction);

        // Release button, then resize window -> full rate.
        let _ = run(
            screen_a,
            vec![egui::Event::PointerButton {
                pos: egui::pos2(100.0, 100.0),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        let resized = run(screen_b, vec![]);
        assert!(resized.active_interaction);

        // Next idle frame at same size -> back to idle.
        assert_eq!(run(screen_b, vec![]), InputActivity::default());
    }

    #[cfg(windows)]
    #[test]
    fn sibling_frosted_glass_surfaces_route_through_dual_kawase_in_dark_and_light_modes() {
        use crate::renderer::d3d11::compute_kawase_plan;
        use crate::ui::classic::preset::{FrostedGlassRequest, PresetId, ThemeMode};
        use windows::Win32::Foundation::RECT;

        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("tokio rt");
        let db = Db::open_in_memory().expect("in-memory db");
        let sc = ScClient::new(db.clone()).expect("sc client");
        let engine = AudioEngine::new(sc.clone(), db.clone(), rt.handle().clone());
        let mut app = BongApp::new(rt, db, sc, engine, None, "Test GPU".into());
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);

        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 760.0));
        let full_scissor = RECT {
            left: 0,
            top: 0,
            right: 1280,
            bottom: 760,
        };

        let mut clock = 1.0_f64; // egui animations need monotonic time
        for preset in PresetId::ALL {
            for (mode, expect_dark_glass) in [(ThemeMode::Dark, true), (ThemeMode::Light, false)] {
                {
                    let classic = app.shell.classic_mut();
                    classic.appearance.preset = preset;
                    classic.appearance.theme_mode = mode;
                    classic.appearance.glass_on = true;
                    classic.queue_drawer_open = true;
                    classic.now_playing_open = false;
                    classic.search_bar.suggestions_open = true;
                    classic.search_bar.suggestions = vec!["lofi chill".to_string()];
                    classic.sync_appearance(&ctx, None, ThemePreset::BongWarm, true);
                }

                let mut out = egui::FullOutput::default();
                for _ in 0..2 {
                    clock += 0.05;
                    out = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(screen),
                            time: Some(clock),
                            ..Default::default()
                        },
                        |ctx| {
                            let _ = app.update(ctx, false);
                        },
                    );
                }

                let clipped = ctx.tessellate(out.shapes, 1.0);
                let mut glass_count = 0usize;
                for prim in &clipped {
                    if let egui::epaint::Primitive::Callback(cb) = &prim.primitive {
                        if let Some(req) = cb.callback.downcast_ref::<FrostedGlassRequest>() {
                            glass_count += 1;
                            let plan = compute_kawase_plan(
                                req.rect,
                                full_scissor,
                                req.blur_px,
                                req.opacity,
                                1.0,
                                [1280, 760],
                                false,
                            );
                            assert!(
                                plan.is_some(),
                                "Dual Kawase plan must succeed for visible glass surface on {preset:?}"
                            );
                        }
                    }
                }

                let spec = preset.spec();
                let preset_uses_glass = spec.bar_glass.is_some() || spec.top_bar_glass.is_some();
                if expect_dark_glass && preset_uses_glass {
                    assert!(
                        glass_count >= 1,
                        "Dark Mode {preset:?} must emit Dual Kawase FrostedGlassRequest"
                    );
                } else {
                assert_eq!(
                    glass_count, 0,
                    "Light Mode or non-glass preset ({preset:?}, {mode:?}) must emit 0 dark frosted glass callbacks"
                );
            }
        }
    }
}

    #[test]
    fn playlist_respecting_auto_vibe_only_triggers_on_last_track_or_single_track() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("tokio rt");
        let db = Db::open_in_memory().expect("in-memory db");
        let sc = ScClient::new(db.clone()).expect("sc client");
        let engine = AudioEngine::new(sc, db, rt.handle().clone());

        let t0 = sample_track(10, "Liked Song 0");
        let t1 = sample_track(11, "Liked Song 1");
        let t2 = sample_track(12, "Liked Song 2");

        // Multi-track Liked/Playlist starting at track 0: must NOT trigger Auto-Vibe prematurely.
        engine.set_queue_and_play(vec![t0.clone(), t1.clone(), t2.clone()], 0);
        let mut s = engine.snapshot();
        s.auto_radio_enabled = true;
        s.is_playing = true;
        assert!(!should_trigger_auto_vibe(&s), "index 0 of 3 must not trigger Auto-Vibe");

        // Advancing to middle track 1 of 3: still must NOT trigger.
        s.queue_index = Some(1);
        s.active_track = Some(t1.clone());
        assert!(!should_trigger_auto_vibe(&s), "index 1 of 3 must not trigger Auto-Vibe");

        // Reaching last track 2 of 3: MUST trigger and collect up to 3 seed tracks.
        s.queue_index = Some(2);
        s.active_track = Some(t2.clone());
        assert!(should_trigger_auto_vibe(&s), "last track of playlist must trigger Auto-Vibe");
        let seeds = collect_auto_vibe_seed_tracks(&s.queue, s.queue_index, &t2);
        assert_eq!(
            seeds.iter().map(|t| t.id).collect::<Vec<_>>(),
            vec![12, 11, 10]
        );

        // RepeatMode::All suppresses Auto-Vibe trigger even on last track.
        s.repeat_mode = RepeatMode::All;
        assert!(!should_trigger_auto_vibe(&s));
        s.repeat_mode = RepeatMode::Off;

        // Removing trailing tracks 1 and 2 makes track 0 the last track -> triggers cleanly.
        engine.remove_from_queue(2);
        engine.remove_from_queue(1);
        let mut post_rm = engine.snapshot();
        post_rm.auto_radio_enabled = true;
        post_rm.is_playing = true;
        assert_eq!(post_rm.queue.len(), 1);
        assert_eq!(post_rm.queue_index, Some(0));
        assert!(should_trigger_auto_vibe(&post_rm));

        // Single-track play triggers immediately.
        engine.set_queue_and_play(vec![t0.clone()], 0);
        let mut single = engine.snapshot();
        single.auto_radio_enabled = true;
        single.is_playing = true;
        assert!(should_trigger_auto_vibe(&single));

        // Disabled Auto-Vibe never triggers.
        single.auto_radio_enabled = false;
        assert!(!should_trigger_auto_vibe(&single));
    }

    #[test]
    fn better_ytm_queue_drawer_settles_to_30fps_equalizer_without_zero_ms_repaint_leak() {
        use crate::ui::classic::ClassicFrameInput;
        use crate::ui::classic::preset::{PresetId, ThemeMode};

        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("tokio rt");
        let db = Db::open_in_memory().expect("in-memory db");
        let sc = ScClient::new(db.clone()).expect("sc client");
        let engine = AudioEngine::new(sc.clone(), db.clone(), rt.handle().clone());

        let mut app = BongApp::new(rt, db, sc, engine, None, "Test GPU".into());
        let ctx = egui::Context::default();
        configure_vietnamese_fonts(&ctx);
        {
            let classic = app.shell.classic_mut();
            classic.appearance.preset = PresetId::BetterYtm;
            classic.appearance.theme_mode = ThemeMode::Dark;
            classic.appearance.glass_on = true;
            classic.queue_drawer_open = true;
            classic.now_playing_open = false;
            classic.sync_appearance(&ctx, None, ThemePreset::BongWarm, true);
        }

        let tracks = vec![
            sample_track(101, "Alpha"),
            sample_track(102, "Beta"),
            sample_track(103, "Gamma"),
        ];
        let mut state = app.engine.snapshot();
        state.is_playing = true;
        state.is_buffering = false;
        state.active_track = Some(tracks[0].clone());
        state.queue = std::sync::Arc::from(tracks);
        state.queue_index = Some(0);
        state.duration_ms = 210_000;
        state.position_ms = 42_000;

        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 760.0));
        let mut clock = 1.0_f64;
        let mut last_out = egui::FullOutput::default();
        // Run past the 0.30s drawer slide-in, 0.35s eq_on ramp, and page arrival cascade.
        for _ in 0..24 {
            clock += 0.15;
            last_out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(clock),
                    ..Default::default()
                },
                |ctx| {
                    let UiShell::Classic(ref mut classic) = app.shell;
                    let _ = classic.render_frame(
                        ctx,
                        ClassicFrameInput {
                            state: &state,
                            audio_level: 0.0,
                            account: &mut app.account,
                            feed_state: &app.feed_state,
                            liked_ids: &app.liked_ids,
                            liked_tracks: &app.liked_tracks,
                            history: &app.history,
                            home_feed: &app.home_feed,
                            np_related_tracks: &[],
                            np_artist_tracks: &[],
                            np_related_loading: false,
                            explore_state: &app.explore_state,
                            search_state: &app.search_state,
                            artist_page: None,
                            playlist_page: None,
                            is_searching: false,
                            status_msg: "",
                            error_msg: None,
                            has_dismissable_error: false,
                            ram: app.ram,
                            gpu_adapter_name: &app.gpu_adapter_name,
                            window_maximized: false,
                            window_fullscreen: false,
                            window_visible: true,
                            window_minimized: false,
                            theme_preset: app.theme_preset,
                            wallpaper_path: None,
                            wallpaper_backdrop: &mut app.wallpaper_backdrop,
                            artwork: &mut app.artwork,
                            row_drag: &mut app.row_drag,
                            volume_wheel: &mut app.volume_wheel,
                            seek_wheel: &mut app.seek_wheel,
                            cache_storage: &mut app.cache_storage,
                            data_dir: &app.data_dir,
                            downloads: &mut app.downloads_ui,
                        },
                    );
                },
            );
        }

        let vp_delay = last_out
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map(|v| v.repaint_delay)
            .unwrap_or(Duration::MAX);

        assert!(
            equalizer_shown(&ctx),
            "Queue Drawer playing row must mark equalizer_shown"
        );
        assert!(
            !app.has_active_animation(),
            "settled Queue Drawer must not report active UI animation"
        );
        assert!(
            !app.has_active_scroll(),
            "settled Queue Drawer must not report active scroll"
        );
        assert!(
            !vp_delay.is_zero() && vp_delay <= Duration::from_millis(45),
            "settled Queue Drawer equalizer must request steady ~24 FPS repaints (zero 0ms leak), got {vp_delay:?}"
        );
        assert_eq!(
            compute_next_repaint(RepaintScheduleInput {
                equalizer_shown: equalizer_shown(&ctx),
                is_playing: true,
                ..Default::default()
            }),
            Some(Duration::from_millis(42))
        );
    }

    #[test]
    fn explore_vibe_action_loads_caches_and_rejects_superseded_results() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let db = Db::open_in_memory().expect("in-memory db");
        let sc = ScClient::new(db.clone()).expect("sc client");
        let engine = AudioEngine::new(sc.clone(), db.clone(), rt.handle().clone());
        let mut app = BongApp::new(rt, db, sc, engine, None, "Test GPU".into());
        let ctx = egui::Context::default();
        let audio = app.engine.snapshot();
        let [first, second, ..] = bong::models::EXPLORE_VIBES else {
            panic!("expected at least two vibes");
        };
        app.explore_state.error_msg = Some("old chart error".into());
        app.explore_state.request_gen = 7;
        for vibe in [first, second] {
            app.apply_views_actions(
                &ctx,
                &audio,
                ViewsActions {
                    select_explore_vibe: Some(vibe.id),
                    ..Default::default()
                },
            );
            assert_eq!(app.explore_state.selected_vibe().id, vibe.id);
            assert_eq!(app.explore_state.loading_vibe, Some(vibe.id));
            assert!(app.explore_state.error_msg.is_none());
            assert_eq!(app.explore_state.request_gen, 7);
        }
        let gen_id = app.explore_state.vibe_request_gen;
        app.search_tx
            .send(SearchOutcome::ExploreVibeFinished {
                gen_id: gen_id.wrapping_sub(1),
                vibe_id: first.id,
                result: Err("superseded request".into()),
            })
            .unwrap();
        app.poll_async_results();
        assert_eq!(app.explore_state.loading_vibe, Some(second.id));
        assert!(app.explore_state.vibe_error_msg.is_none());

        app.search_tx
            .send(SearchOutcome::ExploreVibeFinished {
                gen_id,
                vibe_id: second.id,
                result: Ok(vec![sample_track(1, "Vibe Track")]),
            })
            .unwrap();
        app.poll_async_results();
        assert_eq!(app.explore_state.loading_vibe, None);
        assert_eq!(
            app.explore_state.tracks_by_vibe[second.id][0].title,
            "Vibe Track"
        );
        app.select_explore_vibe(&ctx, first.id);
        app.select_explore_vibe(&ctx, second.id);
        assert_eq!(app.explore_state.loading_vibe, None);
        assert!(app.explore_vibe_cancel.is_none());
    }

    #[test]
    fn top_bar_reload_on_home_bypasses_ttl_cache_and_bumps_request_gen() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("tokio rt");
        let db = Db::open_in_memory().expect("in-memory db");
        let sc = ScClient::new(db.clone()).expect("sc client");
        let engine = AudioEngine::new(sc.clone(), db.clone(), rt.handle().clone());
        let mut app = BongApp::new(rt, db, sc, engine, None, "Test GPU".into());
        let ctx = egui::Context::default();
        app.shell.classic_mut().nav = NavDestination::Home;
        app.home_feed.last_fetched_at = Some(Instant::now());
        app.home_feed_auto_started = true;
        let gen_before = app.home_feed.request_gen;

        // Non-forced call respects 5-minute TTL cache.
        app.maybe_start_home_feed(&ctx, false);
        assert_eq!(app.home_feed.request_gen, gen_before);

        // Top Bar reload (`reload_page`) on Home bypasses TTL cache and forces a new fetch.
        let state = app.engine.snapshot();
        app.apply_views_actions(
            &ctx,
            &state,
            ViewsActions {
                reload_page: true,
                ..Default::default()
            },
        );
        assert!(app.home_feed.is_loading);
        assert_eq!(app.home_feed.request_gen, gen_before.wrapping_add(1));
        if let Some(cancel) = app.home_feed_cancel.take() {
            cancel.cancel();
        }
    }

    #[test]
    fn playlist_hydration_deduplicates_slots_and_hydrated_map_before_caching_and_trim_preserves_queue() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("tokio rt");
        let db = Db::open_in_memory().expect("in-memory db");
        let sc = ScClient::new(db.clone()).expect("sc client");
        let engine = AudioEngine::new(sc.clone(), db.clone(), rt.handle().clone());
        let mut app = BongApp::new(rt, db, sc, engine, None, "Test GPU".into());

        assert_eq!(ARTIST_CACHE_CAP, 4);
        assert_eq!(PLAYLIST_CACHE_CAP, 4);

        let dummy_tc = || {
            vec![bong::models::Transcoding {
                url: "https://api-v2.soundcloud.com/media/1/stream/hls".into(),
                protocol: bong::models::StreamProtocol::Hls,
                mime_type: "audio/mpeg".into(),
                quality: "sq".into(),
                preset: None,
                snipped: false,
            }]
        };
        let t1 = Track {
            id: 101,
            title: "Track 1".into(),
            artist: "Artist A".into(),
            duration_ms: 180_000,
            artwork_url: None,
            permalink_url: "https://soundcloud.com/a/1".into(),
            waveform_url: None,
            transcodings: dummy_tc(),
        };
        let t2 = Track {
            id: 102,
            title: "Track 2".into(),
            artist: "Artist B".into(),
            duration_ms: 210_000,
            artwork_url: None,
            permalink_url: "https://soundcloud.com/b/2".into(),
            waveform_url: None,
            transcodings: dummy_tc(),
        };
        app.engine.restore_idle_track(t1.clone());

        let playlist = PlaylistSummary {
            id: 777,
            system_urn: None,
            title: "Chill Mix".into(),
            creator: "DJ".into(),
            artwork_url: None,
            permalink_url: "https://soundcloud.com/dj/sets/chill".into(),
            track_count: 2,
            is_album: false,
        };

        // 1. PlaylistRawLoaded without missing_ids deduplicates slots/hydrated_map before caching.
        app.playlist_page = Some(PlaylistPageState {
            playlist: playlist.clone(),
            slots: Vec::new(),
            tracks: Vec::new(),
            hydrated_map: HashMap::new(),
            total_expected: 2,
            hydrated_count: 0,
            is_initial_loading: true,
            is_hydrating_more: false,
            error_msg: None,
            previous_nav: NavDestination::Home,
            request_gen: 1,
        });
        app.search_tx
            .send(SearchOutcome::PlaylistRawLoaded {
                gen_id: 1,
                playlist_id: 777,
                raw: bong::models::PlaylistRawLoad {
                    summary: playlist.clone(),
                    slots: vec![Ok(t1.clone()), Ok(t2.clone())],
                    missing_ids: Vec::new(),
                },
            })
            .expect("send raw loaded");
        app.poll_async_results();
        let page = app.playlist_page.as_ref().expect("playlist page present");
        assert_eq!(page.tracks.len(), 2);
        assert!(page.slots.is_empty(), "slots must be cleared after raw load completes");
        assert!(page.hydrated_map.is_empty(), "hydrated_map must be cleared");
        let cached = app.playlist_cache.get(&777).expect("playlist cached");
        assert_eq!(cached.state.tracks.len(), 2);
        assert!(cached.state.slots.is_empty());
        assert!(cached.state.hydrated_map.is_empty());

        // 2. PlaylistHydrationDone also deduplicates slots/hydrated_map before caching.
        app.playlist_page = Some(PlaylistPageState {
            playlist: playlist.clone(),
            slots: vec![Ok(t1.clone()), Err(102)],
            tracks: vec![t1.clone()],
            hydrated_map: HashMap::new(),
            total_expected: 2,
            hydrated_count: 1,
            is_initial_loading: false,
            is_hydrating_more: true,
            error_msg: None,
            previous_nav: NavDestination::Home,
            request_gen: 2,
        });
        app.search_tx
            .send(SearchOutcome::PlaylistBatchHydrated {
                gen_id: 2,
                playlist_id: 777,
                tracks: vec![t2.clone()],
            })
            .expect("send batch");
        app.search_tx
            .send(SearchOutcome::PlaylistHydrationDone {
                gen_id: 2,
                playlist_id: 777,
            })
            .expect("send done");
        app.poll_async_results();
        let page = app.playlist_page.as_ref().expect("playlist page present");
        assert_eq!(page.tracks.len(), 2);
        assert!(page.slots.is_empty(), "slots must be cleared on hydration done");
        assert!(page.hydrated_map.is_empty(), "hydrated_map must be cleared on hydration done");
        let cached = app.playlist_cache.get(&777).expect("hydrated playlist cached");
        assert!(cached.state.slots.is_empty());
        assert!(cached.state.hydrated_map.is_empty());

        // 3. ExploreState enforces LRU cap of 4.
        for genre in bong::models::EXPLORE_GENRES.iter().take(6) {
            app.explore_state.insert_page(
                (ChartKind::Top, genre.id),
                ExploreChartPage {
                    tracks: vec![t1.clone()],
                    next_href: None,
                    fetched_at: Some(Instant::now()),
                    is_loading_more: false,
                },
            );
        }
        assert_eq!(app.explore_state.pages.len(), crate::ui::state::EXPLORE_PAGE_CACHE_CAP);
        assert_eq!(crate::ui::state::EXPLORE_PAGE_CACHE_CAP, 4);

        // 4. trim_for_minimize clears caches and inactive pages without disturbing playback queue.
        app.shell.classic_mut().nav = NavDestination::Home;
        app.insert_np_related_cache(101, vec![t2.clone()]);
        app.search_state.results.tracks = vec![t1.clone()];
        app.trim_for_minimize();
        assert!(app.artist_cache.is_empty());
        assert!(app.playlist_cache.is_empty());
        assert!(app.explore_state.pages.is_empty());
        assert!(app.np_related_cache.is_empty());
        assert!(app.search_state.results.tracks.is_empty());
        let snap = app.engine.snapshot();
        assert_eq!(snap.active_track.as_ref().map(|t| t.id), Some(101));
        assert_eq!(snap.queue.len(), 1);
    }

    #[test]
    fn audit_fixes_home_backoff_explore_gen_and_artist_tab_cancel_reset() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("tokio rt");
        let db = Db::open_in_memory().expect("in-memory db");
        let sc = ScClient::new(db.clone()).expect("sc client");
        let engine = AudioEngine::new(sc.clone(), db.clone(), rt.handle().clone());
        let ctx = egui::Context::default();
        let mut app = BongApp::new(rt, db, sc, engine, None, "Test GPU".into());

        let track = Track {
            id: 501,
            title: "Song".into(),
            artist: "Artist".into(),
            duration_ms: 180_000,
            artwork_url: None,
            waveform_url: None,
            permalink_url: "https://soundcloud.com/a/s".into(),
            transcodings: Vec::new(),
        };
        app.liked_tracks.push(track.clone());
        app.home_feed.last_fetched_at = Some(Instant::now() - FEED_CACHE_TTL - Duration::from_secs(5));
        app.home_feed.request_gen = 1;
        app.home_feed.mixed_selections = vec![bong::models::MixedSelection {
            id: "m1".into(),
            title: "Mix".into(),
            description: None,
            playlists: Vec::new(),
        }];

        // 1. HomeFeedError sets backoff so immediate auto-refresh does not spam retries.
        app.search_tx
            .send(SearchOutcome::HomeFeedError {
                gen_id: 1,
                message: "offline".into(),
            })
            .expect("send err");
        app.poll_async_results();
        assert!(!app.home_feed.is_loading);
        assert!(app.home_feed.last_attempted_at.is_some());
        app.maybe_start_home_feed(&ctx, false);
        assert!(!app.home_feed.is_loading, "backoff must suppress immediate auto-retry");

        // Partial refresh with network error preserves existing mixed_selections.
        app.home_feed.request_gen = 2;
        app.search_tx
            .send(SearchOutcome::HomeFeedLoaded {
                gen_id: 2,
                quick_picks: vec![track.clone()],
                mixed_selections: Vec::new(),
                artist_picks: Vec::new(),
                artist_pick_names: Vec::new(),
                had_network_error: true,
            })
            .expect("send partial");
        app.poll_async_results();
        assert_eq!(app.home_feed.mixed_selections.len(), 1);

        // 2. Rapid artist tab switch clears superseded tab loading flag instead of wedging it.
        app.artist_page = Some(ArtistPageState {
            artist: ArtistSummary {
                id: 77,
                username: "DJ".into(),
                avatar_url: None,
                permalink_url: "https://soundcloud.com/dj".into(),
                followers_count: 10,
                track_count: 2,
            },
            bio: None,
            active_tab: ArtistSubTab::TopTracks,
            top_tracks: PagedListState::default(),
            latest_tracks: PagedListState::default(),
            playlists: PagedListState::default(),
            reposts: PagedListState::default(),
            is_profile_loading: false,
            error_msg: None,
            previous_nav: NavDestination::Home,
            request_gen: 1,
        });
        app.select_artist_tab(&ctx, ArtistSubTab::LatestTracks, false);
        assert!(app.artist_page.as_ref().unwrap().latest_tracks.loading);
        app.select_artist_tab(&ctx, ArtistSubTab::Playlists, false);
        let ap = app.artist_page.as_ref().unwrap();
        assert!(!ap.latest_tracks.loading, "superseded tab loading must reset");
        assert!(ap.playlists.loading);

        // 3. Explore switch clears is_loading_more and rejects stale ExploreChartLoaded/Error.
        app.explore_state.insert_page(
            (ChartKind::Top, "electronic"),
            ExploreChartPage {
                tracks: vec![track.clone()],
                next_href: Some("https://api-v2.soundcloud.com/next".into()),
                fetched_at: Some(Instant::now()),
                is_loading_more: true,
            },
        );
        app.explore_state.request_gen = 5;
        app.select_explore_chart(&ctx, ChartKind::Top, "electronic", false);
        assert!(!app.explore_state.is_loading_any());
        let cur_gen = app.explore_state.request_gen;
        assert!(cur_gen > 5);
        app.explore_state.loading_key = Some((ChartKind::Top, "electronic"));
        app.search_tx
            .send(SearchOutcome::ExploreChartError {
                gen_id: 5,
                kind: ChartKind::Top,
                genre_id: "electronic",
                message: "stale failure".into(),
            })
            .expect("send stale err");
        app.poll_async_results();
        assert!(app.explore_state.error_msg.is_none());
        assert_eq!(app.explore_state.loading_key, Some((ChartKind::Top, "electronic")));
    }

    #[test]
    fn heart_toggle_updates_local_sqlite_and_state_without_remote_errors() {
        use bong::config::AppLanguage;
        use bong::models::AccountProfile;

        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("tokio rt");
        let db = Db::open_in_memory().expect("in-memory db");
        let sc = ScClient::new(db.clone()).expect("sc client");
        let engine = AudioEngine::new(sc.clone(), db.clone(), rt.handle().clone());
        let ctx = egui::Context::default();
        let mut app = BongApp::new(rt, db.clone(), sc, engine, None, "Test GPU".into());
        app.shell.classic_mut().appearance.language = AppLanguage::En;
        app.account.profile = Some(AccountProfile {
            id: 42,
            username: "tester".into(),
            full_name: None,
            permalink: "tester".into(),
            permalink_url: "https://soundcloud.com/tester".into(),
            avatar_url: None,
            followers_count: 0,
            followings_count: 0,
            track_count: 0,
            playlist_count: 0,
        });

        let track = Track {
            id: 777,
            title: "Cloud Nine".into(),
            artist: "Bong".into(),
            duration_ms: 180_000,
            artwork_url: None,
            waveform_url: None,
            permalink_url: "https://soundcloud.com/bong/cloud-nine".into(),
            transcodings: Vec::new(),
        };

        let wait_db_liked = |db: &Db, id: u64, expected: bool| {
            for _ in 0..50 {
                if db.is_liked(id).ok() == Some(expected) {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            false
        };

        app.toggle_like_track_with_toast(&ctx, &track, true);
        assert!(app.liked_ids.contains(&track.id));
        assert!(app.liked_tracks.iter().any(|t| t.id == track.id));
        assert!(wait_db_liked(&db, track.id, true));
        app.poll_async_results();
        app.poll_auth_events(&ctx);
        assert!(app.liked_ids.contains(&track.id));
        assert_eq!(
            app.shell.classic().toast.message.as_deref(),
            Some("Liked \"Cloud Nine\"")
        );

        app.toggle_like_track_with_toast(&ctx, &track, true);
        assert!(!app.liked_ids.contains(&track.id));
        assert!(!app.liked_tracks.iter().any(|t| t.id == track.id));
        assert!(wait_db_liked(&db, track.id, false));
        app.poll_async_results();
        app.poll_auth_events(&ctx);
        assert!(!app.liked_ids.contains(&track.id));
        assert_eq!(
            app.shell.classic().toast.message.as_deref(),
            Some("Removed from likes")
        );
    }

    #[test]
    fn m3e_escape_closes_focus_before_queue_drawer() {
        use bong::config::UiFamily;

        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("tokio rt");
        let db = Db::open_in_memory().expect("in-memory db");
        let sc = ScClient::new(db.clone()).expect("sc client");
        let engine = AudioEngine::new(sc.clone(), db.clone(), rt.handle().clone());
        let ctx = egui::Context::default();
        let mut app = BongApp::new(rt, db, sc, engine, None, "Test GPU".into());
        app.shell.classic_mut().appearance.ui_family = UiFamily::M3eExpressive;
        app.m3e_shell
            .set_destination(crate::ui::m3e::shell::M3eDestination::Home);
        app.m3e_shell.toggle_queue_drawer();
        app.m3e_shell.toggle_focus();
        assert!(app.m3e_shell.is_focus_open());
        assert!(app.m3e_shell.is_queue_open());

        let state = app.engine.snapshot();
        let esc_input = || egui::RawInput {
            events: vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: Some(egui::Key::Escape),
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        };

        let _ = ctx.run(esc_input(), |ctx| {
            app.handle_keyboard_shortcuts(ctx, &state);
        });
        assert!(
            !app.m3e_shell.is_focus_open(),
            "first Escape must close Focus View before Queue"
        );
        assert!(
            app.m3e_shell.is_queue_open(),
            "first Escape must leave Queue drawer open while closing Focus View"
        );

        let _ = ctx.run(esc_input(), |ctx| {
            app.handle_keyboard_shortcuts(ctx, &state);
        });
        assert!(
            !app.m3e_shell.is_queue_open(),
            "second Escape must close Queue drawer once Focus View is closed"
        );
    }

    #[test]
    fn stale_async_play_playlist_does_not_override_manual_playback() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("tokio rt");
        let db = Db::open_in_memory().expect("in-memory db");
        let sc = ScClient::new(db.clone()).expect("sc client");
        let engine = AudioEngine::new(sc.clone(), db.clone(), rt.handle().clone());
        let mut app = BongApp::new(rt, db, sc, engine, None, "Test GPU".into());
        let ctx = egui::Context::default();

        let pl = bong::models::PlaylistSummary {
            id: 501,
            system_urn: None,
            title: "Delayed Playlist".to_string(),
            creator: "Tester".to_string(),
            artwork_url: None,
            permalink_url: String::new(),
            track_count: 1,
            is_album: false,
        };
        let delayed_track = sample_track(5001, "Delayed Track");
        let manual_track = sample_track(5002, "Manual Track");

        let stale_gen = app.play_playlist_req_gen;
        app.cancel_pending_play_playlist();
        let _ = app.search_tx.send(SearchOutcome::PlayPlaylistLoaded {
            gen_id: stale_gen,
            playlist: pl,
            tracks: vec![delayed_track],
        });
        app.engine.set_queue_and_play(vec![manual_track.clone()], 0);
        app.poll_async_results();
        let _ = ctx;

        let snap = app.engine.snapshot();
        assert_eq!(snap.queue.first().map(|t| t.id), Some(manual_track.id));
    }
}
