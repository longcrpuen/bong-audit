use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use bong::audio::{AudioEngine, AudioState, ProcessMemoryMb, read_process_memory_mb};
use bong::db::Db;
use bong::models::{
    ArtistSummary, EXPLORE_VIBES, PlayHistoryEntry, PlaylistSummary, RepeatMode, ResolvedResource,
    Track, UnifiedSearchResults,
};
use bong::sc_api::{ScClient, ScError};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use souvlaki::{
    MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig,
    SeekDirection,
};
use tokio_util::sync::CancellationToken;

use crate::ui::arrive;
use crate::ui::artwork::ArtworkCache;
use crate::ui::overlays::{
    NowPlayingTransition, ToastState, ToastUndoAction, render_now_playing_overlay_with_vinyl,
    render_queue_drawer, render_toast,
};
use crate::ui::player_bar::{
    PlayerBarActions, SeekLatchState, compute_floating_bar_rect, render_player_bar,
};
use crate::ui::preset::{
    AppearanceConfig, BgAnimGuardInput, CoverShape, read_windows_accent_color,
    read_windows_apps_use_light_theme, should_animate_bg,
};
use crate::ui::search_bar::{
    SEARCH_DEBOUNCE_MS, SearchBarAction, SearchBarState, looks_like_soundcloud_url,
};
use crate::ui::settings_view::render_settings_view;
use crate::ui::shell::{
    TOP_BAR_HEIGHT, TOP_FADE_BAND_H, handle_edge_resize_hit_targets,
    render_floating_search_header, render_nav_rail, render_window_controls, top_fade_alpha,
    top_fade_band_mesh,
};
use crate::ui::theme::{BongTheme, ThemePreset, WallpaperBackdrop, install_fonts};
use crate::ui::views::{
    ArtistPageState, ExploreState, SearchDetailView, SearchState, ViewsActions,
    render_artist_view, render_explore_view, render_home_view, render_library_view,
    render_search_view,
};
use crate::ui::{LibrarySubTab, MascotSlots, NavDestination, WindowActions};

const SHORTCUT_SEEK_STEP_MS: u64 = 5_000;
const SHORTCUT_VOLUME_STEP: f32 = 0.05;
const KEY_SEEK_COALESCE_WINDOW: Duration = Duration::from_millis(80);
const AUTOCOMPLETE_LIMIT: usize = 7;
const RAIL_ANIM_SECS: f32 = 0.18;
const RAIL_COLLAPSED_W: f32 = 64.0;
const RAIL_EXPANDED_W: f32 = 200.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DetailKindKey {
    None,
    Artist(u64),
    Playlist(u64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ViewKey {
    nav: NavDestination,
    library_subtab: LibrarySubTab,
    explore_vibe: &'static str,
    detail: DetailKindKey,
    search_gen: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SmtcPlaybackStatus {
    Stopped,
    Playing,
    Paused,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortcutAction {
    TogglePause,
    SeekBackward,
    SeekForward,
    PreviousTrack,
    NextTrack,
    VolumeUp,
    VolumeDown,
    FocusSearch,
    ZoomIn,
    ZoomOut,
    ZoomReset,
}

enum SearchOutcome {
    UnifiedSearch {
        gen_id: u64,
        query: String,
        results: UnifiedSearchResults,
        status: String,
        auto_play_first: bool,
    },
    ArtistPageLoaded {
        gen_id: u64,
        artist: ArtistSummary,
        tracks: Vec<Track>,
    },
    ArtistPageError {
        gen_id: u64,
        message: String,
    },
    PlaylistTracks {
        gen_id: u64,
        playlist_id: u64,
        tracks: Vec<Track>,
    },
    HomeRecommendations {
        tracks: Vec<Track>,
    },
    HomeRecommendationsError(String),
    ExploreVibeTracks {
        vibe_id: &'static str,
        tracks: Vec<Track>,
    },
    ExploreVibeError {
        vibe_id: &'static str,
        message: String,
    },
    AutoVibeRefill {
        gen_id: u64,
        seed_id: u64,
        tracks: Vec<Track>,
    },
    AutoVibeError {
        gen_id: u64,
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

pub struct BongApp {
    rt: tokio::runtime::Runtime,
    db: Db,
    sc: ScClient,
    engine: AudioEngine,
    pub theme: BongTheme,
    pub appearance: AppearanceConfig,
    config_path: Option<PathBuf>,
    sys_accent: egui::Color32,
    sys_light: bool,
    window_visible: bool,
    window_minimized: bool,
    bg_drift_phase: f32,
    vinyl_angle_rad: f32,
    last_frame_at: Instant,
    applied_zoom: f32,
    last_theme_accent: Option<egui::Color32>,
    theme_preset: ThemePreset,
    wallpaper_path: Option<String>,
    wallpaper_backdrop: WallpaperBackdrop,
    pub mascot_slots: MascotSlots,
    artwork: ArtworkCache,
    nav: NavDestination,
    pending_scroll_reset: bool,
    rail_expanded: bool,
    rail_width: f32,
    rail_anim_start: Option<(f32, f32, Instant)>,
    last_view_key: ViewKey,
    arrive_active: bool,
    queue_drawer_open: bool,
    queue_drawer_animating: bool,
    now_playing_open: bool,
    now_playing_animating: bool,
    np_queue_open: bool,
    np_transition: NowPlayingTransition,
    toast: ToastState,
    library_subtab: LibrarySubTab,
    search_bar: SearchBarState,
    search_state: SearchState,
    artist_page: Option<ArtistPageState>,
    artist_cancel: Option<CancellationToken>,
    artist_req_gen: u64,
    explore_state: ExploreState,
    explore_cancel: Option<CancellationToken>,
    home_recommendations: Vec<Track>,
    home_recs_loading: bool,
    home_recs_started: bool,
    home_recs_cancel: Option<CancellationToken>,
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
    history_backfill_tx: mpsc::Sender<usize>,
    history_backfill_rx: mpsc::Receiver<usize>,
    auto_vibe_cancel: Option<CancellationToken>,
    auto_vibe_req_gen: u64,
    auto_vibe_seed_id: Option<u64>,
    auto_vibe_loading: bool,
    auto_vibe_play_on_arrival: bool,
    was_playing_last_frame: bool,
    last_playing_track_id: Option<u64>,
    seek_latch: SeekLatchState,
    ram: ProcessMemoryMb,
    last_ram_sample: Instant,
    last_history_gen: u64,
    gpu_adapter_name: String,
    media_controls: Option<MediaControls>,
    smtc_track_id: Option<u64>,
    smtc_status: SmtcPlaybackStatus,
    smtc_last_pos_ms: u64,
    smtc_last_sync: Instant,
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
        let appearance = config_path
            .as_deref()
            .map(AppearanceConfig::load)
            .unwrap_or_default();
        let sys_accent = read_windows_accent_color();
        let sys_light = read_windows_apps_use_light_theme();
        let theme_preset = ThemePreset::BongWarm;
        let wallpaper_path = None;
        let theme = BongTheme::from_appearance(&appearance, None, sys_accent, sys_light);
        let applied_zoom = appearance.ui_zoom;

        let artwork = ArtworkCache::new(sc.http_client().clone(), rt.handle().clone());
        let (search_tx, search_rx) = mpsc::channel();
        let (suggest_tx, suggest_rx) = mpsc::channel();
        let (history_backfill_tx, history_backfill_rx) = mpsc::channel();
        let now = Instant::now();
        let explore_state = ExploreState::default();

        Self {
            rt,
            db,
            sc,
            engine,
            theme,
            appearance,
            config_path,
            sys_accent,
            sys_light,
            window_visible: true,
            window_minimized: false,
            bg_drift_phase: 0.0,
            vinyl_angle_rad: 0.0,
            last_frame_at: now,
            applied_zoom,
            last_theme_accent: None,
            theme_preset,
            wallpaper_path,
            wallpaper_backdrop: WallpaperBackdrop::default(),
            mascot_slots: MascotSlots::default(),
            artwork,
            nav: NavDestination::Home,
            pending_scroll_reset: false,
            rail_expanded: true,
            rail_width: RAIL_EXPANDED_W,
            rail_anim_start: None,
            last_view_key: ViewKey {
                nav: NavDestination::Home,
                library_subtab: LibrarySubTab::History,
                explore_vibe: explore_state.selected_vibe_id,
                detail: DetailKindKey::None,
                search_gen: 0,
            },
            arrive_active: false,
            queue_drawer_open: false,
            queue_drawer_animating: false,
            now_playing_open: false,
            now_playing_animating: false,
            np_queue_open: true,
            np_transition: NowPlayingTransition::default(),
            toast: ToastState::default(),
            library_subtab: LibrarySubTab::History,
            search_bar: SearchBarState::default(),
            search_state: SearchState::default(),
            artist_page: None,
            artist_cancel: None,
            artist_req_gen: 0,
            explore_state,
            explore_cancel: None,
            home_recommendations: Vec::new(),
            home_recs_loading: false,
            home_recs_started: false,
            home_recs_cancel: None,
            liked_tracks,
            liked_ids,
            history,
            status_msg: "Sẵn sàng. Tìm kiếm bài hát hoặc dán link SoundCloud.".to_string(),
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
            auto_vibe_cancel: None,
            auto_vibe_req_gen: 0,
            auto_vibe_seed_id: None,
            auto_vibe_loading: false,
            auto_vibe_play_on_arrival: false,
            was_playing_last_frame: false,
            last_playing_track_id: None,
            seek_latch: SeekLatchState::default(),
            ram: read_process_memory_mb(),
            last_ram_sample: now,
            last_history_gen: 0,
            gpu_adapter_name,
            media_controls,
            smtc_track_id: None,
            smtc_status: SmtcPlaybackStatus::Stopped,
            smtc_last_pos_ms: 0,
            smtc_last_sync: now,
        }
    }

    fn current_view_key(&self) -> ViewKey {
        let detail = if self.nav == NavDestination::Artist {
            self.artist_page
                .as_ref()
                .map_or(DetailKindKey::None, |p| DetailKindKey::Artist(p.artist.id))
        } else {
            match &self.search_state.detail {
                None => DetailKindKey::None,
                Some(SearchDetailView::Playlist { playlist, .. }) => {
                    DetailKindKey::Playlist(playlist.id)
                }
            }
        };
        let search_gen = if self.nav == NavDestination::Search {
            self.search_state.request_gen
        } else {
            0
        };
        ViewKey {
            nav: self.nav,
            library_subtab: self.library_subtab,
            explore_vibe: self.explore_state.selected_vibe_id,
            detail,
            search_gen,
        }
    }

    pub fn set_window_visibility(&mut self, visible: bool, minimized: bool) {
        self.window_visible = visible;
        self.window_minimized = minimized;
    }

    pub fn sync_appearance(
        &mut self,
        ctx: &egui::Context,
        cover_accent: Option<egui::Color32>,
        force_update: bool,
    ) {
        if self.theme_preset == ThemePreset::LinuxRice {
            return;
        }
        if force_update || cover_accent != self.last_theme_accent {
            self.appearance.sanitize();
            self.last_theme_accent = cover_accent;
            self.theme = BongTheme::from_appearance(
                &self.appearance,
                cover_accent,
                self.sys_accent,
                self.sys_light,
            );
            self.theme.apply(ctx);
        }
        install_fonts(ctx, self.appearance.resolved_font());
        if (self.appearance.ui_zoom - self.applied_zoom).abs() > 0.001 {
            ctx.set_zoom_factor(self.appearance.ui_zoom);
            self.applied_zoom = self.appearance.ui_zoom;
        }
        if force_update {
            if let Some(ref path) = self.config_path {
                self.appearance.save(path);
            }
            ctx.request_repaint();
        }
    }

    pub fn has_active_animation(&self) -> bool {
        self.arrive_active
            || self.rail_anim_start.is_some()
            || self.queue_drawer_animating
            || self.now_playing_animating
    }

    fn refresh_liked(&mut self) {
        match self.db.list_liked_tracks() {
            Ok(tracks) => {
                self.liked_ids = tracks.iter().map(|t| t.id).collect();
                self.liked_tracks = tracks;
            }
            Err(err) => self.error_msg = Some(format!("Không tải được bài đã thích: {err}")),
        }
    }

    fn refresh_history(&mut self) {
        match self.db.list_play_history(50) {
            Ok(entries) => self.history = entries,
            Err(err) => self.error_msg = Some(format!("Không tải được lịch sử: {err}")),
        }
    }

    fn maybe_start_history_backfill(&mut self, ctx: &egui::Context) {
        if self.history_backfill_started {
            return;
        }
        self.history_backfill_started = true;
        let missing_ids = self.db.list_history_ids_missing_metadata(50).unwrap_or_default();
        if missing_ids.is_empty() {
            return;
        }
        let cancel = CancellationToken::new();
        let sc = self.sc.clone();
        let db = self.db.clone();
        let tx = self.history_backfill_tx.clone();
        let ctx_bg = ctx.clone();
        self.rt.spawn(async move {
            match sc.fetch_tracks_by_ids(&missing_ids, &cancel).await {
                Ok(tracks) if !tracks.is_empty() => {
                    let db_res =
                        tokio::task::spawn_blocking(move || db.backfill_history_metadata(&tracks))
                            .await;
                    match db_res {
                        Ok(Ok(updated)) if updated > 0 => {
                            let _ = tx.send(updated);
                            ctx_bg.request_repaint();
                        }
                        Ok(Ok(_)) => {}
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

    fn maybe_start_home_recommendations(&mut self, ctx: &egui::Context) {
        if self.home_recs_started || self.home_recs_loading || self.history.is_empty() {
            return;
        }
        self.home_recs_started = true;
        self.home_recs_loading = true;

        let mut seeds = Vec::with_capacity(2);
        let mut seen = HashSet::new();
        for entry in &self.history {
            if seen.insert(entry.track_id) {
                seeds.push(entry.track_id);
                if seeds.len() == 2 {
                    break;
                }
            }
        }

        if let Some(prev) = self.home_recs_cancel.take() {
            prev.cancel();
        }
        let cancel = CancellationToken::new();
        self.home_recs_cancel = Some(cancel.clone());

        let sc = self.sc.clone();
        let tx = self.search_tx.clone();
        let repaint_ctx = ctx.clone();

        self.rt.spawn(async move {
            let outcome = match sc.fetch_home_recommendations(&seeds, 18, &cancel).await {
                Ok(tracks) => SearchOutcome::HomeRecommendations { tracks },
                Err(ScError::Cancelled) => return,
                Err(err) => SearchOutcome::HomeRecommendationsError(err.to_string()),
            };
            let _ = tx.send(outcome);
            repaint_ctx.request_repaint();
        });
    }

    fn select_explore_vibe(&mut self, ctx: &egui::Context, vibe_id: &'static str) {
        self.explore_state.selected_vibe_id = vibe_id;
        self.explore_state.error_msg = None;

        if self.explore_state.tracks_by_vibe.contains_key(vibe_id) {
            self.explore_state.loading_vibe = None;
            return;
        }

        let vibe = EXPLORE_VIBES
            .iter()
            .find(|v| v.id == vibe_id)
            .unwrap_or(&EXPLORE_VIBES[0]);
        let target_id = vibe.id;
        let query = vibe.query;

        if let Some(prev) = self.explore_cancel.take() {
            prev.cancel();
        }
        let cancel = CancellationToken::new();
        self.explore_cancel = Some(cancel.clone());
        self.explore_state.loading_vibe = Some(target_id);

        let sc = self.sc.clone();
        let tx = self.search_tx.clone();
        let repaint_ctx = ctx.clone();

        self.rt.spawn(async move {
            let outcome = match sc.fetch_vibe_tracks(query, 24, &cancel).await {
                Ok(tracks) => SearchOutcome::ExploreVibeTracks {
                    vibe_id: target_id,
                    tracks,
                },
                Err(ScError::Cancelled) => return,
                Err(err) => SearchOutcome::ExploreVibeError {
                    vibe_id: target_id,
                    message: err.to_string(),
                },
            };
            let _ = tx.send(outcome);
            repaint_ctx.request_repaint();
        });
    }

    fn toggle_like_track_with_toast(&mut self, track: &Track, show_toast: bool) {
        let was_liked = self.liked_ids.contains(&track.id);
        match self.db.toggle_like(track) {
            Ok(now_liked) => {
                if now_liked {
                    self.liked_ids.insert(track.id);
                } else {
                    self.liked_ids.remove(&track.id);
                }
                self.refresh_liked();
                if show_toast {
                    let msg = if now_liked {
                        format!("Đã thích \"{}\"", track.title)
                    } else {
                        "Đã bỏ khỏi bài hát đã thích".to_string()
                    };
                    self.toast.show(
                        msg,
                        Some(ToastUndoAction::RestoreLike {
                            track: track.clone(),
                            was_liked,
                        }),
                        Instant::now(),
                    );
                }
            }
            Err(err) => self.error_msg = Some(format!("Không cập nhật được thích: {err}")),
        }
    }

    #[cfg(test)]
    fn apply_theme_preset(&mut self, ctx: &egui::Context, preset: ThemePreset) {
        self.theme_preset = preset;
        let _ = self.db.set_setting("theme_preset", preset.as_str());
        if preset == ThemePreset::LinuxRice {
            let seed = self
                .wallpaper_backdrop
                .ensure_loaded(ctx, self.wallpaper_path.as_deref());
            self.theme = BongTheme::linux_rice_from_seed(seed);
        } else {
            self.wallpaper_backdrop.clear();
            self.theme = BongTheme::from_preset(preset);
        }
        self.theme.apply(ctx);
        ctx.request_repaint();
    }

    fn open_artist_page_by_summary(&mut self, ctx: &egui::Context, artist: ArtistSummary) {
        let previous_nav = if self.nav == NavDestination::Artist {
            self.artist_page
                .as_ref()
                .map_or(NavDestination::Home, |p| p.previous_nav)
        } else {
            self.nav
        };
        self.artist_req_gen = self.artist_req_gen.wrapping_add(1);
        let gen_id = self.artist_req_gen;

        if let Some(prev) = self.artist_cancel.take() {
            prev.cancel();
        }
        let cancel = CancellationToken::new();
        self.artist_cancel = Some(cancel.clone());

        self.artist_page = Some(ArtistPageState {
            previous_nav,
            artist: artist.clone(),
            tracks: Vec::new(),
            is_loading: true,
            error_msg: None,
            request_gen: gen_id,
        });
        self.nav = NavDestination::Artist;
        self.now_playing_open = false;
        self.pending_scroll_reset = true;

        let sc = self.sc.clone();
        let tx = self.search_tx.clone();
        let repaint_ctx = ctx.clone();

        self.rt.spawn(async move {
            let outcome = match sc.fetch_user_tracks(artist.id, 50, &cancel).await {
                Ok(tracks) => SearchOutcome::ArtistPageLoaded {
                    gen_id,
                    artist,
                    tracks,
                },
                Err(ScError::Cancelled) => return,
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
            self.open_artist_page_by_summary(ctx, existing);
            return;
        }

        let previous_nav = if self.nav == NavDestination::Artist {
            self.artist_page
                .as_ref()
                .map_or(NavDestination::Home, |p| p.previous_nav)
        } else {
            self.nav
        };
        self.artist_req_gen = self.artist_req_gen.wrapping_add(1);
        let gen_id = self.artist_req_gen;

        if let Some(prev) = self.artist_cancel.take() {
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
            previous_nav,
            artist: placeholder,
            tracks: Vec::new(),
            is_loading: true,
            error_msg: None,
            request_gen: gen_id,
        });
        self.nav = NavDestination::Artist;
        self.now_playing_open = false;
        self.pending_scroll_reset = true;

        let sc = self.sc.clone();
        let tx = self.search_tx.clone();
        let repaint_ctx = ctx.clone();

        self.rt.spawn(async move {
            let outcome = resolve_artist_and_tracks(&sc, &trimmed, profile_url.as_deref(), &cancel)
                .await
                .map(|(artist, tracks)| SearchOutcome::ArtistPageLoaded {
                    gen_id,
                    artist,
                    tracks,
                });
            match outcome {
                Ok(msg) => {
                    let _ = tx.send(msg);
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

    fn submit_query(&mut self, ctx: &egui::Context, raw_query: &str, auto_play_first: bool) {
        let query = raw_query.trim().to_string();
        if query.is_empty() {
            return;
        }
        self.search_bar.query_input = query.clone();
        self.search_bar.suggestions_open = false;
        self.search_bar.suggestion_selected = None;
        self.search_bar.pending_suggest_query = None;
        if let Some(prev_sug) = self.suggest_cancel.take() {
            prev_sug.cancel();
        }

        if let Some(prev) = self.search_cancel.take() {
            prev.cancel();
        }
        let gen_id = self.search_state.start_new_query(&query);
        self.error_msg = None;
        self.nav = NavDestination::Search;
        self.now_playing_open = false;
        self.pending_scroll_reset = true;

        let cancel = CancellationToken::new();
        self.search_cancel = Some(cancel.clone());
        self.is_searching = true;

        let sc = self.sc.clone();
        let tx = self.search_tx.clone();
        let repaint_ctx = ctx.clone();

        if looks_like_soundcloud_url(&query) {
            self.status_msg = "Đang giải mã link SoundCloud...".to_string();
            self.rt.spawn(async move {
                let outcome = match sc.resolve_url(&query, &cancel).await {
                    Ok(ResolvedResource::Track(track)) => SearchOutcome::UnifiedSearch {
                        gen_id,
                        query,
                        status: format!("Đã tải bài: {} — {}", track.artist, track.title),
                        results: UnifiedSearchResults {
                            top_track: Some(track.clone()),
                            tracks: vec![track],
                            artists: Vec::new(),
                            playlists: Vec::new(),
                        },
                        auto_play_first,
                    },
                    Ok(ResolvedResource::Playlist {
                        id,
                        title,
                        creator,
                        tracks,
                    }) => {
                        let top_track = tracks.first().cloned();
                        let playlists = vec![PlaylistSummary {
                            id,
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
                                "Playlist \"{title}\" • {creator} ({} bài)",
                                tracks.len()
                            ),
                            results: UnifiedSearchResults {
                                top_track,
                                tracks,
                                artists: Vec::new(),
                                playlists,
                            },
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
                            status: format!("Nghệ sĩ \"{username}\" ({} bài)", tracks.len()),
                            results: UnifiedSearchResults {
                                top_track,
                                tracks,
                                artists,
                                playlists: Vec::new(),
                            },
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
            self.status_msg = format!("Đang tìm \"{query}\"...");
            self.rt.spawn(async move {
                let outcome = match sc.search_all(&query, &cancel).await {
                    Ok(results) => {
                        let status = format!(
                            "\"{query}\": {} bài hát • {} nghệ sĩ • {} playlist",
                            results.tracks.len(),
                            results.artists.len(),
                            results.playlists.len()
                        );
                        SearchOutcome::UnifiedSearch {
                            gen_id,
                            query,
                            results,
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

    fn spawn_playlist_tracks_fetch(&mut self, ctx: &egui::Context, playlist_id: u64, gen_id: u64) {
        if let Some(prev) = self.search_cancel.take() {
            prev.cancel();
        }
        let cancel = CancellationToken::new();
        self.search_cancel = Some(cancel.clone());
        self.is_searching = true;
        self.error_msg = None;

        let sc = self.sc.clone();
        let tx = self.search_tx.clone();
        let repaint_ctx = ctx.clone();

        self.rt.spawn(async move {
            let outcome = match sc.fetch_playlist_tracks(playlist_id, &cancel).await {
                Ok(tracks) => SearchOutcome::PlaylistTracks {
                    gen_id,
                    playlist_id,
                    tracks,
                },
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

        let sc = self.sc.clone();
        let tx = self.search_tx.clone();
        let ctx_clone = ctx.clone();
        self.rt.spawn(async move {
            match sc.fetch_related_tracks(seed_id, 15, &cancel).await {
                Ok(tracks) if !cancel.is_cancelled() => {
                    let _ = tx.send(SearchOutcome::AutoVibeRefill {
                        gen_id,
                        seed_id,
                        tracks,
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
        self.seek_latch.clear();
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
        let Some(ref typed_at) = self.search_bar.last_typed_at else {
            return;
        };
        if typed_at.elapsed() < Duration::from_millis(SEARCH_DEBOUNCE_MS) {
            return;
        }
        let Some(query) = self.search_bar.pending_suggest_query.take() else {
            return;
        };
        self.search_bar.last_typed_at = None;

        if query.trim().len() < 2 || looks_like_soundcloud_url(&query) {
            return;
        }

        if let Some(prev) = self.suggest_cancel.take() {
            prev.cancel();
        }
        self.search_bar.suggest_gen = self.search_bar.suggest_gen.wrapping_add(1);
        let gen_id = self.search_bar.suggest_gen;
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
                    status,
                    auto_play_first,
                } => {
                    if gen_id != self.search_state.request_gen {
                        continue;
                    }
                    self.is_searching = false;
                    self.status_msg = status;
                    self.search_state.last_query = query;
                    if auto_play_first && !results.tracks.is_empty() {
                        self.engine.set_queue_and_play(results.tracks.clone(), 0);
                    }
                    self.search_state.results = results;
                }
                SearchOutcome::ArtistPageLoaded {
                    gen_id,
                    artist,
                    tracks,
                } => {
                    if let Some(page) = self.artist_page.as_mut() {
                        if page.request_gen == gen_id {
                            page.artist = artist;
                            page.tracks = tracks;
                            page.is_loading = false;
                            page.error_msg = None;
                        }
                    }
                }
                SearchOutcome::ArtistPageError { gen_id, message } => {
                    if let Some(page) = self.artist_page.as_mut() {
                        if page.request_gen == gen_id {
                            page.is_loading = false;
                            page.error_msg = Some(message);
                        }
                    }
                }
                SearchOutcome::PlaylistTracks {
                    gen_id,
                    playlist_id,
                    tracks,
                } => {
                    if gen_id != self.search_state.request_gen {
                        continue;
                    }
                    self.is_searching = false;
                    if let Some(SearchDetailView::Playlist {
                        playlist,
                        tracks: dst,
                        is_loading,
                    }) = self.search_state.detail.as_mut()
                    {
                        if playlist.id == playlist_id {
                            *dst = tracks;
                            *is_loading = false;
                        }
                    }
                }
                SearchOutcome::HomeRecommendations { tracks } => {
                    self.home_recs_loading = false;
                    self.home_recommendations = tracks;
                }
                SearchOutcome::HomeRecommendationsError(err) => {
                    self.home_recs_loading = false;
                    tracing::debug!("Home recommendations unavailable: {err}");
                }
                SearchOutcome::ExploreVibeTracks { vibe_id, tracks } => {
                    if self.explore_state.loading_vibe == Some(vibe_id) {
                        self.explore_state.loading_vibe = None;
                    }
                    self.explore_state.tracks_by_vibe.insert(vibe_id, tracks);
                }
                SearchOutcome::ExploreVibeError { vibe_id, message } => {
                    if self.explore_state.loading_vibe == Some(vibe_id) {
                        self.explore_state.loading_vibe = None;
                    }
                    if self.explore_state.selected_vibe_id == vibe_id {
                        self.explore_state.error_msg = Some(message);
                    }
                }
                SearchOutcome::AutoVibeRefill {
                    gen_id,
                    seed_id,
                    tracks,
                } => {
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
                    let recent_ids: HashSet<u64> =
                        self.history.iter().take(50).map(|e| e.track_id).collect();

                    let mut seen = existing_ids.clone();
                    let mut fresh_tracks: Vec<Track> = tracks
                        .iter()
                        .filter(|t| !recent_ids.contains(&t.id) && seen.insert(t.id))
                        .cloned()
                        .collect();
                    if fresh_tracks.is_empty() {
                        let mut fallback_seen = existing_ids;
                        fresh_tracks = tracks
                            .into_iter()
                            .filter(|t| fallback_seen.insert(t.id))
                            .collect();
                    }

                    if fresh_tracks.is_empty() {
                        continue;
                    }

                    let track_ended = !snap.is_playing
                        && !snap.is_buffering
                        && snap.loading_track.is_none()
                        && snap.duration_ms > 0
                        && snap.position_ms + 1_500 >= snap.duration_ms;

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
                SearchOutcome::Error { gen_id, message } => {
                    if gen_id != self.search_state.request_gen {
                        continue;
                    }
                    self.is_searching = false;
                    self.error_msg = Some(message);
                    self.status_msg = "Yêu cầu thất bại.".to_string();
                    if let Some(SearchDetailView::Playlist { is_loading, .. }) =
                        self.search_state.detail.as_mut()
                    {
                        *is_loading = false;
                    }
                }
            }
        }

        while let Ok(sug) = self.suggest_rx.try_recv() {
            if sug.gen_id != self.search_bar.suggest_gen {
                continue;
            }
            let query_ready = self.search_bar.query_input.trim().len() >= 2;
            self.search_bar.suggestions_open = query_ready && !sug.suggestions.is_empty();
            self.search_bar.suggestions = sug.suggestions;
            self.search_bar.suggestion_selected = None;
        }

        while let Ok(updated) = self.history_backfill_rx.try_recv() {
            if updated > 0 {
                self.refresh_history();
            }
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
            self.seek_latch.clear();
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
            self.seek_latch.last_seek_prefetch = None;
            self.seek_latch.pending_key_seek = None;
            self.engine.seek(target_ms);
        } else if let Some(preview) = actions.seek_preview_ms {
            let now = Instant::now();
            let should_prefetch = match self.seek_latch.last_seek_prefetch {
                None => true,
                Some((last_ms, last_at)) => {
                    now.saturating_duration_since(last_at) >= Duration::from_millis(60)
                        && last_ms.abs_diff(preview) >= 250
                }
            };
            if should_prefetch {
                self.seek_latch.last_seek_prefetch = Some((preview, now));
                self.engine.prefetch_seek_target(preview);
            }
        }
        if let Some(vol) = actions.set_volume {
            self.engine.set_volume(vol);
        }
        if let Some(track) = actions.toggle_like_track {
            self.toggle_like_track_with_toast(&track, true);
        }
        if let Some((artist_name, permalink)) = actions.open_artist {
            self.open_artist_page_by_name(ctx, artist_name, permalink);
        }
        if actions.toggle_queue_drawer {
            if self.now_playing_open {
                self.np_queue_open = !self.np_queue_open;
            } else {
                self.queue_drawer_open = !self.queue_drawer_open;
            }
            ctx.request_repaint();
        }
        if actions.toggle_now_playing {
            self.now_playing_open = !self.now_playing_open;
            if self.now_playing_open {
                self.queue_drawer_open = false;
                self.search_bar.suggestions_open = false;
                crate::ui::track_row::close_active_row_menu(ctx);
                ctx.memory_mut(|m| {
                    if let Some(focused) = m.focused() {
                        m.surrender_focus(focused);
                    }
                });
            }
            ctx.request_repaint();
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
            self.seek_latch.clear();
            self.engine.prev();
        }
        if actions.next {
            self.advance_next_or_auto_vibe(ctx, state);
        }
        let mut queue_mutated = false;

        if let Some((tracks, idx)) = actions.set_queue_and_play {
            self.cancel_auto_vibe_refill();
            self.engine.set_queue_and_play(tracks, idx);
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
            self.toast
                .show(format!("Sẽ phát tiếp theo: \"{title}\""), None, Instant::now());
            queue_mutated = true;
        }
        if let Some(track) = actions.enqueue {
            let title = track.title.clone();
            self.engine.enqueue(track);
            self.toast
                .show(format!("Đã thêm vào hàng đợi: \"{title}\""), None, Instant::now());
            queue_mutated = true;
        }
        if let Some(url) = actions.copy_url {
            ctx.copy_text(url);
            self.toast
                .show("Đã sao chép liên kết SoundCloud", None, Instant::now());
        }
        if let Some(track) = actions.toggle_like {
            self.toggle_like_track_with_toast(&track, true);
            queue_mutated = true;
        }
        if let Some(idx) = actions.play_queue_index {
            self.engine.play_queue_index(idx);
            queue_mutated = true;
        }
        if let Some(idx) = actions.remove_queue_index {
            self.engine.remove_from_queue(idx);
            queue_mutated = true;
        }
        if actions.clear_queue {
            self.engine.clear_queue();
            if state.auto_radio_enabled {
                if let Some(seed) = state.loading_track.as_ref().or(state.active_track.as_ref()) {
                    if state.is_playing || state.is_buffering || state.loading_track.is_some() {
                        self.spawn_auto_vibe_refill(ctx, seed, false);
                    }
                }
            }
            queue_mutated = true;
        }
        if let Some(entry) = actions.play_history_entry {
            if let Some(q_idx) = state.queue.iter().position(|t| t.id == entry.track_id) {
                self.engine.play_queue_index(q_idx);
                queue_mutated = true;
            } else if !entry.transcodings.is_empty() {
                self.engine.play_track_now(entry.to_track());
                queue_mutated = true;
            } else if let Some(track) = self
                .liked_tracks
                .iter()
                .chain(self.search_state.results.tracks.iter())
                .chain(self.home_recommendations.iter())
                .find(|t| t.id == entry.track_id)
                .cloned()
            {
                self.engine.play_track_now(track);
                queue_mutated = true;
            } else if !entry.permalink_url.is_empty() {
                self.spawn_background_resolve_and_play(ctx, &entry.permalink_url);
            }
        }
        if actions.refresh_history {
            self.refresh_history();
        }
        if let Some(sub) = actions.switch_library_subtab {
            self.library_subtab = sub;
            self.now_playing_open = false;
            self.pending_scroll_reset = true;
            match sub {
                LibrarySubTab::Liked => self.refresh_liked(),
                LibrarySubTab::History => self.refresh_history(),
            }
        }
        if let Some(vibe_id) = actions.select_explore_vibe {
            self.select_explore_vibe(ctx, vibe_id);
            self.now_playing_open = false;
            self.pending_scroll_reset = true;
            ctx.request_repaint();
        }
        if actions.clear_error {
            self.error_msg = None;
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
                if !Self::has_queued_next_track(state)
                    && (state.is_playing || state.is_buffering || state.loading_track.is_some())
                {
                    if let Some(seed) = state.loading_track.as_ref().or(state.active_track.as_ref())
                    {
                        self.spawn_auto_vibe_refill(ctx, seed, false);
                    }
                }
            } else {
                self.cancel_auto_vibe_refill();
            }
            queue_mutated = true;
        }
        if actions.go_search {
            self.now_playing_open = false;
            self.search_bar.focus_requested = true;
            ctx.request_repaint();
        }
        if let Some(artist) = actions.open_artist_detail {
            self.open_artist_page_by_summary(ctx, artist);
        }
        if let Some((artist_name, permalink)) = actions.open_artist_by_name {
            self.open_artist_page_by_name(ctx, artist_name, permalink);
        }
        if let Some(playlist) = actions.open_playlist_detail {
            self.now_playing_open = false;
            let playlist_id = playlist.id;
            let gen_id = self.search_state.open_playlist(playlist);
            self.spawn_playlist_tracks_fetch(ctx, playlist_id, gen_id);
            ctx.request_repaint();
        }
        if actions.close_search_detail {
            let _ = self.search_state.close_detail();
            if let Some(prev) = self.search_cancel.take() {
                prev.cancel();
            }
            self.is_searching = false;
            self.pending_scroll_reset = true;
            ctx.request_repaint();
        }
        if actions.close_artist_page {
            if let Some(prev) = self.artist_cancel.take() {
                prev.cancel();
            }
            let target = self
                .artist_page
                .as_ref()
                .map_or(NavDestination::Home, |p| p.previous_nav);
            self.nav = target;
            self.pending_scroll_reset = true;
            ctx.request_repaint();
        }

        if queue_mutated {
            ctx.request_repaint();
        }
    }

    fn handle_keyboard_shortcuts(&mut self, ctx: &egui::Context, state: &AudioState) {
        if !ctx.wants_keyboard_input()
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            if self.queue_drawer_open && !self.now_playing_open {
                self.queue_drawer_open = false;
                ctx.request_repaint();
            } else if self.now_playing_open {
                self.now_playing_open = false;
                ctx.request_repaint();
            }
        }

        for action in consume_shortcut_actions(ctx) {
            match action {
                ShortcutAction::FocusSearch => {
                    self.now_playing_open = false;
                    self.search_bar.focus_requested = true;
                    ctx.request_repaint();
                }
                ShortcutAction::TogglePause => {
                    self.was_playing_last_frame = false;
                    self.engine.toggle_pause();
                }
                ShortcutAction::SeekBackward => {
                    if state.active_track.is_some() {
                        let base_ms = self
                            .seek_latch
                            .seek_drag_ms
                            .or_else(|| self.seek_latch.pending_key_seek.map(|(ms, _)| ms))
                            .or_else(|| self.seek_latch.pending_seek.map(|(ms, _)| ms))
                            .unwrap_or(state.position_ms);
                        let target = base_ms.saturating_sub(SHORTCUT_SEEK_STEP_MS);
                        let now = Instant::now();
                        self.seek_latch.seek_drag_ms = None;
                        self.seek_latch.pending_seek = Some((target, now));
                        self.seek_latch.pending_seek_gen = state.generation_id.saturating_add(1);
                        self.seek_latch.pending_key_seek = Some((target, now));
                        self.engine.prefetch_seek_target(target);
                    }
                }
                ShortcutAction::SeekForward => {
                    if state.active_track.is_some() {
                        let base_ms = self
                            .seek_latch
                            .seek_drag_ms
                            .or_else(|| self.seek_latch.pending_key_seek.map(|(ms, _)| ms))
                            .or_else(|| self.seek_latch.pending_seek.map(|(ms, _)| ms))
                            .unwrap_or(state.position_ms);
                        let next_ms = base_ms.saturating_add(SHORTCUT_SEEK_STEP_MS);
                        let clamped = if state.duration_ms > 0 {
                            next_ms.min(state.duration_ms)
                        } else {
                            next_ms
                        };
                        let now = Instant::now();
                        self.seek_latch.seek_drag_ms = None;
                        self.seek_latch.pending_seek = Some((clamped, now));
                        self.seek_latch.pending_seek_gen = state.generation_id.saturating_add(1);
                        self.seek_latch.pending_key_seek = Some((clamped, now));
                        self.engine.prefetch_seek_target(clamped);
                    }
                }
                ShortcutAction::PreviousTrack => {
                    self.seek_latch.clear();
                    self.engine.prev();
                }
                ShortcutAction::NextTrack => {
                    self.advance_next_or_auto_vibe(ctx, state);
                }
                ShortcutAction::VolumeUp => {
                    self.engine
                        .set_volume((state.volume + SHORTCUT_VOLUME_STEP).clamp(0.0, 1.0));
                }
                ShortcutAction::VolumeDown => {
                    self.engine
                        .set_volume((state.volume - SHORTCUT_VOLUME_STEP).clamp(0.0, 1.0));
                }
                ShortcutAction::ZoomIn => {
                    self.appearance.ui_zoom = (self.appearance.ui_zoom + 0.05).clamp(0.8, 1.5);
                    self.sync_appearance(ctx, self.last_theme_accent, true);
                }
                ShortcutAction::ZoomOut => {
                    self.appearance.ui_zoom = (self.appearance.ui_zoom - 0.05).clamp(0.8, 1.5);
                    self.sync_appearance(ctx, self.last_theme_accent, true);
                }
                ShortcutAction::ZoomReset => {
                    self.appearance.ui_zoom = 1.0;
                    self.sync_appearance(ctx, self.last_theme_accent, true);
                }
            }
        }
    }

    fn sync_smtc(&mut self, state: &AudioState) {
        let Some(ref mut controls) = self.media_controls else {
            return;
        };

        let cur_track_id = state.active_track.as_ref().map(|t| t.id);
        let track_changed = cur_track_id != self.smtc_track_id;
        if track_changed {
            self.smtc_track_id = cur_track_id;
            if let Some(ref track) = state.active_track {
                let duration =
                    (track.duration_ms > 0).then(|| Duration::from_millis(track.duration_ms));
                let _ = controls.set_metadata(MediaMetadata {
                    title: Some(&track.title),
                    artist: Some(&track.artist),
                    album: None,
                    duration,
                    cover_url: track.artwork_url.as_deref(),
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

        if track_changed || desired_status != self.smtc_status || pos_jumped {
            self.smtc_status = desired_status;
            self.smtc_last_pos_ms = state.position_ms;
            self.smtc_last_sync = Instant::now();

            let progress = Some(MediaPosition(Duration::from_millis(state.position_ms)));
            let playback = match desired_status {
                SmtcPlaybackStatus::Stopped => MediaPlayback::Stopped,
                SmtcPlaybackStatus::Playing => MediaPlayback::Playing { progress },
                SmtcPlaybackStatus::Paused => MediaPlayback::Paused { progress },
            };
            let _ = controls.set_playback(playback);
        }
    }

    /// Runs one egui UI frame and returns `(window_actions, optional_next_repaint_delay)`.
    /// Returns `None` for the repaint delay when paused and idle (0 Hz).
    pub fn update(
        &mut self,
        ctx: &egui::Context,
        window_maximized: bool,
    ) -> (WindowActions, Option<Duration>) {
        let now = Instant::now();
        let dt = now
            .saturating_duration_since(self.last_frame_at)
            .as_secs_f32()
            .clamp(0.0, 0.1);
        self.last_frame_at = now;

        arrive::begin_frame(ctx);
        self.maybe_start_history_backfill(ctx);
        self.maybe_start_home_recommendations(ctx);
        self.poll_async_results();
        self.artwork.poll(ctx);
        self.maybe_spawn_autocomplete(ctx);

        if self.nav == NavDestination::Settings
            && self.last_ram_sample.elapsed() >= Duration::from_secs(2)
        {
            self.ram = read_process_memory_mb();
            self.last_ram_sample = now;
        }

        if self.theme_preset == ThemePreset::LinuxRice {
            let had_tex = self.wallpaper_backdrop.has_texture();
            let seed = self
                .wallpaper_backdrop
                .ensure_loaded(ctx, self.wallpaper_path.as_deref());
            if !had_tex {
                self.theme = BongTheme::linux_rice_from_seed(seed);
                self.theme.apply(ctx);
            }
            self.wallpaper_backdrop.paint(ctx);
        } else if self.wallpaper_backdrop.has_texture() {
            self.wallpaper_backdrop.clear();
        }

        let mut state = self.engine.snapshot();
        self.handle_keyboard_shortcuts(ctx, &state);
        if let Some((target_ms, last_key_at)) = self.seek_latch.pending_key_seek {
            if last_key_at.elapsed() >= KEY_SEEK_COALESCE_WINDOW {
                self.seek_latch.pending_key_seek = None;
                self.engine.seek(target_ms);
            }
        }
        state = self.engine.snapshot();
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
        self.sync_smtc(&state);

        if state.generation_id != self.last_history_gen && state.active_track.is_some() {
            self.last_history_gen = state.generation_id;
            self.refresh_history();
            if self.home_recommendations.is_empty() {
                self.home_recs_started = false;
            }
        }

        let ambient_accent = (state.active_track.is_some() || state.loading_track.is_some())
            .then_some(self.np_transition.last_accent)
            .flatten();
        self.sync_appearance(ctx, ambient_accent, false);


        let bg_drift_active = self.theme_preset != ThemePreset::LinuxRice
            && should_animate_bg(BgAnimGuardInput {
                anim_bg: self.theme.anim_bg,
                flat_bg: self.theme.flat_bg,
                ambient_cover_sync: self.theme.classic.ambient_cover_sync
                    && (self.theme.sync_page_bg
                        || self.now_playing_open
                        || self.theme.classic.cover_on_pages(self.theme.flat_bg)),
                bg_speed: self.theme.bg_speed,
                is_playing: state.is_playing,
                has_track: state.active_track.is_some(),
                window_visible: self.window_visible,
                window_minimized: self.window_minimized,
            });
        if bg_drift_active {
            self.bg_drift_phase =
                (self.bg_drift_phase + dt * 0.45 * self.theme.bg_speed) % std::f32::consts::TAU;
        }

        let vinyl_spin_active = self.now_playing_open
            && self.theme.classic.cover_shape == CoverShape::SpinningRecord
            && state.is_playing
            && state.active_track.is_some()
            && self.window_visible
            && !self.window_minimized;
        if vinyl_spin_active {
            self.vinyl_angle_rad =
                (self.vinyl_angle_rad + dt * (std::f32::consts::TAU / 60.0)) % std::f32::consts::TAU;
        }

        // Clarity mini vinyl disc: angle lives in egui memory, advanced only while playing and visible.
        let disc_spin_active = crate::ui::preset::should_spin_disc(
            self.theme.classic.disc_secs,
            state.is_playing,
            state.active_track.is_some(),
            self.window_visible,
            self.window_minimized,
        );
        if let (true, Some(secs)) = (disc_spin_active, self.theme.classic.disc_secs) {
            let id = egui::Id::new(crate::ui::player_bar::DISC_ANGLE_KEY);
            let a: f32 = ctx.data(|d| d.get_temp(id)).unwrap_or(0.0);
            let next = (a + dt * (std::f32::consts::TAU / secs.max(1.0))) % std::f32::consts::TAU;
            ctx.data_mut(|d| d.insert_temp(id, next));
        }

        if self.theme_preset != ThemePreset::LinuxRice {
            let cover_url = state
                .active_track
                .as_ref()
                .or(state.loading_track.as_ref())
                .and_then(|t| t.artwork_url.clone());
            let backdrop = if self.theme.classic.cover_on_pages(self.theme.flat_bg) {
                if let Some(u) = cover_url.as_deref() {
                    let _ = self.artwork.get_or_request(ctx, u);
                }
                self.artwork.backdrop_texture(
                    ctx,
                    cover_url.as_deref(),
                    self.theme.classic.bg_saturation,
                )
            } else {
                None
            };
            crate::ui::shell::paint_ambient_backdrop_ex(
                ctx,
                &self.theme,
                ambient_accent,
                self.bg_drift_phase,
                backdrop,
            );
        }

        let mut win_actions = WindowActions::default();
        self.mascot_slots = MascotSlots::default();

        // 1) Render Player Bar FIRST: floating pill uses ONLY `Order::Foreground` `Area` (zero
        // docked `TopBottomPanel`), while docked bars reserve a bottom panel.
        let bar_reserve_h = self.theme.player_bar_reserve_height();
        let queue_btn_active = if self.now_playing_open {
            self.np_queue_open
        } else {
            self.queue_drawer_open
        };
        let player_actions = if self.theme.classic.player_bar_floating {
            let float_rect = compute_floating_bar_rect(ctx.screen_rect(), &self.theme.classic);
            egui::Area::new(egui::Id::new("bong_player_bar_layer"))
                .order(egui::Order::Foreground)
                .fixed_pos(float_rect.min)
                .default_size(float_rect.size())
                .constrain(false)
                .fade_in(false)
                .show(ctx, |ui| {
                    ui.set_min_size(float_rect.size());
                    ui.set_max_size(float_rect.size());
                    render_player_bar(
                        ui,
                        &self.theme,
                        &state,
                        &self.liked_ids,
                        &mut self.artwork,
                        queue_btn_active,
                        self.now_playing_open,
                        self.rail_width,
                        &mut self.mascot_slots,
                        &mut self.seek_latch,
                    )
                })
                .inner
        } else {
            let bar_panel_rect = egui::TopBottomPanel::bottom("bong_player_bar")
                .exact_height(bar_reserve_h)
                .show_separator_line(false)
                .frame(egui::Frame::NONE)
                .show(ctx, |_| {})
                .response
                .rect;
            egui::Area::new(egui::Id::new("bong_player_bar_layer"))
                .order(egui::Order::Foreground)
                .fixed_pos(bar_panel_rect.min)
                .constrain(false)
                .fade_in(false)
                .show(ctx, |ui| {
                    ui.set_max_size(egui::vec2(ctx.screen_rect().width(), bar_reserve_h));
                    render_player_bar(
                        ui,
                        &self.theme,
                        &state,
                        &self.liked_ids,
                        &mut self.artwork,
                        queue_btn_active,
                        self.now_playing_open,
                        self.rail_width,
                        &mut self.mascot_slots,
                        &mut self.seek_latch,
                    )
                })
                .inner
        };
        self.apply_player_actions(ctx, &state, player_actions);

        // 2) Render full-height Side Queue Drawer BEFORE Nav Rail and CentralPanel so it
        // spans continuously from `y = 0.0` (`screen.top()`) down to the bottom/docked bar.
        let drawer_bottom_reserve = if self.theme.classic.player_bar_floating {
            0.0
        } else {
            bar_reserve_h
        };
        let side_queue_open = self.queue_drawer_open && !self.now_playing_open;
        let (queue_actions, queue_close, queue_anim) = render_queue_drawer(
            ctx,
            &self.theme,
            &state,
            &mut self.artwork,
            side_queue_open,
            drawer_bottom_reserve,
            &mut win_actions,
        );
        self.queue_drawer_animating = queue_anim;
        if queue_close {
            self.queue_drawer_open = false;
            ctx.request_repaint();
        }
        self.apply_views_actions(ctx, &state, queue_actions);

        // 3) Full-bleed Sidebar (`y = 0.0`) with `≡ Bông` header and bottom-pinned `Cài đặt`.
        let prev_rail_expanded = self.rail_expanded;
        let (nav_switched, go_home) = render_nav_rail(
            ctx,
            &self.theme,
            self.rail_width,
            &mut self.rail_expanded,
            &mut self.nav,
            &mut self.mascot_slots,
            &mut win_actions,
        );
        if self.rail_expanded != prev_rail_expanded {
            let target_w = if self.rail_expanded {
                RAIL_EXPANDED_W
            } else {
                RAIL_COLLAPSED_W
            };
            self.rail_anim_start = Some((self.rail_width, target_w, now));
        }
        if let Some((from_w, to_w, started_at)) = self.rail_anim_start {
            let rail_secs = self.theme.scaled_anim_secs(RAIL_ANIM_SECS);
            let t = if rail_secs <= 0.001 {
                1.0
            } else {
                (now.saturating_duration_since(started_at).as_secs_f32() / rail_secs).clamp(0.0, 1.0)
            };
            let ease = 1.0 - (1.0 - t).powi(3);
            self.rail_width = from_w + (to_w - from_w) * ease;
            if t >= 1.0 {
                self.rail_width = to_w;
                self.rail_anim_start = None;
            }
        }
        if go_home {
            self.nav = NavDestination::Home;
            self.now_playing_open = false;
            self.pending_scroll_reset = true;
        }

        if let Some(dest) = nav_switched {
            self.now_playing_open = false;
            self.pending_scroll_reset = true;
            match dest {
                NavDestination::Home | NavDestination::Library => {
                    self.refresh_history();
                    self.refresh_liked();
                }
                NavDestination::Explore => {
                    let vibe_id = self.explore_state.selected_vibe_id;
                    self.select_explore_vibe(ctx, vibe_id);
                }
                NavDestination::Settings => {
                    self.ram = read_process_memory_mb();
                }
                NavDestination::Search | NavDestination::Artist => {}
            }
        } else if self.nav == NavDestination::Explore
            && self.explore_state.current_tracks().is_empty()
            && self.explore_state.loading_vibe.is_none()
            && self.explore_state.error_msg.is_none()
        {
            let vibe_id = self.explore_state.selected_vibe_id;
            self.select_explore_vibe(ctx, vibe_id);
        }

        let cur_view_key = self.current_view_key();
        if cur_view_key != self.last_view_key {
            self.last_view_key = cur_view_key;
            self.pending_scroll_reset = true;
            let changed_at = ctx.input(|i| i.time);
            arrive::page(ctx, changed_at);
        }

        let mut appearance_changed = false;
        let mut central_panel_rect = ctx.screen_rect();
        let reset_scroll = std::mem::take(&mut self.pending_scroll_reset);
        let view_actions = egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(crate::ui::shell::central_fill(&self.theme))
                    .stroke(egui::Stroke::NONE)
                    .inner_margin(egui::Margin::ZERO),
            )
            .show(ctx, |ui| {
                let panel_rect = ui.max_rect();
                central_panel_rect = panel_rect;
                let (out, page_scrolled) = match self.nav {
                    NavDestination::Home => render_home_view(
                        ui,
                        &self.theme,
                        &state,
                        &self.liked_ids,
                        &self.history,
                        false,
                        &self.home_recommendations,
                        self.home_recs_loading,
                        reset_scroll,
                        &mut self.artwork,
                    ),
                    NavDestination::Explore => render_explore_view(
                        ui,
                        &self.theme,
                        &state,
                        &self.explore_state,
                        &self.liked_ids,
                        reset_scroll,
                        &mut self.artwork,
                    ),
                    NavDestination::Search => {
                        let combined_err =
                            self.error_msg.clone().or_else(|| state.last_error.clone());
                        render_search_view(
                            ui,
                            &self.theme,
                            &state,
                            &self.search_state,
                            self.is_searching,
                            &self.liked_ids,
                            &mut self.artwork,
                            &self.status_msg,
                            combined_err.as_deref(),
                            self.error_msg.is_some(),
                            reset_scroll,
                        )
                    }
                    NavDestination::Library => render_library_view(
                        ui,
                        &self.theme,
                        &state,
                        self.library_subtab,
                        &self.liked_tracks,
                        &self.liked_ids,
                        &self.history,
                        reset_scroll,
                        &mut self.artwork,
                    ),
                    NavDestination::Settings => {
                        let (out, scrolled, changed) = render_settings_view(
                            ui,
                            &self.theme,
                            &state,
                            &mut self.appearance,
                            self.ram,
                            &self.gpu_adapter_name,
                            reset_scroll,
                        );
                        appearance_changed = changed;
                        (out, scrolled)
                    }
                    NavDestination::Artist => {
                        if let Some(ref artist_page) = self.artist_page {
                            render_artist_view(
                                ui,
                                &self.theme,
                                &state,
                                artist_page,
                                &self.liked_ids,
                                reset_scroll,
                                &mut self.artwork,
                            )
                        } else {
                            render_home_view(
                                ui,
                                &self.theme,
                                &state,
                                &self.liked_ids,
                                &self.history,
                               false,
                                &self.home_recommendations,
                                self.home_recs_loading,
                                reset_scroll,
                                &mut self.artwork,
                            )
                        }
                    }
                };
                let scrolled = top_fade_alpha(page_scrolled);
                if scrolled > 0.0 {
                    let fade_col = crate::ui::shell::top_fade_color(&self.theme).gamma_multiply(scrolled);
                    let top_band = egui::Rect::from_min_max(
                        panel_rect.left_top(),
                        egui::pos2(panel_rect.right(), panel_rect.top() + TOP_BAR_HEIGHT),
                    );
                    ui.painter()
                        .rect_filled(top_band, egui::CornerRadius::ZERO, fade_col);
                    let grad_band = egui::Rect::from_min_max(
                        egui::pos2(panel_rect.left(), panel_rect.top() + TOP_BAR_HEIGHT),
                        egui::pos2(
                            panel_rect.right(),
                            panel_rect.top() + TOP_BAR_HEIGHT + TOP_FADE_BAND_H,
                        ),
                    );
                    ui.painter()
                        .add(egui::Shape::mesh(top_fade_band_mesh(grad_band, fade_col)));
                }
                out
            })
            .inner;

        let debounce_repaint = if !self.now_playing_open && !self.now_playing_animating {
            let (search_action, debounce_repaint) = render_floating_search_header(
                ctx,
                &self.theme,
                central_panel_rect,
                &mut self.search_bar,
                self.is_searching,
                &mut win_actions,
            );
            if let SearchBarAction::SubmitQuery(q) = search_action {
                self.submit_query(ctx, &q, false);
            }
            debounce_repaint
        } else {
            None
        };

        if appearance_changed {
            self.sync_appearance(ctx, ambient_accent, true);
        }
        self.apply_views_actions(ctx, &state, view_actions);

        let np_bottom_reserve = if self.theme.classic.player_bar_floating {
            self.theme.classic.bar_height + self.theme.classic.bar_margin[1]
        } else {
            bar_reserve_h
        };
        let (np_actions, np_close, np_anim) = render_now_playing_overlay_with_vinyl(
            ctx,
            &self.theme,
            &state,
            &self.liked_ids,
            &mut self.artwork,
            self.now_playing_open,
            self.np_queue_open,
            np_bottom_reserve,
            &mut self.np_transition,
            &mut win_actions,
            self.vinyl_angle_rad,
            self.bg_drift_phase,
        );
        self.now_playing_animating = np_anim;
        if np_close {
            self.now_playing_open = false;
            ctx.request_repaint();
        }
        self.apply_views_actions(ctx, &state, np_actions);

        if let Some(ToastUndoAction::RestoreLike { track, was_liked }) =
            render_toast(ctx, &self.theme, &mut self.toast, np_bottom_reserve, now)
        {
            if self.liked_ids.contains(&track.id) != was_liked {
                self.toggle_like_track_with_toast(&track, false);
            }
            ctx.request_repaint();
        }

        render_window_controls(ctx, &self.theme, window_maximized, &mut win_actions);

        crate::ui::icons::render_unlike_hold_hint(ctx, &self.theme);
        handle_edge_resize_hit_targets(ctx, window_maximized, &mut win_actions);

        let post_view_key = self.current_view_key();
        if post_view_key != self.last_view_key {
            self.last_view_key = post_view_key;
            self.pending_scroll_reset = true;
            let changed_at = ctx.input(|i| i.time);
            arrive::page(ctx, changed_at);
            ctx.request_repaint();
        }
        self.arrive_active = arrive::is_active(ctx);

        let artist_loading = self.artist_page.as_ref().is_some_and(|p| p.is_loading);
        let next_repaint = if self.has_active_animation() {
            Some(Duration::from_millis(16))
        } else if self.seek_latch.pending_key_seek.is_some() {
            Some(Duration::from_millis(40))
        } else if let Some(deb) = debounce_repaint {
            Some(deb.max(Duration::from_millis(20)))
        } else if bg_drift_active || vinyl_spin_active || disc_spin_active {
            Some(Duration::from_millis(34))
        } else if state.is_playing
            || state.is_buffering
            || state.is_crossfading
            || state.active_voices > 0
            || self.is_searching
            || artist_loading
            || self.home_recs_loading
            || self.explore_state.loading_vibe.is_some()
            || self.auto_vibe_loading
            || self.seek_latch.pending_seek.is_some()
        {
            Some(Duration::from_millis(55))
        } else {
            self.toast
                .remaining(now)
                .map(|rem| rem.min(Duration::from_secs(5)))
        };

        (win_actions, next_repaint)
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
    Some(format!("https://soundcloud.com/{user_slug}"))
}

async fn resolve_artist_and_tracks(
    sc: &ScClient,
    artist_name: &str,
    profile_url: Option<&str>,
    cancel: &CancellationToken,
) -> Result<(ArtistSummary, Vec<Track>), ScError> {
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
            let tracks = sc.fetch_user_tracks(artist.id, 50, cancel).await?;
            return Ok((artist, tracks));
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
            return Ok((summary, tracks));
        }
    }

    Err(ScError::ApiStatus(
        404,
        format!("Không tìm thấy nghệ sĩ \"{artist_name}\""),
    ))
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

/// Consumes in-app transport & search keyboard shortcuts (`Ctrl+K` always available;
/// Space/Arrow shortcuts suppressed whenever a `TextEdit` holds keyboard focus).
pub fn consume_shortcut_actions(ctx: &egui::Context) -> Vec<ShortcutAction> {
    let mut actions = Vec::new();
    let wants_kb = ctx.wants_keyboard_input();

    ctx.input_mut(|i| {
        if i.consume_key(egui::Modifiers::CTRL, egui::Key::K) {
            actions.push(ShortcutAction::FocusSearch);
        }
        if i.consume_key(egui::Modifiers::CTRL, egui::Key::Equals)
            || i.consume_key(egui::Modifiers::CTRL, egui::Key::Plus)
        {
            actions.push(ShortcutAction::ZoomIn);
        }
        if i.consume_key(egui::Modifiers::CTRL, egui::Key::Minus) {
            actions.push(ShortcutAction::ZoomOut);
        }
        if i.consume_key(egui::Modifiers::CTRL, egui::Key::Num0) {
            actions.push(ShortcutAction::ZoomReset);
        }
        if wants_kb {
            return;
        }
        if i.consume_key(egui::Modifiers::CTRL, egui::Key::ArrowLeft) {
            actions.push(ShortcutAction::PreviousTrack);
        }
        if i.consume_key(egui::Modifiers::CTRL, egui::Key::ArrowRight) {
            actions.push(ShortcutAction::NextTrack);
        }
        if i.consume_key(egui::Modifiers::NONE, egui::Key::Space) {
            actions.push(ShortcutAction::TogglePause);
        }
        if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft) {
            actions.push(ShortcutAction::SeekBackward);
        }
        if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight) {
            actions.push(ShortcutAction::SeekForward);
        }
        if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) {
            actions.push(ShortcutAction::VolumeUp);
        }
        if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) {
            actions.push(ShortcutAction::VolumeDown);
        }
    });
    actions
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
    }) {
        tracing::warn!("Failed to attach Windows SMTC media key callback: {err:?}");
        return None;
    }

    tracing::info!("Initialized Windows SMTC global media key controls");
    Some(controls)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::player_bar::{PLAYER_BAR_HEIGHT, step_top_edge_seek_bar};
    use crate::ui::preset::UiFontFamily;
    use crate::ui::theme::build_font_definitions;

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

    #[test]
    fn loads_bundled_4_weight_fonts_for_inter_and_plus_jakarta_sans() {
        for family in [UiFontFamily::Inter, UiFontFamily::PlusJakartaSans] {
            let fonts = build_font_definitions(family);
            assert_eq!(fonts.font_data.len(), 5);
            assert!(!fonts.font_data.contains_key("Ubuntu-Light"));
            assert!(
                fonts
                    .font_data
                    .values()
                    .all(|data| matches!(data.font, std::borrow::Cow::Borrowed(_))),
                "Fonts must use zero-copy Cow::Borrowed static data"
            );
            for key in ["medium", "semibold", "bold"] {
                assert!(
                    fonts
                        .families
                        .contains_key(&egui::FontFamily::Name(key.into())),
                    "missing weight family {key}"
                );
            }
            let prop = fonts
                .families
                .get(&egui::FontFamily::Proportional)
                .expect("proportional family");
            assert_eq!(prop.as_slice(), &["bong_regular"]);
            let mono = fonts
                .families
                .get(&egui::FontFamily::Monospace)
                .expect("monospace family");
            assert!(mono.contains(&"bong_regular".to_string()));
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
                    key: egui::Key::K,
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
                ShortcutAction::FocusSearch,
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
            events: vec![egui::Event::Key {
                key: egui::Key::Space,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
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
    }

    #[test]
    fn seek_slider_click_and_drag_latch_prevents_jump_back_until_confirmed_or_timeout() {
        let ctx = egui::Context::default();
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
            queue: Vec::new(),
            queue_index: Some(0),
            crossfade_ms: 3_500,
            crossfade_style: bong::audio::CrossfadeStyle::Smooth,
            repeat_mode: bong::audio::RepeatMode::Off,
            shuffle_enabled: false,
            volume: 1.0,
            auto_radio_enabled: true,
            generation_id: 1,
            confirmed_generation_id: 1,
            active_voices: 1,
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
        crate::ui::theme::configure_vietnamese_fonts(&ctx);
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
            queue: vec![sample_track(11, "Queued Track")],
            queue_index: Some(0),
            crossfade_ms: 3_500,
            crossfade_style: bong::audio::CrossfadeStyle::Smooth,
            repeat_mode: bong::audio::RepeatMode::Off,
            shuffle_enabled: false,
            volume: 0.8,
            auto_radio_enabled: true,
            generation_id: 1,
            confirmed_generation_id: 1,
            active_voices: 0,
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
            let (q_actions, _, _) = render_queue_drawer(
                ctx,
                &theme,
                &state,
                &mut artwork,
                true,
                PLAYER_BAR_HEIGHT,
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
        crate::ui::theme::configure_vietnamese_fonts(&ctx);
        app.theme.apply(&ctx);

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
    fn per_tab_scroll_isolation_resets_home_to_top_on_tab_switch() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("tokio rt");
        let db = Db::open_in_memory().expect("in-memory db");
        let sc = ScClient::new(db.clone()).expect("sc client");
        let engine = AudioEngine::new(sc.clone(), db.clone(), rt.handle().clone());
        let mut app = BongApp::new(rt, db, sc, engine, None, "Test GPU".into());
        app.home_recommendations = (1..=30)
            .map(|id| sample_track(id, &format!("Rec Track {id}")))
            .collect();

        // Distinct scroll salts across all 6 destinations.
        let all_salts: HashSet<&str> = [
            NavDestination::Home,
            NavDestination::Explore,
            NavDestination::Search,
            NavDestination::Library,
            NavDestination::Settings,
            NavDestination::Artist,
        ]
        .iter()
        .map(|d| d.scroll_id_salt())
        .collect();
        assert_eq!(all_salts.len(), 6);

        let ctx = egui::Context::default();
        crate::ui::theme::configure_vietnamese_fonts(&ctx);
        app.theme.apply(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 560.0));

        // Frame 1: render Home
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

        // Scroll Home down via wheel event inside CentralPanel.
        let center_pos = egui::pos2(600.0, 300.0);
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

        // Switch away to Settings, then back to Home -> must trigger pending_scroll_reset -> 0.0!
        app.nav = NavDestination::Settings;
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
        app.nav = NavDestination::Home;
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
        // Verify Home scroll offset was reset cleanly to 0.0 on tab switch.
        let home_scroll_id = egui::Id::new(NavDestination::Home.scroll_id_salt());
        let saved_offset = egui::scroll_area::State::load(&ctx, home_scroll_id)
            .map(|s| s.offset.y)
            .unwrap_or(0.0);
        assert!(
            saved_offset.abs() <= 0.5,
            "returning to Trang chủ must reset vertical scroll offset to 0.0, got {saved_offset}"
        );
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
        app.nav = NavDestination::Settings;

        let ctx = egui::Context::default();
        crate::ui::theme::configure_vietnamese_fonts(&ctx);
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

        assert_eq!(app.theme.preset, ThemePreset::LinuxRice);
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
        assert_eq!(app.theme.preset, ThemePreset::BongWarm);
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
            queue: vec![seed.clone()],
            queue_index: Some(0),
            crossfade_ms: 0,
            crossfade_style: bong::models::CrossfadeStyle::Smooth,
            repeat_mode: RepeatMode::Off,
            shuffle_enabled: false,
            volume: 1.0,
            auto_radio_enabled: true,
            generation_id: 1,
            confirmed_generation_id: 1,
            active_voices: 1,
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
            queue: Vec::new(),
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
        crate::ui::theme::configure_vietnamese_fonts(&ctx);
        let state = app.engine.snapshot();

        assert!(!app.queue_drawer_open);
        assert!(!app.now_playing_open);
        assert!(app.np_queue_open, "integrated Now Playing queue defaults to open");

        // 1) Outside Now Playing: Queue button toggles side Queue Drawer.
        app.apply_player_actions(
            &ctx,
            &state,
            PlayerBarActions {
                toggle_queue_drawer: true,
                ..Default::default()
            },
        );
        assert!(app.queue_drawer_open);
        assert!(app.np_queue_open);

        // 2) Opening Now Playing hides side Queue Drawer; Queue button now toggles `np_queue_open`.
        app.apply_player_actions(
            &ctx,
            &state,
            PlayerBarActions {
                toggle_now_playing: true,
                ..Default::default()
            },
        );
        assert!(app.now_playing_open);
        assert!(!app.queue_drawer_open, "side Queue Drawer must never coexist with Now Playing");

        app.apply_player_actions(
            &ctx,
            &state,
            PlayerBarActions {
                toggle_queue_drawer: true,
                ..Default::default()
            },
        );
        assert!(!app.np_queue_open, "Queue button inside Now Playing must toggle np_queue_open");
        assert!(!app.queue_drawer_open);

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
        assert!(!app.now_playing_open, "Ctrl+K must immediately close Now Playing");
        assert!(app.search_bar.focus_requested, "Ctrl+K must focus Search input");

        // 4) Submitting a search query closes Now Playing.
        app.now_playing_open = true;
        app.submit_query(&ctx, "lofi chill", false);
        if let Some(cancel) = app.search_cancel.take() {
            cancel.cancel();
        }
        assert!(!app.now_playing_open, "submitting a search must close Now Playing");
        assert_eq!(app.nav, NavDestination::Search);

        // 5) Opening an artist page closes Now Playing.
        app.now_playing_open = true;
        app.open_artist_page_by_name(
            &ctx,
            "Chill Artist".to_string(),
            "https://soundcloud.com/chill-artist/track".to_string(),
        );
        if let Some(cancel) = app.artist_cancel.take() {
            cancel.cancel();
        }
        assert!(!app.now_playing_open, "opening an artist must close Now Playing");
        assert_eq!(app.nav, NavDestination::Artist);
    }
}
