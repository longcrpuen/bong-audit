use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use bong::audio::{AudioEngine, AudioState, ProcessMemoryMb, read_process_memory_mb};
use bong::db::Db;
use bong::models::{PlayHistoryEntry, ResolvedResource, Track};
use bong::sc_api::ScClient;
use eframe::egui;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use souvlaki::{
    MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig,
    SeekDirection,
};
use tokio_util::sync::CancellationToken;

const SHORTCUT_SEEK_STEP_MS: u64 = 5_000;
const SHORTCUT_VOLUME_STEP: f32 = 0.05;
const SEEK_LATCH_TIMEOUT: Duration = Duration::from_millis(1500);
const SEEK_DRAG_PREFETCH_DEBOUNCE: Duration = Duration::from_millis(60);
const KEY_SEEK_COALESCE_WINDOW: Duration = Duration::from_millis(80);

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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LibraryTab {
    Search,
    Liked,
    History,
}

enum SearchOutcome {
    Tracks {
        tracks: Vec<Track>,
        status: String,
        auto_play_first: bool,
    },
    Error(String),
}

pub struct BongApp {
    rt: tokio::runtime::Runtime,
    db: Db,
    sc: ScClient,
    engine: AudioEngine,
    query_input: String,
    active_tab: LibraryTab,
    search_results: Vec<Track>,
    liked_tracks: Vec<Track>,
    liked_ids: HashSet<u64>,
    history: Vec<PlayHistoryEntry>,
    status_msg: String,
    error_msg: Option<String>,
    is_searching: bool,
    search_cancel: Option<CancellationToken>,
    search_tx: mpsc::Sender<SearchOutcome>,
    search_rx: mpsc::Receiver<SearchOutcome>,
    seek_drag_ms: Option<u64>,
    pending_seek: Option<(u64, Instant)>,
    pending_seek_gen: u64,
    last_seek_track_id: Option<u64>,
    last_seek_prefetch: Option<(u64, Instant)>,
    pending_key_seek: Option<(u64, Instant)>,
    ram: ProcessMemoryMb,
    last_ram_sample: Instant,
    last_history_gen: u64,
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
    ) -> Self {
        let liked_tracks = db.list_liked_tracks().unwrap_or_default();
        let liked_ids = liked_tracks.iter().map(|t| t.id).collect();
        let history = db.list_play_history(50).unwrap_or_default();
        let (search_tx, search_rx) = mpsc::channel();
        let now = Instant::now();

        Self {
            rt,
            db,
            sc,
            engine,
            query_input: String::new(),
            active_tab: LibraryTab::Search,
            search_results: Vec::new(),
            liked_tracks,
            liked_ids,
            history,
            status_msg: "Ready. Search SoundCloud or paste a track/playlist URL.".to_string(),
            error_msg: None,
            is_searching: false,
            search_cancel: None,
            search_tx,
            search_rx,
            seek_drag_ms: None,
            pending_seek: None,
            pending_seek_gen: 0,
            last_seek_track_id: None,
            last_seek_prefetch: None,
            pending_key_seek: None,
            ram: read_process_memory_mb(),
            last_ram_sample: now,
            last_history_gen: 0,
            media_controls,
            smtc_track_id: None,
            smtc_status: SmtcPlaybackStatus::Stopped,
            smtc_last_pos_ms: 0,
            smtc_last_sync: now,
        }
    }

    fn refresh_liked(&mut self) {
        match self.db.list_liked_tracks() {
            Ok(tracks) => {
                self.liked_ids = tracks.iter().map(|t| t.id).collect();
                self.liked_tracks = tracks;
            }
            Err(err) => self.error_msg = Some(format!("Failed to load liked tracks: {err}")),
        }
    }

    fn refresh_history(&mut self) {
        match self.db.list_play_history(50) {
            Ok(entries) => self.history = entries,
            Err(err) => self.error_msg = Some(format!("Failed to load play history: {err}")),
        }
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
            Err(err) => self.error_msg = Some(format!("Failed to update like: {err}")),
        }
    }

    fn submit_query(&mut self, ctx: &egui::Context, auto_play_first: bool) {
        let query = self.query_input.trim().to_string();
        if query.is_empty() {
            return;
        }

        if let Some(prev) = self.search_cancel.take() {
            prev.cancel();
        }
        let cancel = CancellationToken::new();
        self.search_cancel = Some(cancel.clone());
        self.is_searching = true;
        self.error_msg = None;
        self.active_tab = LibraryTab::Search;
        self.status_msg = if looks_like_soundcloud_url(&query) {
            "Resolving SoundCloud URL...".to_string()
        } else {
            format!("Searching \"{query}\"...")
        };

        let sc = self.sc.clone();
        let tx = self.search_tx.clone();
        let repaint_ctx = ctx.clone();

        self.rt.spawn(async move {
            let outcome = if looks_like_soundcloud_url(&query) {
                match sc.resolve_url(&query, &cancel).await {
                    Ok(ResolvedResource::Track(track)) => SearchOutcome::Tracks {
                        status: format!("Resolved track: {} — {}", track.artist, track.title),
                        tracks: vec![track],
                        auto_play_first,
                    },
                    Ok(ResolvedResource::Playlist {
                        title,
                        creator,
                        tracks,
                        ..
                    }) => SearchOutcome::Tracks {
                        status: format!(
                            "Resolved playlist \"{title}\" by {creator} ({} tracks)",
                            tracks.len()
                        ),
                        tracks,
                        auto_play_first,
                    },
                    Ok(ResolvedResource::User {
                        username, tracks, ..
                    }) => SearchOutcome::Tracks {
                        status: format!(
                            "Resolved user \"{username}\" ({} tracks)",
                            tracks.len()
                        ),
                        tracks,
                        auto_play_first,
                    },
                    Err(err) => SearchOutcome::Error(err.to_string()),
                }
            } else {
                match sc.search_tracks(&query, 25, &cancel).await {
                    Ok(tracks) => SearchOutcome::Tracks {
                        status: format!("Found {} track(s) for \"{query}\"", tracks.len()),
                        tracks,
                        auto_play_first,
                    },
                    Err(err) => SearchOutcome::Error(err.to_string()),
                }
            };

            let _ = tx.send(outcome);
            repaint_ctx.request_repaint();
        });
    }

    fn poll_search_results(&mut self) {
        while let Ok(msg) = self.search_rx.try_recv() {
            self.is_searching = false;
            match msg {
                SearchOutcome::Tracks {
                    tracks,
                    status,
                    auto_play_first,
                } => {
                    self.status_msg = status;
                    if auto_play_first && !tracks.is_empty() {
                        self.engine.set_queue_and_play(tracks.clone(), 0);
                    }
                    self.search_results = tracks;
                }
                SearchOutcome::Error(err) => {
                    self.error_msg = Some(err);
                    self.status_msg = "Request failed.".to_string();
                }
            }
        }
    }

    fn render_top_bar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, state: &AudioState) {
        ui.horizontal(|ui| {
            ui.heading("Bông");
            ui.separator();

            let response = ui.add(
                egui::TextEdit::singleline(&mut self.query_input)
                    .hint_text("Search tracks or paste SoundCloud URL...")
                    .desired_width(360.0),
            );
            let enter_pressed =
                response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));

            if ui
                .add_enabled(!self.is_searching, egui::Button::new("Go"))
                .clicked()
                || enter_pressed
            {
                self.submit_query(ctx, false);
            }

            if self.is_searching {
                ui.spinner();
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.monospace(format!(
                    "RAM: {:.1} MB PrivateWS ({:.1} MB WS | {:.1} MB Commit) | Gen: {} | Voices: {}",
                    self.ram.private_working_set_mb,
                    self.ram.working_set_mb,
                    self.ram.private_commit_mb,
                    state.generation_id,
                    state.active_voices
                ));
            });
        });

        ui.label(&self.status_msg);

        if let Some(err) = self.error_msg.clone().or_else(|| state.last_error.clone()) {
            ui.horizontal(|ui| {
                ui.colored_label(egui::Color32::from_rgb(235, 95, 95), format!("Error: {err}"));
                if self.error_msg.is_some() && ui.small_button("Dismiss").clicked() {
                    self.error_msg = None;
                }
            });
        }
    }

    fn render_track_list(&mut self, ui: &mut egui::Ui, tracks: &[Track], active_id: Option<u64>) {
        if tracks.is_empty() {
            ui.label("No tracks to display.");
            return;
        }

        ui.horizontal(|ui| {
            if ui.button("Play All").clicked() {
                self.engine.set_queue_and_play(tracks.to_vec(), 0);
            }
            ui.label(format!("{} track(s)", tracks.len()));
        });
        ui.separator();

        egui::ScrollArea::vertical()
            .id_salt("library_tracks_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for (idx, track) in tracks.iter().enumerate() {
                    let is_active = active_id == Some(track.id);
                    let is_liked = self.liked_ids.contains(&track.id);

                    ui.horizontal(|ui| {
                        let play_label = if is_active { "▶*" } else { "▶" };
                        if ui.small_button(play_label).clicked() {
                            self.engine.set_queue_and_play(tracks.to_vec(), idx);
                        }
                        if ui.small_button("+Q").clicked() {
                            self.engine.enqueue(track.clone());
                        }
                        let like_label = if is_liked { "♥" } else { "♡" };
                        if ui.small_button(like_label).clicked() {
                            self.toggle_like_track(track);
                        }

                        ui.monospace(format_ms(track.duration_ms));
                        let title_text = format!("{} — {}", track.artist, track.title);
                        if is_active {
                            ui.strong(title_text);
                        } else {
                            ui.label(title_text);
                        }
                    });
                }
            });
    }

    fn render_history_list(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, state: &AudioState) {
        if self.history.is_empty() {
            ui.label("No play history yet.");
            return;
        }

        if ui.small_button("Refresh").clicked() {
            self.refresh_history();
        }
        ui.separator();

        let entries = self.history.clone();
        egui::ScrollArea::vertical()
            .id_salt("history_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for entry in &entries {
                    ui.horizontal(|ui| {
                        if ui.small_button("▶").clicked() {
                            if let Some(q_idx) = state.queue.iter().position(|t| t.id == entry.track_id) {
                                self.engine.play_queue_index(q_idx);
                            } else if let Some(track) = self
                                .liked_tracks
                                .iter()
                                .chain(self.search_results.iter())
                                .find(|t| t.id == entry.track_id)
                                .cloned()
                            {
                                self.engine.play_track_now(track);
                            } else if !entry.permalink_url.is_empty() {
                                self.query_input = entry.permalink_url.clone();
                                self.submit_query(ctx, true);
                            }
                        }
                        ui.monospace(format_ms(entry.duration_ms));
                        ui.label(format!("{} — {}", entry.artist, entry.title));
                    });
                }
            });
    }

    fn render_queue_panel(&mut self, ui: &mut egui::Ui, state: &AudioState) {
        ui.horizontal(|ui| {
            ui.heading("Queue");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(!state.queue.is_empty(), egui::Button::new("Clear"))
                    .clicked()
                {
                    self.engine.clear_queue();
                }
            });
        });
        ui.separator();

        if state.queue.is_empty() {
            ui.label("Queue is empty.");
            return;
        }

        egui::ScrollArea::vertical()
            .id_salt("queue_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for (idx, track) in state.queue.iter().enumerate() {
                    let is_current = state.queue_index == Some(idx);
                    ui.horizontal(|ui| {
                        if ui.small_button("x").clicked() {
                            self.engine.remove_from_queue(idx);
                        }
                        let label = format!("{}. {} — {}", idx + 1, track.artist, track.title);
                        let item = ui.selectable_label(is_current, label);
                        if item.clicked() {
                            self.engine.play_queue_index(idx);
                        }
                    });
                }
            });
    }

    fn clear_seek_latch(&mut self) {
        self.seek_drag_ms = None;
        self.pending_seek = None;
        self.pending_seek_gen = 0;
        self.last_seek_prefetch = None;
        self.pending_key_seek = None;
    }

    fn render_transport_bar(&mut self, ui: &mut egui::Ui, state: &AudioState) {
        let cur_track_id = state.active_track.as_ref().map(|t| t.id);
        if cur_track_id != self.last_seek_track_id {
            self.last_seek_track_id = cur_track_id;
            self.clear_seek_latch();
        }

        ui.horizontal(|ui| {
            let badge = if state.is_buffering {
                "BUFFERING"
            } else if state.is_crossfading {
                "CROSSFADING"
            } else if state.is_playing {
                "PLAYING"
            } else if state.active_track.is_some() {
                "PAUSED"
            } else {
                "IDLE"
            };
            ui.monospace(format!("[{badge}]"));

            if let Some(ref track) = state.active_track {
                ui.strong(format!("{} — {}", track.artist, track.title));
                let liked = self.liked_ids.contains(&track.id);
                let heart = if liked { "♥" } else { "♡" };
                if ui.small_button(heart).clicked() {
                    self.toggle_like_track(track);
                }
            } else {
                ui.label("No track loaded");
            }

            if state.next_ready {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.colored_label(
                        egui::Color32::from_rgb(105, 210, 145),
                        egui::RichText::new("[Next Ready]").monospace(),
                    );
                });
            }
        });

        ui.horizontal(|ui| {
            let has_track = state.active_track.is_some();
            if ui.button("|◀ Prev").clicked() {
                self.clear_seek_latch();
                self.engine.prev();
            }
            let play_pause_label = if state.is_playing {
                "|| Pause"
            } else {
                "▶ Play"
            };
            if ui
                .add_enabled(has_track, egui::Button::new(play_pause_label))
                .clicked()
            {
                self.engine.toggle_pause();
            }
            if ui.button("▶| Next").clicked() {
                self.clear_seek_latch();
                self.engine.next();
            }

            ui.separator();

            let now = Instant::now();
            let (slider_ms, committed_seek, preview_ms, _) = step_seek_slider(
                ui,
                has_track,
                state,
                &mut self.seek_drag_ms,
                &mut self.pending_seek,
                &mut self.pending_seek_gen,
                now,
            );
            if let Some(target_ms) = committed_seek {
                self.last_seek_prefetch = None;
                self.pending_key_seek = None;
                self.engine.seek(target_ms);
            } else if let Some(preview) = preview_ms {
                let should_prefetch = match self.last_seek_prefetch {
                    None => true,
                    Some((last_ms, last_at)) => {
                        now.saturating_duration_since(last_at) >= SEEK_DRAG_PREFETCH_DEBOUNCE
                            && last_ms.abs_diff(preview) >= 250
                    }
                };
                if should_prefetch {
                    self.last_seek_prefetch = Some((preview, now));
                    self.engine.prefetch_seek_target(preview);
                }
            }

            ui.monospace(format!(
                "{} / {}",
                format_ms(slider_ms),
                format_ms(state.duration_ms)
            ));
        });

        ui.horizontal(|ui| {
            let mut crossfade_ms = state.crossfade_ms;
            ui.label("Auto-Mix:");
            if ui
                .add(egui::Slider::new(&mut crossfade_ms, 0..=8000).suffix(" ms"))
                .changed()
            {
                self.engine.set_crossfade_ms(crossfade_ms);
            }

            ui.separator();

            let mut vol_pct = (state.volume * 100.0).round();
            ui.label("Volume:");
            if ui
                .add(egui::Slider::new(&mut vol_pct, 0.0..=100.0).suffix("%"))
                .changed()
            {
                self.engine.set_volume(vol_pct / 100.0);
            }
        });
    }

    fn handle_keyboard_shortcuts(&mut self, ctx: &egui::Context, state: &AudioState) {
        for action in consume_shortcut_actions(ctx) {
            match action {
                ShortcutAction::TogglePause => {
                    self.engine.toggle_pause();
                }
                ShortcutAction::SeekBackward => {
                    if state.active_track.is_some() {
                        let base_ms = self
                            .seek_drag_ms
                            .or_else(|| self.pending_key_seek.map(|(ms, _)| ms))
                            .or_else(|| self.pending_seek.map(|(ms, _)| ms))
                            .unwrap_or(state.position_ms);
                        let target = base_ms.saturating_sub(SHORTCUT_SEEK_STEP_MS);
                        let now = Instant::now();
                        self.seek_drag_ms = None;
                        self.pending_seek = Some((target, now));
                        self.pending_seek_gen = state.generation_id.saturating_add(1);
                        self.pending_key_seek = Some((target, now));
                        self.engine.prefetch_seek_target(target);
                    }
                }
                ShortcutAction::SeekForward => {
                    if state.active_track.is_some() {
                        let base_ms = self
                            .seek_drag_ms
                            .or_else(|| self.pending_key_seek.map(|(ms, _)| ms))
                            .or_else(|| self.pending_seek.map(|(ms, _)| ms))
                            .unwrap_or(state.position_ms);
                        let next_ms = base_ms.saturating_add(SHORTCUT_SEEK_STEP_MS);
                        let clamped = if state.duration_ms > 0 {
                            next_ms.min(state.duration_ms)
                        } else {
                            next_ms
                        };
                        let now = Instant::now();
                        self.seek_drag_ms = None;
                        self.pending_seek = Some((clamped, now));
                        self.pending_seek_gen = state.generation_id.saturating_add(1);
                        self.pending_key_seek = Some((clamped, now));
                        self.engine.prefetch_seek_target(clamped);
                    }
                }
                ShortcutAction::PreviousTrack => {
                    self.clear_seek_latch();
                    self.engine.prev();
                }
                ShortcutAction::NextTrack => {
                    self.clear_seek_latch();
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
}

impl eframe::App for BongApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_search_results();

        if self.last_ram_sample.elapsed() >= Duration::from_secs(1) {
            self.ram = read_process_memory_mb();
            self.last_ram_sample = Instant::now();
        }

        let mut state = self.engine.snapshot();
        self.handle_keyboard_shortcuts(ctx, &state);
        if let Some((target_ms, last_key_at)) = self.pending_key_seek {
            if last_key_at.elapsed() >= KEY_SEEK_COALESCE_WINDOW {
                self.pending_key_seek = None;
                self.engine.seek(target_ms);
            }
        }
        state = self.engine.snapshot();
        self.sync_smtc(&state);

        if state.generation_id != self.last_history_gen && state.active_track.is_some() {
            self.last_history_gen = state.generation_id;
            if self.active_tab == LibraryTab::History {
                self.refresh_history();
            }
        }

        egui::TopBottomPanel::top("top_bar").show(ctx, |ui| {
            self.render_top_bar(ui, ctx, &state);
        });

        egui::TopBottomPanel::bottom("transport_bar").show(ctx, |ui| {
            self.render_transport_bar(ui, &state);
        });

        egui::SidePanel::right("queue_panel")
            .resizable(true)
            .default_width(290.0)
            .min_width(200.0)
            .show(ctx, |ui| {
                self.render_queue_panel(ui, &state);
            });

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.horizontal(|ui| {
                if ui
                    .selectable_label(self.active_tab == LibraryTab::Search, "Search")
                    .clicked()
                {
                    self.active_tab = LibraryTab::Search;
                }
                if ui
                    .selectable_label(
                        self.active_tab == LibraryTab::Liked,
                        format!("Liked ({})", self.liked_tracks.len()),
                    )
                    .clicked()
                {
                    self.active_tab = LibraryTab::Liked;
                    self.refresh_liked();
                }
                if ui
                    .selectable_label(self.active_tab == LibraryTab::History, "History")
                    .clicked()
                {
                    self.active_tab = LibraryTab::History;
                    self.refresh_history();
                }
            });
            ui.separator();

            let active_id = state.active_track.as_ref().map(|t| t.id);
            match self.active_tab {
                LibraryTab::Search => {
                    let tracks = self.search_results.clone();
                    self.render_track_list(ui, &tracks, active_id);
                }
                LibraryTab::Liked => {
                    let tracks = self.liked_tracks.clone();
                    self.render_track_list(ui, &tracks, active_id);
                }
                LibraryTab::History => {
                    self.render_history_list(ui, ctx, &state);
                }
            }
        });

        // Keep CPU/RAM idle when paused and not buffering or searching.
        if self.pending_key_seek.is_some() {
            ctx.request_repaint_after(Duration::from_millis(40));
        } else if state.is_playing
            || state.is_buffering
            || state.is_crossfading
            || state.active_voices > 0
            || self.is_searching
            || self.pending_seek.is_some()
        {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }
}

/// Evaluates the zero-jump seek latch (`pending_seek`), renders the transport `egui::Slider`,
/// and commits seeks immediately on slider click OR drag release without mid-seek snap-back.
/// Returns `(display_ms, committed_seek_ms, held_preview_ms, rect)`.
fn step_seek_slider(
    ui: &mut egui::Ui,
    has_track: bool,
    state: &AudioState,
    seek_drag_ms: &mut Option<u64>,
    pending_seek: &mut Option<(u64, Instant)>,
    pending_seek_gen: &mut u64,
    now: Instant,
) -> (u64, Option<u64>, Option<u64>, egui::Rect) {
    if !has_track {
        *seek_drag_ms = None;
        *pending_seek = None;
        *pending_seek_gen = 0;
    }

    if let Some((target_ms, latched_at)) = *pending_seek {
        let timed_out = now.saturating_duration_since(latched_at) >= SEEK_LATCH_TIMEOUT;
        let mixer_confirmed = !state.is_buffering
            && state.generation_id >= *pending_seek_gen
            && (state.confirmed_generation_id >= *pending_seek_gen
                || (state.confirmed_generation_id == 0
                    && state.position_ms.abs_diff(target_ms) <= 1_000))
            && state.position_ms.abs_diff(target_ms) <= 2_500;
        if timed_out || mixer_confirmed {
            *pending_seek = None;
            *pending_seek_gen = 0;
        }
    }

    let duration_ms = state.duration_ms.max(1);
    let initial_ms = seek_drag_ms
        .or_else(|| pending_seek.map(|(ms, _)| ms))
        .unwrap_or(state.position_ms)
        .min(duration_ms);
    let mut slider_ms = initial_ms;

    let seek_resp = ui.add_enabled(
        has_track,
        egui::Slider::new(&mut slider_ms, 0..=duration_ms)
            .show_value(false)
            .text(""),
    );

    let rect = seek_resp.rect;
    if !has_track {
        return (0, None, None, rect);
    }

    let pointer_held = seek_resp.is_pointer_button_down_on() || seek_resp.dragged();
    if pointer_held {
        // On stationary press (0px movement), egui's click_and_drag sense waits for movement or
        // release before mutating `slider_ms`; compute immediate rail position so thumb previews at 0ms.
        let preview_ms = if seek_resp.changed() || seek_resp.dragged() {
            slider_ms
        } else if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
            let handle_r = (rect.height() * 0.5).min(10.0);
            let left = rect.left() + handle_r;
            let right = (rect.right() - handle_r).max(left + 1.0);
            let frac = ((pos.x - left) / (right - left)).clamp(0.0, 1.0);
            ((duration_ms as f64) * f64::from(frac)).round() as u64
        } else {
            slider_ms
        };
        *seek_drag_ms = Some(preview_ms);
        return (preview_ms, None, Some(preview_ms), rect);
    }

    if let Some(held_ms) = seek_drag_ms.take() {
        let target_ms = if seek_resp.changed() {
            slider_ms
        } else {
            held_ms
        };
        *pending_seek = Some((target_ms, now));
        *pending_seek_gen = state.generation_id.saturating_add(1);
        return (target_ms, Some(target_ms), None, rect);
    }

    if seek_resp.changed() || seek_resp.drag_stopped() {
        *pending_seek = Some((slider_ms, now));
        *pending_seek_gen = state.generation_id.saturating_add(1);
        return (slider_ms, Some(slider_ms), None, rect);
    }

    if seek_resp.clicked() {
        let target_ms = if let Some(pos) = seek_resp.interact_pointer_pos() {
            let handle_r = ui.spacing().slider_rail_height.max(8.0) * 0.5;
            let left = rect.left() + handle_r;
            let right = (rect.right() - handle_r).max(left + 1.0);
            let frac = ((pos.x - left) / (right - left)).clamp(0.0, 1.0);
            ((duration_ms as f64) * f64::from(frac)).round() as u64
        } else {
            slider_ms
        };
        *pending_seek = Some((target_ms, now));
        *pending_seek_gen = state.generation_id.saturating_add(1);
        return (target_ms, Some(target_ms), None, rect);
    }

    (slider_ms, None, None, rect)
}

fn looks_like_soundcloud_url(input: &str) -> bool {
    let lower = input.to_ascii_lowercase();
    lower.starts_with("https://soundcloud.com/")
        || lower.starts_with("http://soundcloud.com/")
        || lower.starts_with("https://on.soundcloud.com/")
        || lower.starts_with("https://m.soundcloud.com/")
}

fn format_ms(ms: u64) -> String {
    let total_secs = ms / 1000;
    let mins = total_secs / 60;
    let secs = total_secs % 60;
    format!("{mins:02}:{secs:02}")
}

/// Consumes in-app transport keyboard shortcuts when no text input (`TextEdit`) holds focus.
pub fn consume_shortcut_actions(ctx: &egui::Context) -> Vec<ShortcutAction> {
    if ctx.wants_keyboard_input() {
        return Vec::new();
    }

    let mut actions = Vec::new();
    ctx.input_mut(|i| {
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

/// Wires Windows System Media Transport Controls (SMTC) using the `eframe` Win32 `HWND` so
/// hardware keyboard/headset media keys work globally even when unfocused or minimized.
pub fn init_media_controls(
    cc: &eframe::CreationContext<'_>,
    engine: AudioEngine,
    ctx: egui::Context,
) -> Option<MediaControls> {
    let hwnd = match cc.window_handle() {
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

/// Builds minimal `egui::FontDefinitions` loading ONLY Windows `segoeui.ttf` (with graceful
/// fallback to `arial.ttf`), stripping redundant bundled `eframe` default fonts (`Ubuntu-Light`,
/// `Hack`, `NotoEmoji-Regular`, `emoji-icon-font`) to keep heap & GPU font atlas memory minimal.
pub fn build_vietnamese_font_definitions() -> (egui::FontDefinitions, Option<PathBuf>) {
    let windir = std::env::var("WINDIR")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));

    let candidates = [
        windir.join("Fonts").join("segoeui.ttf"),
        PathBuf::from(r"C:\Windows\Fonts\segoeui.ttf"),
        windir.join("Fonts").join("arial.ttf"),
        PathBuf::from(r"C:\Windows\Fonts\arial.ttf"),
    ];

    for path in candidates {
        if let Ok(bytes) = std::fs::read(&path) {
            let mut fonts = egui::FontDefinitions::empty();
            let font_key = "win_vietnamese_sans".to_owned();
            fonts
                .font_data
                .insert(font_key.clone(), Arc::new(egui::FontData::from_owned(bytes)));
            fonts
                .families
                .insert(egui::FontFamily::Proportional, vec![font_key.clone()]);
            fonts
                .families
                .insert(egui::FontFamily::Monospace, vec![font_key]);
            return (fonts, Some(path));
        }
    }

    (egui::FontDefinitions::default(), None)
}

/// Applies Vietnamese-capable system fonts (`segoeui.ttf` / `arial.ttf`) to an `egui::Context`.
pub fn configure_vietnamese_fonts(ctx: &egui::Context) {
    let (fonts, loaded_path) = build_vietnamese_font_definitions();
    if let Some(path) = loaded_path {
        tracing::info!("Loaded Windows Vietnamese UI font from {}", path.display());
        ctx.set_fonts(fonts);
    } else {
        tracing::warn!("Windows system fonts (segoeui.ttf / arial.ttf) not found; using default egui fonts");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_windows_system_font_for_vietnamese_glyphs() {
        let (fonts, loaded) = build_vietnamese_font_definitions();
        if cfg!(windows) {
            assert!(
                loaded.is_some(),
                "expected segoeui.ttf or arial.ttf to load on Windows"
            );
            assert_eq!(
                fonts.font_data.len(),
                1,
                "bundled eframe default fonts must be stripped when system font loads"
            );
            let prop = fonts
                .families
                .get(&egui::FontFamily::Proportional)
                .expect("proportional family");
            assert_eq!(prop.as_slice(), &["win_vietnamese_sans"]);
            let mono = fonts
                .families
                .get(&egui::FontFamily::Monospace)
                .expect("monospace family");
            assert_eq!(mono.as_slice(), &["win_vietnamese_sans"]);
        }
    }

    #[test]
    fn keyboard_shortcuts_fire_only_when_text_edit_unfocused() {
        let ctx = egui::Context::default();

        // 1. Unfocused: Space, Arrows, and Ctrl+Arrows dispatch expected ShortcutActions.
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
                ShortcutAction::PreviousTrack,
                ShortcutAction::TogglePause,
                ShortcutAction::SeekForward,
                ShortcutAction::VolumeUp,
            ]
        );

        // 2. When search TextEdit has focus, shortcuts MUST NOT intercept Space or Arrow keys.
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
            "shortcuts must stay suppressed while search TextEdit has focus"
        );
    }

    #[test]
    fn seek_slider_click_and_drag_latch_prevents_jump_back_until_confirmed_or_timeout() {
        let ctx = egui::Context::default();
        let dummy_track = Track {
            id: 42,
            title: "Seek Latch Test".into(),
            artist: "Bông".into(),
            duration_ms: 100_000,
            artwork_url: None,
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
            queue: Vec::new(),
            queue_index: Some(0),
            crossfade_ms: 3_500,
            volume: 1.0,
            generation_id: 1,
            confirmed_generation_id: 1,
            active_voices: 1,
            last_error: None,
        };

        let mut seek_drag_ms: Option<u64> = None;
        let mut pending_seek: Option<(u64, Instant)> = None;
        let mut pending_seek_gen: u64 = 0;
        let t0 = Instant::now();

        // Warm frame 0 (with identical widget Id hierarchy!) to register slider rect in egui Context
        let mut slider_rect = egui::Rect::NOTHING;
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let (disp, commit, _preview, rect) = step_seek_slider(
                    ui,
                    true,
                    &state,
                    &mut seek_drag_ms,
                    &mut pending_seek,
                    &mut pending_seek_gen,
                    t0,
                );
                assert_eq!(disp, 10_000);
                assert_eq!(commit, None);
                slider_rect = rect;
            });
        });

        let click_pos = egui::pos2(
            slider_rect.left() + slider_rect.width() * 0.75,
            slider_rect.center().y,
        );

        // Frame 1: Stationary mouse button DOWN at ~75% of slider rail (zero drag movement!)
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
                (pressed_disp, pressed_commit, pressed_preview, _) = step_seek_slider(
                    ui,
                    true,
                    &state,
                    &mut seek_drag_ms,
                    &mut pending_seek,
                    &mut pending_seek_gen,
                    t0 + Duration::from_millis(16),
                );
            });
        });
        assert!(
            pressed_disp > 60_000,
            "slider thumb must jump to clicked point on press, got {pressed_disp}"
        );
        assert_eq!(pressed_commit, None, "must not spam seek while pointer held");
        assert_eq!(pressed_preview, Some(pressed_disp));
        assert_eq!(seek_drag_ms, Some(pressed_disp));

        // Frame 2: Stationary mouse button UP at same point -> MUST commit clicked timestamp (NEVER snap back to 10_000!)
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
                (release_disp, release_commit, _, _) = step_seek_slider(
                    ui,
                    true,
                    &state,
                    &mut seek_drag_ms,
                    &mut pending_seek,
                    &mut pending_seek_gen,
                    t0 + Duration::from_millis(32),
                );
            });
        });
        let target_ms =
            release_commit.expect("stationary slider click must trigger seek immediately on release");
        assert!(
            target_ms > 60_000,
            "stationary click snapped back to old position: committed {target_ms} ms"
        );
        assert_eq!(release_disp, target_ms);
        assert_eq!(pending_seek.map(|(ms, _)| ms), Some(target_ms));
        assert_eq!(pending_seek_gen, 2);

        // Frames 3..=6: Engine is still buffering Gen 2 (telemetry still on Gen 1 at old 10_300 ms).
        // Latch MUST hold slider locked at `target_ms` with zero jump-back!
        state.generation_id = 2;
        state.confirmed_generation_id = 1;
        state.is_buffering = true;
        state.position_ms = 10_300;
        for f in 0..4u64 {
            let mut disp = 0;
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    (disp, _, _, _) = step_seek_slider(
                        ui,
                        true,
                        &state,
                        &mut seek_drag_ms,
                        &mut pending_seek,
                        &mut pending_seek_gen,
                        t0 + Duration::from_millis(100 + f * 100),
                    );
                });
            });
            assert_eq!(
                disp, target_ms,
                "seek slider jumped back to {disp} ms before engine confirmed Gen 2!"
            );
            assert!(pending_seek.is_some());
        }

        // Frame 7: Engine confirms Gen 2 (`confirmed_generation_id = 2`, `is_buffering = false`)
        state.confirmed_generation_id = 2;
        state.is_buffering = false;
        state.position_ms = target_ms + 90;
        let mut confirmed_disp = 0;
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                (confirmed_disp, _, _, _) = step_seek_slider(
                    ui,
                    true,
                    &state,
                    &mut seek_drag_ms,
                    &mut pending_seek,
                    &mut pending_seek_gen,
                    t0 + Duration::from_millis(550),
                );
            });
        });
        assert!(pending_seek.is_none(), "seek latch must release once Gen 2 is confirmed");
        assert_eq!(confirmed_disp, target_ms + 90);

        // Verify 1.5s timeout safety release if audio engine never confirms
        pending_seek = Some((80_000, t0));
        pending_seek_gen = 99;
        state.position_ms = 25_000;
        let mut timeout_disp = 0;
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                (timeout_disp, _, _, _) = step_seek_slider(
                    ui,
                    true,
                    &state,
                    &mut seek_drag_ms,
                    &mut pending_seek,
                    &mut pending_seek_gen,
                    t0 + Duration::from_millis(1505),
                );
            });
        });
        assert!(pending_seek.is_none(), "seek latch must release after 1.5s timeout");
        assert_eq!(timeout_disp, 25_000);
    }
}
