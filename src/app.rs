use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use bong::audio::{AudioEngine, AudioState, ProcessMemoryMb, read_process_memory_mb};
use bong::db::Db;
use bong::models::{ArtistSummary, PlayHistoryEntry, PlaylistSummary, ResolvedResource, Track};
use bong::sc_api::{ScClient, ScError};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use souvlaki::{
    MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig,
    SeekDirection,
};
use tokio_util::sync::CancellationToken;

use crate::ui::arrive;
use crate::ui::artwork::ArtworkCache;
use crate::ui::player_bar::{PlayerBarActions, SeekLatchState, render_player_bar};
use crate::ui::search_bar::{
    SEARCH_DEBOUNCE_MS, SearchBarAction, SearchBarState, looks_like_soundcloud_url,
};
use crate::ui::shell::{handle_edge_resize_hit_targets, render_nav_rail, render_top_bar};
use crate::ui::theme::{BongTheme, ThemePreset};
use crate::ui::views::{
    SearchDetailView, SearchState, ViewsActions, render_home_view, render_library_view,
    render_queue_drawer, render_search_view, render_settings_view,
};
use crate::ui::{LibrarySubTab, NavDestination, SearchTab, WindowActions};

const SHORTCUT_SEEK_STEP_MS: u64 = 5_000;
const SHORTCUT_VOLUME_STEP: f32 = 0.05;
const KEY_SEEK_COALESCE_WINDOW: Duration = Duration::from_millis(80);
const AUTOCOMPLETE_LIMIT: usize = 7;
const WAVEFORM_BARS: usize = 128;
const MAX_WAVEFORM_CACHE: usize = 32;
const MAX_WAVEFORM_FAILED: usize = 64;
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
    search_tab: SearchTab,
    detail: DetailKindKey,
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
}

enum SearchOutcome {
    Tracks {
        gen_id: u64,
        query: String,
        tracks: Vec<Track>,
        status: String,
        auto_play_first: bool,
    },
    Artists {
        gen_id: u64,
        query: String,
        artists: Vec<ArtistSummary>,
        status: String,
    },
    Playlists {
        gen_id: u64,
        query: String,
        playlists: Vec<PlaylistSummary>,
        status: String,
    },
    ArtistTracks {
        gen_id: u64,
        artist_id: u64,
        tracks: Vec<Track>,
    },
    PlaylistTracks {
        gen_id: u64,
        playlist_id: u64,
        tracks: Vec<Track>,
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

struct WaveformOutcome {
    track_id: u64,
    bars: Option<Vec<f32>>,
    cancelled: bool,
}

pub struct BongApp {
    rt: tokio::runtime::Runtime,
    db: Db,
    sc: ScClient,
    engine: AudioEngine,
    pub theme: BongTheme,
    artwork: ArtworkCache,
    nav: NavDestination,
    rail_expanded: bool,
    rail_width: f32,
    rail_anim_start: Option<(f32, f32, Instant)>,
    last_view_key: ViewKey,
    arrive_active: bool,
    play_morph_active: bool,
    queue_drawer_open: bool,
    library_subtab: LibrarySubTab,
    search_bar: SearchBarState,
    search_state: SearchState,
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
    waveform_cache: HashMap<u64, Arc<[f32]>>,
    waveform_lru: VecDeque<u64>,
    waveform_failed: HashSet<u64>,
    waveform_inflight: Option<(u64, CancellationToken)>,
    waveform_tx: mpsc::Sender<WaveformOutcome>,
    waveform_rx: mpsc::Receiver<WaveformOutcome>,
    history_backfill_started: bool,
    history_backfill_tx: mpsc::Sender<usize>,
    history_backfill_rx: mpsc::Receiver<usize>,
    seek_latch: SeekLatchState,
    play_morph_t: f32,
    wave_phase: f32,
    last_frame_at: Instant,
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
    pub fn new(
        rt: tokio::runtime::Runtime,
        db: Db,
        sc: ScClient,
        engine: AudioEngine,
        media_controls: Option<MediaControls>,
        gpu_adapter_name: String,
    ) -> Self {
        let liked_tracks = db.list_liked_tracks().unwrap_or_default();
        let liked_ids = liked_tracks.iter().map(|t| t.id).collect();
        let history = db.list_play_history(50).unwrap_or_default();
        let artwork = ArtworkCache::new(sc.http_client().clone(), rt.handle().clone());
        let (search_tx, search_rx) = mpsc::channel();
        let (suggest_tx, suggest_rx) = mpsc::channel();
        let (waveform_tx, waveform_rx) = mpsc::channel();
        let (history_backfill_tx, history_backfill_rx) = mpsc::channel();
        let now = Instant::now();

        Self {
            rt,
            db,
            sc,
            engine,
            theme: BongTheme::from_preset(ThemePreset::BongWarm),
            artwork,
            nav: NavDestination::Home,
            rail_expanded: true,
            rail_width: RAIL_EXPANDED_W,
            rail_anim_start: None,
            last_view_key: ViewKey {
                nav: NavDestination::Home,
                library_subtab: LibrarySubTab::History,
                search_tab: SearchTab::Tracks,
                detail: DetailKindKey::None,
            },
            arrive_active: false,
            play_morph_active: false,
            queue_drawer_open: false,
            library_subtab: LibrarySubTab::History,
            search_bar: SearchBarState::default(),
            search_state: SearchState::default(),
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
            waveform_cache: HashMap::new(),
            waveform_lru: VecDeque::new(),
            waveform_failed: HashSet::new(),
            waveform_inflight: None,
            waveform_tx,
            waveform_rx,
            history_backfill_started: false,
            history_backfill_tx,
            history_backfill_rx,
            seek_latch: SeekLatchState::default(),
            play_morph_t: 0.0,
            wave_phase: 0.0,
            last_frame_at: now,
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
        let detail = match &self.search_state.detail {
            None => DetailKindKey::None,
            Some(SearchDetailView::Artist { artist, .. }) => DetailKindKey::Artist(artist.id),
            Some(SearchDetailView::Playlist { playlist, .. }) => {
                DetailKindKey::Playlist(playlist.id)
            }
        };
        ViewKey {
            nav: self.nav,
            library_subtab: self.library_subtab,
            search_tab: self.search_state.active_tab,
            detail,
        }
    }

    pub fn has_active_animation(&self) -> bool {
        self.arrive_active || self.rail_anim_start.is_some() || self.play_morph_active
    }

    fn ensure_active_waveform(&mut self, ctx: &egui::Context, active_track: Option<&Track>) {
        let Some(track) = active_track else {
            return;
        };
        let track_id = track.id;
        if let Some(pos) = self.waveform_lru.iter().position(|&id| id == track_id) {
            self.waveform_lru.remove(pos);
            self.waveform_lru.push_back(track_id);
            return;
        }
        if self.waveform_cache.contains_key(&track_id) || self.waveform_failed.contains(&track_id) {
            return;
        }
        if self
            .waveform_inflight
            .as_ref()
            .is_some_and(|(id, _)| *id == track_id)
        {
            return;
        }
        let Some(url) = track
            .waveform_url
            .as_deref()
            .map(str::trim)
            .filter(|u| !u.is_empty())
        else {
            return;
        };

        if let Some((_, prev_cancel)) = self.waveform_inflight.take() {
            prev_cancel.cancel();
        }
        let cancel = CancellationToken::new();
        self.waveform_inflight = Some((track_id, cancel.clone()));

        let sc = self.sc.clone();
        let tx = self.waveform_tx.clone();
        let url_owned = url.to_string();
        let ctx = ctx.clone();

        self.rt.spawn(async move {
            let outcome = match sc.fetch_waveform(&url_owned, WAVEFORM_BARS, &cancel).await {
                Ok(bars) if !bars.is_empty() => WaveformOutcome {
                    track_id,
                    bars: Some(bars),
                    cancelled: false,
                },
                Ok(_) => WaveformOutcome {
                    track_id,
                    bars: None,
                    cancelled: false,
                },
                Err(ScError::Cancelled) => WaveformOutcome {
                    track_id,
                    bars: None,
                    cancelled: true,
                },
                Err(err) => {
                    tracing::debug!("Waveform fetch failed for track {track_id}: {err}");
                    WaveformOutcome {
                        track_id,
                        bars: None,
                        cancelled: false,
                    }
                }
            };
            let _ = tx.send(outcome);
            ctx.request_repaint();
        });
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
                    let db_res = tokio::task::spawn_blocking(move || {
                        db.backfill_history_metadata(&tracks)
                    })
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

    fn toggle_like_track(&mut self, track: &Track) {
        match self.db.toggle_like(track) {
            Ok(now_liked) => {
                if now_liked {
                    self.liked_ids.insert(track.id);
                } else {
                    self.liked_ids.remove(&track.id);
                }
                self.refresh_liked();
            }
            Err(err) => self.error_msg = Some(format!("Không cập nhật được thích: {err}")),
        }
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

        if looks_like_soundcloud_url(&query) {
            self.search_state.active_tab = SearchTab::Tracks;
            let cancel = CancellationToken::new();
            self.search_cancel = Some(cancel.clone());
            self.is_searching = true;
            self.status_msg = "Đang giải mã link SoundCloud...".to_string();

            let sc = self.sc.clone();
            let tx = self.search_tx.clone();
            let repaint_ctx = ctx.clone();

            self.rt.spawn(async move {
                let outcome = match sc.resolve_url(&query, &cancel).await {
                    Ok(ResolvedResource::Track(track)) => SearchOutcome::Tracks {
                        gen_id,
                        query,
                        status: format!("Đã tải bài: {} — {}", track.artist, track.title),
                        tracks: vec![track],
                        auto_play_first,
                    },
                    Ok(ResolvedResource::Playlist {
                        title,
                        creator,
                        tracks,
                        ..
                    }) => SearchOutcome::Tracks {
                        gen_id,
                        query,
                        status: format!(
                            "Playlist \"{title}\" • {creator} ({} bài)",
                            tracks.len()
                        ),
                        tracks,
                        auto_play_first,
                    },
                    Ok(ResolvedResource::User {
                        username, tracks, ..
                    }) => SearchOutcome::Tracks {
                        gen_id,
                        query,
                        status: format!("Nghệ sĩ \"{username}\" ({} bài)", tracks.len()),
                        tracks,
                        auto_play_first,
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
        } else {
            let tab = self.search_state.active_tab;
            self.spawn_search_tab_fetch(ctx, tab, query, gen_id);
        }
    }

    fn spawn_search_tab_fetch(
        &mut self,
        ctx: &egui::Context,
        tab: SearchTab,
        query: String,
        gen_id: u64,
    ) {
        if let Some(prev) = self.search_cancel.take() {
            prev.cancel();
        }
        let cancel = CancellationToken::new();
        self.search_cancel = Some(cancel.clone());
        self.is_searching = true;
        self.error_msg = None;
        self.status_msg = format!("Đang tìm \"{query}\"...");

        let sc = self.sc.clone();
        let tx = self.search_tx.clone();
        let repaint_ctx = ctx.clone();

        self.rt.spawn(async move {
            let outcome = match tab {
                SearchTab::Tracks => match sc.search_tracks(&query, 25, &cancel).await {
                    Ok(tracks) => SearchOutcome::Tracks {
                        gen_id,
                        query: query.clone(),
                        status: format!("Tìm thấy {} bài hát cho \"{query}\"", tracks.len()),
                        tracks,
                        auto_play_first: false,
                    },
                    Err(ScError::Cancelled) => SearchOutcome::Cancelled(gen_id),
                    Err(err) => SearchOutcome::Error {
                        gen_id,
                        message: err.to_string(),
                    },
                },
                SearchTab::Artists => match sc.search_users(&query, 20, &cancel).await {
                    Ok(artists) => SearchOutcome::Artists {
                        gen_id,
                        query: query.clone(),
                        status: format!("Tìm thấy {} nghệ sĩ cho \"{query}\"", artists.len()),
                        artists,
                    },
                    Err(ScError::Cancelled) => SearchOutcome::Cancelled(gen_id),
                    Err(err) => SearchOutcome::Error {
                        gen_id,
                        message: err.to_string(),
                    },
                },
                SearchTab::Playlists => match sc.search_playlists(&query, 20, &cancel).await {
                    Ok(playlists) => SearchOutcome::Playlists {
                        gen_id,
                        query: query.clone(),
                        status: format!(
                            "Tìm thấy {} playlist/album cho \"{query}\"",
                            playlists.len()
                        ),
                        playlists,
                    },
                    Err(ScError::Cancelled) => SearchOutcome::Cancelled(gen_id),
                    Err(err) => SearchOutcome::Error {
                        gen_id,
                        message: err.to_string(),
                    },
                },
            };
            let _ = tx.send(outcome);
            repaint_ctx.request_repaint();
        });
    }

    fn spawn_artist_tracks_fetch(&mut self, ctx: &egui::Context, artist_id: u64, gen_id: u64) {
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
            let outcome = match sc.fetch_user_tracks(artist_id, 50, &cancel).await {
                Ok(tracks) => SearchOutcome::ArtistTracks {
                    gen_id,
                    artist_id,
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
                SearchOutcome::Tracks {
                    gen_id,
                    query,
                    tracks,
                    status,
                    auto_play_first,
                } => {
                    if gen_id != self.search_state.request_gen {
                        continue;
                    }
                    self.is_searching = false;
                    self.status_msg = status;
                    if auto_play_first && !tracks.is_empty() {
                        self.engine.set_queue_and_play(tracks.clone(), 0);
                    }
                    self.search_state.tracks_loaded_for = Some(query);
                    self.search_state.tracks = tracks;
                }
                SearchOutcome::Artists {
                    gen_id,
                    query,
                    artists,
                    status,
                } => {
                    if gen_id != self.search_state.request_gen {
                        continue;
                    }
                    self.is_searching = false;
                    self.status_msg = status;
                    self.search_state.artists_loaded_for = Some(query);
                    self.search_state.artists = artists;
                }
                SearchOutcome::Playlists {
                    gen_id,
                    query,
                    playlists,
                    status,
                } => {
                    if gen_id != self.search_state.request_gen {
                        continue;
                    }
                    self.is_searching = false;
                    self.status_msg = status;
                    self.search_state.playlists_loaded_for = Some(query);
                    self.search_state.playlists = playlists;
                }
                SearchOutcome::ArtistTracks {
                    gen_id,
                    artist_id,
                    tracks,
                } => {
                    if gen_id != self.search_state.request_gen {
                        continue;
                    }
                    self.is_searching = false;
                    if let Some(SearchDetailView::Artist {
                        artist,
                        tracks: dst,
                        is_loading,
                    }) = self.search_state.detail.as_mut()
                    {
                        if artist.id == artist_id {
                            *dst = tracks;
                            *is_loading = false;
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
                SearchOutcome::Error { gen_id, message } => {
                    if gen_id != self.search_state.request_gen {
                        continue;
                    }
                    self.is_searching = false;
                    self.error_msg = Some(message);
                    self.status_msg = "Yêu cầu thất bại.".to_string();
                    if let Some(
                        SearchDetailView::Artist { is_loading, .. }
                        | SearchDetailView::Playlist { is_loading, .. },
                    ) = self.search_state.detail.as_mut()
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

        while let Ok(wf) = self.waveform_rx.try_recv() {
            if self
                .waveform_inflight
                .as_ref()
                .is_some_and(|(id, _)| *id == wf.track_id)
            {
                self.waveform_inflight = None;
            }
            if let Some(bars) = wf.bars.filter(|b| !b.is_empty()) {
                let arc: Arc<[f32]> = Arc::from(bars);
                self.waveform_cache.insert(wf.track_id, arc);
                self.waveform_lru.retain(|&id| id != wf.track_id);
                self.waveform_lru.push_back(wf.track_id);
                while self.waveform_lru.len() > MAX_WAVEFORM_CACHE {
                    if let Some(evict_id) = self.waveform_lru.pop_front() {
                        self.waveform_cache.remove(&evict_id);
                    }
                }
            } else if !wf.cancelled {
                if self.waveform_failed.len() >= MAX_WAVEFORM_FAILED {
                    self.waveform_failed.clear();
                }
                self.waveform_failed.insert(wf.track_id);
            }
        }

        while let Ok(updated) = self.history_backfill_rx.try_recv() {
            if updated > 0 {
                self.refresh_history();
            }
        }
    }

    fn apply_player_actions(&mut self, ctx: &egui::Context, actions: PlayerBarActions) {
        if actions.toggle_pause {
            self.engine.toggle_pause();
        }
        if actions.prev {
            self.seek_latch.clear();
            self.engine.prev();
        }
        if actions.next {
            self.seek_latch.clear();
            self.engine.next();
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
        if let Some(xfade) = actions.set_crossfade_ms {
            self.engine.set_crossfade_ms(xfade);
        }
        if let Some(track) = actions.toggle_like_track {
            self.toggle_like_track(&track);
        }
        if actions.toggle_queue_drawer {
            self.queue_drawer_open = !self.queue_drawer_open;
            ctx.request_repaint();
        }
    }

    fn apply_views_actions(
        &mut self,
        ctx: &egui::Context,
        state: &AudioState,
        actions: ViewsActions,
    ) {
        let mut queue_mutated = false;

        if let Some((tracks, idx)) = actions.set_queue_and_play {
            self.engine.set_queue_and_play(tracks, idx);
            queue_mutated = true;
        }
        if let Some(track) = actions.enqueue {
            self.engine.enqueue(track);
            queue_mutated = true;
        }
        if let Some(track) = actions.toggle_like {
            self.toggle_like_track(&track);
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
            queue_mutated = true;
        }
        if actions.resume_playback {
            self.engine.set_paused(false);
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
                .chain(self.search_state.tracks.iter())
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
            match sub {
                LibrarySubTab::Liked => self.refresh_liked(),
                LibrarySubTab::History => self.refresh_history(),
            }
        }
        if actions.clear_error {
            self.error_msg = None;
        }
        if let Some(xfade) = actions.set_crossfade_ms {
            self.engine.set_crossfade_ms(xfade);
        }
        if let Some(vol) = actions.set_volume {
            self.engine.set_volume(vol);
        }
        if let Some(enabled) = actions.set_auto_radio_enabled {
            self.engine.set_auto_radio_enabled(enabled);
            queue_mutated = true;
        }
        if actions.go_search {
            self.nav = NavDestination::Search;
            self.search_bar.focus_requested = true;
        }
        if let Some(tab) = actions.switch_search_tab {
            if self.search_state.switch_tab(tab) {
                let query = self.search_state.last_query.clone();
                self.search_state.request_gen = self.search_state.request_gen.wrapping_add(1);
                let gen_id = self.search_state.request_gen;
                self.spawn_search_tab_fetch(ctx, tab, query, gen_id);
            } else {
                let query = self.search_state.last_query.clone();
                if !query.is_empty() {
                    self.status_msg = match tab {
                        SearchTab::Tracks => format!(
                            "Tìm thấy {} bài hát cho \"{query}\"",
                            self.search_state.tracks.len()
                        ),
                        SearchTab::Artists => format!(
                            "Tìm thấy {} nghệ sĩ cho \"{query}\"",
                            self.search_state.artists.len()
                        ),
                        SearchTab::Playlists => format!(
                            "Tìm thấy {} playlist/album cho \"{query}\"",
                            self.search_state.playlists.len()
                        ),
                    };
                }
            }
            ctx.request_repaint();
        }
        if let Some(artist) = actions.open_artist_detail {
            let artist_id = artist.id;
            let gen_id = self.search_state.open_artist(artist);
            self.spawn_artist_tracks_fetch(ctx, artist_id, gen_id);
            ctx.request_repaint();
        }
        if let Some(playlist) = actions.open_playlist_detail {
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
            ctx.request_repaint();
        }

        if queue_mutated {
            ctx.request_repaint();
        }
    }

    fn handle_keyboard_shortcuts(&mut self, ctx: &egui::Context, state: &AudioState) {
        for action in consume_shortcut_actions(ctx) {
            match action {
                ShortcutAction::FocusSearch => {
                    self.search_bar.focus_requested = true;
                }
                ShortcutAction::TogglePause => {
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
                    self.seek_latch.clear();
                    self.engine.next();
                }
                ShortcutAction::VolumeUp => {
                    self.engine
                        .set_volume((state.volume + SHORTCUT_VOLUME_STEP).clamp(0.0, 1.0));
                }
                ShortcutAction::VolumeDown => {
                    self.engine
                        .set_volume((state.volume - SHORTCUT_VOLUME_STEP).clamp(0.0, 1.0));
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
        self.poll_async_results();
        self.artwork.poll(ctx);
        self.maybe_spawn_autocomplete(ctx);

        if self.last_ram_sample.elapsed() >= Duration::from_secs(1) {
            self.ram = read_process_memory_mb();
            self.last_ram_sample = now;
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
        self.ensure_active_waveform(ctx, state.active_track.as_ref());
        self.sync_smtc(&state);

        if state.generation_id != self.last_history_gen && state.active_track.is_some() {
            self.last_history_gen = state.generation_id;
            self.refresh_history();
        }

        let morph_target = if state.is_playing { 1.0_f32 } else { 0.0_f32 };
        let morph_step = (dt * 9.0).min(1.0);
        self.play_morph_t += (morph_target - self.play_morph_t) * morph_step;
        if (morph_target - self.play_morph_t).abs() <= 0.01 {
            self.play_morph_t = morph_target;
        }
        if state.is_playing {
            self.wave_phase = (self.wave_phase + dt * 0.65) % 1.0;
        }

        let mut win_actions = WindowActions::default();

        let prev_rail_expanded = self.rail_expanded;
        let (search_action, debounce_repaint, go_home) = render_top_bar(
            ctx,
            &self.theme,
            &mut self.rail_expanded,
            &mut self.search_bar,
            self.is_searching,
            self.ram.private_working_set_mb,
            window_maximized,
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
            let t = (now.saturating_duration_since(started_at).as_secs_f32() / RAIL_ANIM_SECS)
                .clamp(0.0, 1.0);
            let ease = 1.0 - (1.0 - t).powi(3);
            self.rail_width = from_w + (to_w - from_w) * ease;
            if t >= 1.0 {
                self.rail_width = to_w;
                self.rail_anim_start = None;
            }
        }
        if go_home {
            self.nav = NavDestination::Home;
        }
        if let SearchBarAction::SubmitQuery(q) = search_action {
            self.submit_query(ctx, &q, false);
        }

        let active_waveform = state
            .active_track
            .as_ref()
            .and_then(|t| self.waveform_cache.get(&t.id))
            .map(|a| a.as_ref());

        let player_actions = egui::TopBottomPanel::bottom("bong_player_bar")
            .exact_height(74.0)
            .show_separator_line(false)
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                render_player_bar(
                    ui,
                    &self.theme,
                    &state,
                    &self.liked_ids,
                    &mut self.artwork,
                    active_waveform,
                    self.queue_drawer_open,
                    &mut self.seek_latch,
                    self.play_morph_t,
                    self.wave_phase,
                )
            })
            .inner;
        self.apply_player_actions(ctx, player_actions);

        if let Some(dest) = render_nav_rail(ctx, &self.theme, self.rail_width, &mut self.nav) {
            match dest {
                NavDestination::Home | NavDestination::Library => {
                    self.refresh_history();
                    self.refresh_liked();
                }
                NavDestination::Settings => {
                    self.ram = read_process_memory_mb();
                }
                NavDestination::Search => {}
            }
        }

        if self.queue_drawer_open {
            let queue_actions =
                render_queue_drawer(ctx, &self.theme, &state, &mut self.artwork);
            self.apply_views_actions(ctx, &state, queue_actions);
        }

        let cur_view_key = self.current_view_key();
        if cur_view_key != self.last_view_key {
            self.last_view_key = cur_view_key;
            let changed_at = ctx.input(|i| i.time);
            arrive::page(ctx, changed_at);
        }

        let view_actions = egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(self.theme.surface)
                    .stroke(egui::Stroke::NONE)
                    .inner_margin(egui::Margin::symmetric(20, 14)),
            )
            .show(ctx, |ui| match self.nav {
                NavDestination::Home => render_home_view(
                    ui,
                    &self.theme,
                    &state,
                    &self.liked_tracks,
                    &self.liked_ids,
                    &self.history,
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
                        &self.liked_ids,
                        &mut self.artwork,
                        &self.status_msg,
                        combined_err.as_deref(),
                        self.error_msg.is_some(),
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
                    &mut self.artwork,
                ),
                NavDestination::Settings => render_settings_view(
                    ui,
                    &self.theme,
                    &state,
                    self.ram,
                    &self.gpu_adapter_name,
                ),
            })
            .inner;
        self.apply_views_actions(ctx, &state, view_actions);

        handle_edge_resize_hit_targets(ctx, window_maximized, &mut win_actions);

        let post_view_key = self.current_view_key();
        if post_view_key != self.last_view_key {
            self.last_view_key = post_view_key;
            let changed_at = ctx.input(|i| i.time);
            arrive::page(ctx, changed_at);
            ctx.request_repaint();
        }
        self.arrive_active = arrive::is_active(ctx);

        self.play_morph_active = (morph_target - self.play_morph_t).abs() > 0.01;
        let next_repaint = if self.has_active_animation() {
            Some(Duration::from_millis(16))
        } else if self.seek_latch.pending_key_seek.is_some() {
            Some(Duration::from_millis(40))
        } else if let Some(deb) = debounce_repaint {
            Some(deb.max(Duration::from_millis(20)))
        } else if state.is_playing
            || state.is_buffering
            || state.is_crossfading
            || state.active_voices > 0
            || self.is_searching
            || self.seek_latch.pending_seek.is_some()
        {
            Some(Duration::from_millis(55))
        } else {
            None
        };

        (win_actions, next_repaint)
    }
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
    use crate::ui::player_bar::step_wavy_seek_bar;
    use crate::ui::theme::build_vietnamese_font_definitions;

    #[test]
    fn loads_windows_system_font_for_vietnamese_glyphs() {
        let (fonts, loaded) = build_vietnamese_font_definitions();
        if cfg!(windows) {
            assert!(
                !loaded.is_empty(),
                "expected segoeui.ttf / SegUIVar.ttf or arial.ttf to load on Windows"
            );
            assert!(
                fonts.font_data.len() <= 3 && !fonts.font_data.contains_key("Ubuntu-Light"),
                "bundled eframe default fonts must be stripped when Windows system fonts load"
            );
            assert!(
                fonts
                    .font_data
                    .values()
                    .all(|data| matches!(data.font, std::borrow::Cow::Borrowed(_))),
                "Windows system fonts must be zero-copy Cow::Borrowed static file mappings"
            );
            let prop = fonts
                .families
                .get(&egui::FontFamily::Proportional)
                .expect("proportional family");
            assert_eq!(prop.as_slice(), &["bong_body"]);
            let mono = fonts
                .families
                .get(&egui::FontFamily::Monospace)
                .expect("monospace family");
            assert!(mono.contains(&"bong_body".to_string()));
        }
    }

    #[test]
    fn keyboard_shortcuts_fire_only_when_text_edit_unfocused() {
        let ctx = egui::Context::default();

        // 1. Unfocused: Space, Arrows, Ctrl+Arrows, and Ctrl+K dispatch expected ShortcutActions.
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

        // 2. When search TextEdit has focus, Space and Arrow shortcuts MUST NOT fire.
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
        let dummy_track = Track {
            id: 42,
            title: "Seek Latch Test".into(),
            artist: "Bông".into(),
            duration_ms: 100_000,
            artwork_url: None,
            waveform_url: None,
            permalink_url: "https://soundcloud.com/bong/seek-latch".into(),
            transcodings: Vec::new(),
        };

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

        let mut slider_rect = egui::Rect::NOTHING;
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let (disp, commit, _preview, rect) =
                    step_wavy_seek_bar(ui, true, &state, &mut latch, 0.0, &theme, t0);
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
                (pressed_disp, pressed_commit, pressed_preview, _) = step_wavy_seek_bar(
                    ui,
                    true,
                    &state,
                    &mut latch,
                    0.0,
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
                (release_disp, release_commit, _, _) = step_wavy_seek_bar(
                    ui,
                    true,
                    &state,
                    &mut latch,
                    0.0,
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
                    (disp, _, _, _) = step_wavy_seek_bar(
                        ui,
                        true,
                        &state,
                        &mut latch,
                        0.0,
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
                (confirmed_disp, _, _, _) = step_wavy_seek_bar(
                    ui,
                    true,
                    &state,
                    &mut latch,
                    0.0,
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
                (timeout_disp, _, _, _) = step_wavy_seek_bar(
                    ui,
                    true,
                    &state,
                    &mut latch,
                    0.0,
                    &theme,
                    t0 + Duration::from_millis(1505),
                );
            });
        });
        assert!(latch.pending_seek.is_none());
        assert_eq!(timeout_disp, 25_000);
    }

    #[test]
    fn queue_drawer_toggle_and_search_tab_state_transitions() {
        let mut search = SearchState::default();
        assert_eq!(search.active_tab, SearchTab::Tracks);
        assert!(!search.switch_tab(SearchTab::Artists));

        let g1 = search.start_new_query("lofi");
        assert_eq!(search.last_query, "lofi");
        assert!(search.switch_tab(SearchTab::Artists));
        assert!(search.switch_tab(SearchTab::Playlists));
        search.playlists_loaded_for = Some("lofi".to_string());
        assert!(!search.switch_tab(SearchTab::Playlists));

        let g2 = search.open_artist(ArtistSummary {
            id: 7,
            username: "Bông Artist".into(),
            avatar_url: None,
            permalink_url: "https://soundcloud.com/bong-artist".into(),
            followers_count: 1500,
            track_count: 12,
        });
        assert!(g2 > g1);
        assert!(matches!(search.detail, Some(SearchDetailView::Artist { .. })));

        let g3 = search.close_detail();
        assert!(g3 > g2);
        assert!(search.detail.is_none());

        let g4 = search.start_new_query("chill");
        assert!(g4 > g3);
        assert!(search.playlists_loaded_for.is_none());
        assert!(search.switch_tab(SearchTab::Playlists));

        // Verify Player Bar + Queue Drawer render cleanly at 860x560 without panicking.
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
            active_track: Some(Track {
                id: 10,
                title: "Track One".into(),
                artist: "Artist".into(),
                duration_ms: 180_000,
                artwork_url: None,
                waveform_url: None,
                permalink_url: "https://soundcloud.com/a/b".into(),
                transcodings: Vec::new(),
            }),
            loading_track: None,
            queue: vec![Track {
                id: 11,
                title: "Queued Track".into(),
                artist: "Artist 2".into(),
                duration_ms: 120_000,
                artwork_url: None,
                waveform_url: None,
                permalink_url: "https://soundcloud.com/a/c".into(),
                transcodings: Vec::new(),
            }],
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
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(860.0, 560.0),
            )),
            ..Default::default()
        };
        let _ = ctx.run(raw, |ctx| {
            let p_actions = egui::TopBottomPanel::bottom("test_player_bar")
                .show(ctx, |ui| {
                    render_player_bar(
                        ui,
                        &theme,
                        &state,
                        &liked,
                        &mut artwork,
                        None,
                        true,
                        &mut latch,
                        0.0,
                        0.0,
                    )
                })
                .inner;
            assert!(!p_actions.toggle_queue_drawer);
            let q_actions = render_queue_drawer(ctx, &theme, &state, &mut artwork);
            assert!(!q_actions.clear_queue);
        });
    }
}
