use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock, mpsc};
use std::time::{Duration, Instant};

use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;
use tracing::{debug, info, warn};

use crate::audio::decoder::{
    looks_like_fmp4_segment, patch_fmp4_segment_base_offsets, skip_id3, supports_ogg_opus,
    unpack_mpeg_ts_audio, verify_local_audio_file, is_mpeg_ts_segment,
};
use crate::db::Db;
use crate::models::{
    DownloadedTrack, StreamInfo, StreamProtocol, Track, fallback_soundcloud_artwork_url,
    normalize_soundcloud_artwork_url,
};
use crate::sc_api::stream::{
    is_encrypted_transcoding, parse_m3u8_playlist, rank_transcodings_with_opus,
};
use crate::sc_api::{ScClient, ScError};

pub const MAX_CONCURRENT_DOWNLOADS: usize = 2;
pub const MAX_AUDIO_DOWNLOAD_BYTES: u64 = 250 * 1024 * 1024;
pub const MAX_HLS_PLAYLIST_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_HLS_SEGMENTS: usize = 5_000;
pub const MAX_HLS_SEGMENT_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_COVER_DOWNLOAD_BYTES: usize = 8 * 1024 * 1024;
pub const PROGRESS_MIN_INTERVAL: Duration = Duration::from_millis(50);

/// Argument for `explorer.exe` that reveals `path` selected in its folder.
pub fn explorer_select_arg(path: &Path) -> String {
    format!("/select,\"{}\"", path.display())
}

/// Reveals `audio_path` in Explorer; falls back to opening `fallback_dir` if the file is gone.
pub fn reveal_in_explorer(audio_path: &Path, fallback_dir: &Path) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut cmd = std::process::Command::new("explorer.exe");
        if audio_path.is_file() {
            cmd.raw_arg(explorer_select_arg(audio_path));
        } else {
            let _ = std::fs::create_dir_all(fallback_dir);
            cmd.arg(fallback_dir);
        }
        let _ = cmd.creation_flags(CREATE_NO_WINDOW).spawn();
    }
    #[cfg(not(windows))]
    {
        let dir = if audio_path.is_file() {
            audio_path.parent().unwrap_or(fallback_dir)
        } else {
            fallback_dir
        };
        let _ = std::process::Command::new("xdg-open").arg(dir).spawn();
    }
}
pub const PROGRESS_MIN_DELTA: f32 = 0.02;
pub const DOWNLOAD_CHUNK_TIMEOUT: Duration = Duration::from_secs(15);

type UiWakeupCallback = Arc<dyn Fn() + Send + Sync>;

#[derive(Debug, Clone)]
pub struct LocalDownloadEntry {
    pub audio_path: PathBuf,
    pub cover_path: Option<PathBuf>,
    pub mime: Option<String>,
    pub preset: Option<String>,
}

/// Thread-safe in-memory O(1) index of downloaded local tracks.
#[derive(Debug, Default)]
pub struct DownloadIndex {
    entries: RwLock<HashMap<u64, LocalDownloadEntry>>,
}

impl DownloadIndex {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn load_from_downloads(&self, items: &[DownloadedTrack]) {
        let mut map = HashMap::with_capacity(items.len());
        for item in items {
            map.insert(
                item.track_id,
                LocalDownloadEntry {
                    audio_path: PathBuf::from(&item.audio_path),
                    cover_path: item.cover_path.as_ref().map(PathBuf::from),
                    mime: item.mime.clone(),
                    preset: item.preset.clone(),
                },
            );
        }
        if let Ok(mut guard) = self.entries.write() {
            *guard = map;
        }
    }

    pub fn get(&self, track_id: u64) -> Option<LocalDownloadEntry> {
        self.entries
            .read()
            .ok()
            .and_then(|g| g.get(&track_id).cloned())
    }

    pub fn local_audio_path(&self, track_id: u64) -> Option<PathBuf> {
        self.entries
            .read()
            .ok()
            .and_then(|g| g.get(&track_id).map(|e| e.audio_path.clone()))
    }

    pub fn local_cover_path(&self, track_id: u64) -> Option<PathBuf> {
        self.entries
            .read()
            .ok()
            .and_then(|g| g.get(&track_id).and_then(|e| e.cover_path.clone()))
    }

    pub fn insert(&self, track_id: u64, entry: LocalDownloadEntry) {
        if let Ok(mut guard) = self.entries.write() {
            guard.insert(track_id, entry);
        }
    }

    pub fn remove(&self, track_id: u64) -> Option<LocalDownloadEntry> {
        self.entries
            .write()
            .ok()
            .and_then(|mut guard| guard.remove(&track_id))
    }

    pub fn clear(&self) {
        if let Ok(mut guard) = self.entries.write() {
            guard.clear();
        }
    }

    pub fn contains(&self, track_id: u64) -> bool {
        self.entries
            .read()
            .ok()
            .is_some_and(|guard| guard.contains_key(&track_id))
    }
}

#[derive(Debug, Clone)]
pub enum DownloadEvent {
    Queued {
        track: Track,
    },
    Progress {
        track_id: u64,
        bytes_downloaded: u64,
        total_bytes: Option<u64>,
        progress: f32,
    },
    Completed {
        item: DownloadedTrack,
    },
    Failed {
        track_id: u64,
        title: String,
        error: String,
    },
    Cancelled {
        track_id: u64,
    },
    Removed {
        track_id: u64,
    },
    ClearedAll {
        removed_count: usize,
    },
}

struct PartFileGuard {
    path: Option<PathBuf>,
}

impl PartFileGuard {
    fn new(path: PathBuf) -> Self {
        Self { path: Some(path) }
    }

    fn path(&self) -> Option<&PathBuf> {
        self.path.as_ref()
    }

    fn disarm(&mut self) -> Option<PathBuf> {
        self.path.take()
    }
}

impl Drop for PartFileGuard {
    fn drop(&mut self) {
        if let Some(path) = self.path.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Atomically moves `part` onto `target`, overwriting an existing destination cleanly on Windows.
pub fn atomic_replace_file(part: &Path, target: &Path) -> std::io::Result<()> {
    if let Some(parent) = target.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows::Win32::Storage::FileSystem::{MOVEFILE_REPLACE_EXISTING, MoveFileExW};
        use windows::core::PCWSTR;

        let src_w: Vec<u16> = part
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let dst_w: Vec<u16> = target
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        // SAFETY: Both `src_w` and `dst_w` are valid NUL-terminated UTF-16 buffers alive across the call.
        unsafe {
            MoveFileExW(
                PCWSTR(src_w.as_ptr()),
                PCWSTR(dst_w.as_ptr()),
                MOVEFILE_REPLACE_EXISTING,
            )
            .map_err(std::io::Error::from)
        }
    }
    #[cfg(not(windows))]
    {
        std::fs::rename(part, target)
    }
}

fn path_track_id(path: &Path) -> Option<u64> {
    let stem = path.file_stem()?.to_str()?;
    let id_str = stem.split('.').next().unwrap_or(stem);
    id_str.parse::<u64>().ok()
}

/// Deletes any orphaned `*.part` files inside `downloads/audio/` and `downloads/covers/`.
pub fn cleanup_orphan_parts(root_dir: &Path) -> usize {
    cleanup_orphan_parts_excluding(root_dir, &HashSet::new())
}

fn cleanup_orphan_parts_excluding(root_dir: &Path, active_ids: &HashSet<u64>) -> usize {
    let mut removed = 0usize;
    for sub in ["audio", "covers"] {
        let dir = root_dir.join(sub);
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let path = entry.path();
            let is_part = path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("part"));
            if is_part
                && !path_track_id(&path).is_some_and(|tid| active_ids.contains(&tid))
                && std::fs::remove_file(&path).is_ok()
            {
                removed += 1;
            }
        }
    }
    removed
}

/// Sweeps orphaned `.part` files and deletes SQLite `downloads` rows whose `audio_path`
/// no longer exists on disk, syncing `DownloadIndex` with the clean truth.
pub fn reconcile_storage(db: &Db, root_dir: &Path, index: &DownloadIndex) -> Vec<u64> {
    reconcile_storage_with_active(db, root_dir, index, &HashSet::new())
}

fn reconcile_storage_with_active(
    db: &Db,
    root_dir: &Path,
    index: &DownloadIndex,
    active_ids: &HashSet<u64>,
) -> Vec<u64> {
    let cleaned_parts = cleanup_orphan_parts_excluding(root_dir, active_ids);
    if cleaned_parts > 0 {
        info!("downloads: swept {cleaned_parts} orphaned .part file(s)");
    }

    let Ok(items) = db.list_downloads() else {
        return Vec::new();
    };
    let mut stale_ids = Vec::new();

    for mut item in items {
        if active_ids.contains(&item.track_id) {
            continue;
        }
        let audio_ok = std::fs::metadata(&item.audio_path)
            .map(|m| m.is_file() && m.len() > 0)
            .unwrap_or(false);
        if !audio_ok {
            let _ = db.delete_download(item.track_id);
            index.remove(item.track_id);
            if let Some(ref cover) = item.cover_path {
                let _ = std::fs::remove_file(cover);
            }
            stale_ids.push(item.track_id);
        } else {
            if let Some(ref cover) = item.cover_path {
                if !std::fs::metadata(cover).is_ok_and(|m| m.is_file() && m.len() > 0) {
                    item.cover_path = None;
                }
            }
            index.insert(
                item.track_id,
                LocalDownloadEntry {
                    audio_path: PathBuf::from(&item.audio_path),
                    cover_path: item.cover_path.as_ref().map(PathBuf::from),
                    mime: item.mime.clone(),
                    preset: item.preset.clone(),
                },
            );
        }
    }

    if !stale_ids.is_empty() {
        info!(
            "downloads: reconciled {} stale DB row(s) missing on disk",
            stale_ids.len()
        );
    }
    stale_ids
}

#[derive(Clone)]
pub struct DownloadManager {
    root_dir: PathBuf,
    db: Db,
    sc: ScClient,
    rt: tokio::runtime::Handle,
    semaphore: Arc<Semaphore>,
    index: Arc<DownloadIndex>,
    active: Arc<Mutex<HashMap<u64, (u64, CancellationToken)>>>,
    next_job_id: Arc<AtomicU64>,
    /// Serializes short commit/remove/clear/reconcile transitions across DB, index, and events.
    commit_lock: Arc<Mutex<()>>,
    event_tx: mpsc::Sender<DownloadEvent>,
    ui_wakeup: Arc<Mutex<Option<UiWakeupCallback>>>,
}

impl DownloadManager {
    pub fn new(
        root_dir: PathBuf,
        db: Db,
        sc: ScClient,
        rt: tokio::runtime::Handle,
    ) -> (Self, mpsc::Receiver<DownloadEvent>) {
        let (event_tx, event_rx) = mpsc::channel();
        let index = Arc::new(DownloadIndex::new());
        if let Ok(items) = db.list_downloads() {
            index.load_from_downloads(&items);
        }
        let mgr = Self {
            root_dir,
            db,
            sc,
            rt,
            semaphore: Arc::new(Semaphore::new(MAX_CONCURRENT_DOWNLOADS)),
            index,
            active: Arc::new(Mutex::new(HashMap::new())),
            next_job_id: Arc::new(AtomicU64::new(0)),
            commit_lock: Arc::new(Mutex::new(())),
            event_tx,
            ui_wakeup: Arc::new(Mutex::new(None)),
        };
        (mgr, event_rx)
    }

    pub fn index(&self) -> Arc<DownloadIndex> {
        Arc::clone(&self.index)
    }

    pub fn root_dir(&self) -> &Path {
        &self.root_dir
    }

    pub fn audio_dir(&self) -> PathBuf {
        self.root_dir.join("audio")
    }

    pub fn covers_dir(&self) -> PathBuf {
        self.root_dir.join("covers")
    }

    pub fn set_ui_wakeup(&self, cb: UiWakeupCallback) {
        if let Ok(mut guard) = self.ui_wakeup.lock() {
            *guard = Some(cb);
        }
    }

    pub fn clear_ui_wakeup(&self) {
        if let Ok(mut guard) = self.ui_wakeup.lock() {
            *guard = None;
        }
    }

    fn emit(&self, ev: DownloadEvent) {
        let _ = self.event_tx.send(ev);
        if let Ok(guard) = self.ui_wakeup.lock() {
            if let Some(ref cb) = *guard {
                cb();
            }
        }
    }

    /// Runs startup `.part` cleanup and missing-file reconciliation on a blocking worker thread.
    pub fn spawn_startup_reconcile(&self) {
        let mgr = self.clone();
        self.rt.spawn(async move {
            let mgr_bg = mgr.clone();
            let _ = tokio::task::spawn_blocking(move || {
                let Ok(_commit) = mgr_bg.commit_lock.lock() else {
                    return;
                };
                let active_ids: HashSet<u64> = mgr_bg
                    .active
                    .lock()
                    .ok()
                    .map(|g| g.keys().copied().collect())
                    .unwrap_or_default();
                let stale_ids = reconcile_storage_with_active(
                    &mgr_bg.db,
                    &mgr_bg.root_dir,
                    &mgr_bg.index,
                    &active_ids,
                );
                for track_id in stale_ids {
                    mgr_bg.emit(DownloadEvent::Removed { track_id });
                }
            })
            .await;
        });
    }

    /// Enqueues a single track download if not already downloaded or queued/running.
    pub fn enqueue(&self, track: Track, playlist_id: Option<String>) -> bool {
        if track.id == 0 {
            return false;
        }
        let (job_id, token, was_stale) = {
            let Ok(_commit) = self.commit_lock.lock() else {
                return false;
            };
            let mut was_stale = false;
            if let Some(existing) = self.index.get(track.id) {
                if existing.audio_path.is_file() {
                    return false;
                }
                // Stale entry on disk: drop synchronously so no async Removed event races Queued.
                self.index.remove(track.id);
                was_stale = true;
            }

            let Ok(mut active) = self.active.lock() else {
                return false;
            };
            if active.contains_key(&track.id) {
                return false;
            }
            let job_id = self.next_job_id.fetch_add(1, Ordering::AcqRel) + 1;
            let token = CancellationToken::new();
            active.insert(track.id, (job_id, token.clone()));
            self.emit(DownloadEvent::Queued {
                track: track.clone(),
            });
            (job_id, token, was_stale)
        };

        let mgr = self.clone();
        self.rt.spawn(async move {
            mgr.run_job(track, playlist_id, job_id, token, was_stale)
                .await;
        });
        true
    }

    /// Enqueues all tracks not already downloaded or active. Returns number newly queued.
    pub fn enqueue_batch(&self, tracks: Vec<Track>, playlist_id: Option<String>) -> usize {
        let mut count = 0usize;
        for track in tracks {
            if self.enqueue(track, playlist_id.clone()) {
                count += 1;
            }
        }
        count
    }

    pub fn cancel_download(&self, track_id: u64) -> bool {
        let token = self
            .active
            .lock()
            .ok()
            .and_then(|g| g.get(&track_id).map(|(_, tok)| tok.clone()));
        if let Some(tok) = token {
            tok.cancel();
            true
        } else {
            false
        }
    }

    pub fn cancel_all(&self) {
        if let Ok(active) = self.active.lock() {
            for (_, tok) in active.values() {
                tok.cancel();
            }
        }
    }

    pub fn remove_download(&self, track_id: u64) {
        let (removed_entry, cutoff_job_id) = {
            let Ok(_commit) = self.commit_lock.lock() else {
                return;
            };
            let _ = self.cancel_download(track_id);
            let removed = self.index.remove(track_id);
            let cutoff = self.next_job_id.load(Ordering::Acquire);
            (removed, cutoff)
        };
        let mgr = self.clone();
        self.rt.spawn(async move {
            let mgr_bg = mgr.clone();
            let _ = tokio::task::spawn_blocking(move || {
                let Ok(_commit) = mgr_bg.commit_lock.lock() else {
                    return;
                };
                let superseded = mgr_bg
                    .active
                    .lock()
                    .ok()
                    .is_some_and(|g| g.get(&track_id).is_some_and(|(id, _)| *id > cutoff_job_id));
                if superseded {
                    return;
                }
                let db_item = mgr_bg.db.get_download_by_track_id(track_id).ok().flatten();
                let _ = mgr_bg.db.delete_download(track_id);
                let _ = mgr_bg.index.remove(track_id);
                if let Some(entry) = removed_entry {
                    let _ = std::fs::remove_file(&entry.audio_path);
                    if let Some(cover) = entry.cover_path {
                        let _ = std::fs::remove_file(cover);
                    }
                }
                if let Some(item) = db_item {
                    let _ = std::fs::remove_file(&item.audio_path);
                    if let Some(cover) = item.cover_path {
                        let _ = std::fs::remove_file(cover);
                    }
                }
                mgr_bg.emit(DownloadEvent::Removed { track_id });
            })
            .await;
        });
    }

    pub fn clear_all_downloads(&self) {
        let cutoff_job_id = {
            let Ok(_commit) = self.commit_lock.lock() else {
                return;
            };
            self.cancel_all();
            self.index.clear();
            self.next_job_id.load(Ordering::Acquire)
        };
        let mgr = self.clone();
        self.rt.spawn(async move {
            let mgr_bg = mgr.clone();
            let _ = tokio::task::spawn_blocking(move || {
                let Ok(_commit) = mgr_bg.commit_lock.lock() else {
                    return;
                };
                let mut keep_ids = HashSet::new();
                if let Ok(active) = mgr_bg.active.lock() {
                    for (&tid, (jid, tok)) in active.iter() {
                        if *jid <= cutoff_job_id {
                            tok.cancel();
                        } else {
                            keep_ids.insert(tid);
                        }
                    }
                }
                let rows = mgr_bg.db.list_downloads().unwrap_or_default();
                let mut removed_count = 0usize;
                for item in rows {
                    if keep_ids.contains(&item.track_id) {
                        continue;
                    }
                    if mgr_bg.db.delete_download(item.track_id).unwrap_or(false) {
                        removed_count += 1;
                    }
                    let _ = mgr_bg.index.remove(item.track_id);
                    let _ = std::fs::remove_file(&item.audio_path);
                    if let Some(cover) = item.cover_path {
                        let _ = std::fs::remove_file(cover);
                    }
                }
                if keep_ids.is_empty() {
                    mgr_bg.index.clear();
                }
                for sub in ["audio", "covers"] {
                    let dir = mgr_bg.root_dir.join(sub);
                    if let Ok(rd) = std::fs::read_dir(&dir) {
                        for entry in rd.flatten() {
                            let path = entry.path();
                            if path.is_file()
                                && !path_track_id(&path)
                                    .is_some_and(|tid| keep_ids.contains(&tid))
                            {
                                let _ = std::fs::remove_file(&path);
                            }
                        }
                    }
                }
                mgr_bg.emit(DownloadEvent::ClearedAll { removed_count });
            })
            .await;
        });
    }

    pub fn reconcile_missing_track(&self, track_id: u64) {
        let cutoff_job_id = {
            let Ok(_commit) = self.commit_lock.lock() else {
                return;
            };
            self.index.remove(track_id);
            self.next_job_id.load(Ordering::Acquire)
        };
        let mgr = self.clone();
        self.rt.spawn(async move {
            let mgr_bg = mgr.clone();
            let _ = tokio::task::spawn_blocking(move || {
                let Ok(_commit) = mgr_bg.commit_lock.lock() else {
                    return;
                };
                let superseded = mgr_bg
                    .active
                    .lock()
                    .ok()
                    .is_some_and(|g| g.get(&track_id).is_some_and(|(id, _)| *id > cutoff_job_id));
                if superseded || mgr_bg.index.contains(track_id) {
                    return;
                }
                let _ = mgr_bg.db.delete_download(track_id);
                mgr_bg.emit(DownloadEvent::Removed { track_id });
            })
            .await;
        });
    }

    async fn run_job(
        &self,
        mut track: Track,
        playlist_id: Option<String>,
        job_id: u64,
        cancel: CancellationToken,
        was_stale: bool,
    ) {
        let track_id = track.id;
        let result = self
            .execute_job(&mut track, playlist_id, job_id, &cancel, was_stale)
            .await;

        match result {
            Ok(item) => {
                // Commit, active-map removal, and Completed emission already ran atomically under commit_lock.
                info!(
                    track_id = item.track_id,
                    title = %item.title,
                    bytes = item.file_bytes,
                    path = %item.audio_path,
                    "download completed"
                );
            }
            Err(JobError::Cancelled) => {
                if let Ok(_commit) = self.commit_lock.lock() {
                    if let Ok(mut active) = self.active.lock() {
                        if active.get(&track_id).is_some_and(|(id, _)| *id == job_id) {
                            active.remove(&track_id);
                        }
                    }
                    self.emit(DownloadEvent::Cancelled { track_id });
                }
                debug!(track_id, "download cancelled");
            }
            Err(JobError::Failed(error)) => {
                if let Ok(_commit) = self.commit_lock.lock() {
                    if let Ok(mut active) = self.active.lock() {
                        if active.get(&track_id).is_some_and(|(id, _)| *id == job_id) {
                            active.remove(&track_id);
                        }
                    }
                    self.emit(DownloadEvent::Failed {
                        track_id,
                        title: track.title.clone(),
                        error: error.clone(),
                    });
                }
                warn!(track_id, title = %track.title, error = %error, "download failed");
            }
        }
    }

    async fn execute_job(
        &self,
        track: &mut Track,
        playlist_id: Option<String>,
        job_id: u64,
        cancel: &CancellationToken,
        was_stale: bool,
    ) -> Result<DownloadedTrack, JobError> {
        let _permit = tokio::select! {
            _ = cancel.cancelled() => return Err(JobError::Cancelled),
            res = Arc::clone(&self.semaphore).acquire_owned() => {
                res.map_err(|_| JobError::Failed("download queue closed".to_string()))?
            }
        };
        if cancel.is_cancelled() {
            return Err(JobError::Cancelled);
        }
        self.emit(DownloadEvent::Progress {
            track_id: track.id,
            bytes_downloaded: 0,
            total_bytes: None,
            progress: 0.0,
        });

        let audio_dir = self.audio_dir();
        let covers_dir = self.covers_dir();
        let audio_dir_mkdir = audio_dir.clone();
        let covers_dir_mkdir = covers_dir.clone();
        let stale_cleanup = was_stale.then(|| (self.db.clone(), track.id));
        tokio::task::spawn_blocking(move || {
            if let Some((db, tid)) = stale_cleanup {
                let _ = db.delete_download(tid);
            }
            std::fs::create_dir_all(&audio_dir_mkdir)?;
            std::fs::create_dir_all(&covers_dir_mkdir)
        })
        .await
        .map_err(|e| JobError::Failed(format!("mkdir join failed: {e}")))?
        .map_err(|e| JobError::Failed(format!("failed to create downloads dir: {e}")))?;

        if track.transcodings.is_empty() {
            match self.sc.fetch_tracks_by_ids(&[track.id], cancel).await {
                Ok(mut fetched) => {
                    if let Some(hydrated) = fetched.pop() {
                        if !hydrated.transcodings.is_empty() {
                            track.transcodings = hydrated.transcodings;
                        }
                        if track.artwork_url.is_none() {
                            track.artwork_url = hydrated.artwork_url;
                        }
                        if track.permalink_url.is_empty() {
                            track.permalink_url = hydrated.permalink_url;
                        }
                    }
                }
                Err(ScError::Cancelled) => return Err(JobError::Cancelled),
                Err(err) => {
                    return Err(JobError::Failed(format!(
                        "failed to fetch track metadata: {err}"
                    )));
                }
            }
        }

        let opus_supported = supports_ogg_opus();
        let ranked: Vec<_> = rank_transcodings_with_opus(&track.transcodings, opus_supported)
            .into_iter()
            .filter(|t| !is_encrypted_transcoding(t) && !t.snipped)
            .cloned()
            .collect();
        if ranked.is_empty() {
            return Err(JobError::Failed(
                "Không có luồng âm thanh khả dụng để tải xuống".to_string(),
            ));
        }

        let mut last_err = String::new();
        let mut downloaded_audio: Option<(PartFileGuard, PathBuf, u64, String, StreamInfo)> = None;

        for transcoding in &ranked {
            if cancel.is_cancelled() {
                return Err(JobError::Cancelled);
            }

            let stream_info = match self
                .sc
                .resolve_transcoding_stream_url(transcoding, cancel)
                .await
            {
                Ok(Some(info)) => info,
                Ok(None) => {
                    last_err = "stream unavailable (401/403/404)".to_string();
                    continue;
                }
                Err(ScError::Cancelled) => return Err(JobError::Cancelled),
                Err(err) => {
                    last_err = format!("stream resolve error: {err}");
                    continue;
                }
            };

            if let Err(err) = self.sc.is_allowed_media_url(&stream_info.url) {
                last_err = format!("blocked untrusted stream URL: {err}");
                continue;
            }

            let part_path = audio_dir.join(format!("{}.part", track.id));
            let _ = std::fs::remove_file(&part_path);
            let part_guard = PartFileGuard::new(part_path.clone());

            let dl_res = match stream_info.protocol {
                StreamProtocol::Progressive => {
                    self.download_progressive(track.id, &stream_info, &part_path, cancel)
                        .await
                }
                StreamProtocol::Hls => {
                    self.download_hls(track.id, &stream_info, &part_path, cancel)
                        .await
                }
            };

            match dl_res {
                Ok((file_bytes, ext)) => {
                    if cancel.is_cancelled() {
                        return Err(JobError::Cancelled);
                    }
                    let verify_path = part_path.clone();
                    let verify_ext = ext.clone();
                    let verify_mime = stream_info.mime_type.clone();
                    let probe_res = tokio::task::spawn_blocking(move || {
                        verify_local_audio_file(&verify_path, Some(&verify_ext), Some(&verify_mime))
                    })
                    .await
                    .map_err(|e| JobError::Failed(format!("probe join failed: {e}")))?;

                    match probe_res {
                        Ok(_sample_rate) => {
                            let target_path = audio_dir.join(format!("{}.{ext}", track.id));
                            downloaded_audio =
                                Some((part_guard, target_path, file_bytes, ext, stream_info));
                            break;
                        }
                        Err(err) => {
                            warn!(
                                track_id = track.id,
                                error = %err,
                                "downloaded audio failed symphonia verification; trying next candidate"
                            );
                            last_err = err;
                            drop(part_guard);
                        }
                    }
                }
                Err(JobError::Cancelled) => return Err(JobError::Cancelled),
                Err(JobError::Failed(err)) => {
                    last_err = err;
                    drop(part_guard);
                }
            }
        }

        let (mut audio_part_guard, audio_target_path, file_bytes, _ext, stream_info) =
            downloaded_audio.ok_or_else(|| {
                JobError::Failed(if last_err.is_empty() {
                    "Tải xuống thất bại".to_string()
                } else {
                    last_err
                })
            })?;

        if cancel.is_cancelled() {
            return Err(JobError::Cancelled);
        }

        // Best-effort cover download (never fails audio download).
        let cover_path = self
            .download_cover_best_effort(track.id, track.artwork_url.as_deref(), &covers_dir, cancel)
            .await;

        if cancel.is_cancelled() {
            if let Some(ref c) = cover_path {
                let _ = std::fs::remove_file(c);
            }
            return Err(JobError::Cancelled);
        }

        let part_src = audio_part_guard
            .path()
            .cloned()
            .ok_or_else(|| JobError::Failed("missing part file".to_string()))?;

        let audio_path_str = audio_target_path.to_string_lossy().into_owned();
        let cover_path_str = cover_path.as_ref().map(|p| p.to_string_lossy().into_owned());
        let downloaded_at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);

        let item = DownloadedTrack {
            track_id: track.id,
            title: track.title.clone(),
            artist: track.artist.clone(),
            artist_url: (!track.permalink_url.trim().is_empty())
                .then(|| track.permalink_url.clone()),
            artwork_url: track.artwork_url.clone(),
            duration_ms: track.duration_ms,
            audio_path: audio_path_str,
            cover_path: cover_path_str,
            preset: stream_info.preset.clone(),
            mime: Some(stream_info.mime_type.clone()),
            file_bytes,
            downloaded_at,
            playlist_id,
        };

        let mgr_commit = self.clone();
        let item_commit = item.clone();
        let cancel_commit = cancel.clone();
        let target_dst = audio_target_path.clone();
        let cover_commit = cover_path.clone();
        // Hold `commit_lock` across rename + DB + index + active removal + Completed emit so
        // `remove_download` / `clear_all_downloads` can never interleave and leave ghost state.
        let commit_res = tokio::task::spawn_blocking(move || -> Result<bool, String> {
            let _commit = mgr_commit
                .commit_lock
                .lock()
                .map_err(|_| "commit lock poisoned".to_string())?;
            if cancel_commit.is_cancelled() {
                if let Some(ref cover) = cover_commit {
                    let _ = std::fs::remove_file(cover);
                }
                return Ok(false);
            }
            atomic_replace_file(&part_src, &target_dst).map_err(|e| {
                if let Some(ref cover) = cover_commit {
                    let _ = std::fs::remove_file(cover);
                }
                format!("atomic audio commit failed: {e}")
            })?;
            if let Err(e) = mgr_commit.db.upsert_download(&item_commit) {
                let _ = std::fs::remove_file(&target_dst);
                if let Some(ref cover) = cover_commit {
                    let _ = std::fs::remove_file(cover);
                }
                return Err(format!("failed to save download record: {e}"));
            }
            mgr_commit.index.insert(
                item_commit.track_id,
                LocalDownloadEntry {
                    audio_path: target_dst,
                    cover_path: cover_commit,
                    mime: item_commit.mime.clone(),
                    preset: item_commit.preset.clone(),
                },
            );
            if let Ok(mut active) = mgr_commit.active.lock() {
                if active
                    .get(&item_commit.track_id)
                    .is_some_and(|(id, _)| *id == job_id)
                {
                    active.remove(&item_commit.track_id);
                }
            }
            mgr_commit.emit(DownloadEvent::Completed { item: item_commit });
            Ok(true)
        })
        .await
        .map_err(|e| JobError::Failed(format!("commit join failed: {e}")))?
        .map_err(JobError::Failed)?;

        if !commit_res {
            return Err(JobError::Cancelled);
        }
        audio_part_guard.disarm();

        Ok(item)
    }

    async fn download_progressive(
        &self,
        track_id: u64,
        stream_info: &StreamInfo,
        part_path: &Path,
        cancel: &CancellationToken,
    ) -> Result<(u64, String), JobError> {
        let validated = self
            .sc
            .is_allowed_media_url(&stream_info.url)
            .map_err(|e| JobError::Failed(format!("invalid stream URL: {e}")))?;

        let mut resp = send_request_with_cancel(
            self.sc.http_client().get(validated),
            cancel,
            "audio stream",
        )
        .await?;

        self.sc
            .is_allowed_media_url(resp.url().as_str())
            .map_err(|e| JobError::Failed(format!("blocked cross-host stream redirect: {e}")))?;

        if !resp.status().is_success() {
            return Err(JobError::Failed(format!(
                "HTTP {} downloading audio",
                resp.status()
            )));
        }

        let total_bytes = resp.content_length();
        if let Some(len) = total_bytes {
            if len > MAX_AUDIO_DOWNLOAD_BYTES {
                return Err(JobError::Failed(format!(
                    "audio exceeds max size cap ({len} bytes)"
                )));
            }
        }

        let ext = ext_from_mime_and_preset(&stream_info.mime_type, stream_info.preset.as_deref());
        let file = File::create(part_path)
            .map_err(|e| JobError::Failed(format!("failed to create .part file: {e}")))?;
        let mut writer = BufWriter::with_capacity(64 * 1024, file);
        let mut downloaded: u64 = 0;
        let mut reporter = ProgressThrottle::new(track_id, self);

        loop {
            let chunk = next_chunk_with_cancel(&mut resp, cancel, "audio stream").await?;
            let Some(bytes) = chunk else {
                break;
            };
            let next_total = downloaded.saturating_add(bytes.len() as u64);
            if next_total > MAX_AUDIO_DOWNLOAD_BYTES {
                return Err(JobError::Failed(
                    "audio stream exceeded max download size limit".to_string(),
                ));
            }
            writer
                .write_all(&bytes)
                .map_err(|e| JobError::Failed(format!("disk write error: {e}")))?;
            downloaded = next_total;

            let progress = match total_bytes {
                Some(total) if total > 0 => (downloaded as f32 / total as f32).clamp(0.0, 0.99),
                _ => 0.0,
            };
            reporter.maybe_emit(downloaded, total_bytes, progress);
        }

        tokio::task::spawn_blocking(move || flush_and_sync_writer(writer))
            .await
            .map_err(|e| JobError::Failed(format!("disk sync join error: {e}")))??;
        if downloaded == 0 {
            return Err(JobError::Failed("downloaded audio stream was empty".to_string()));
        }
        Ok((downloaded, ext.to_string()))
    }

    async fn download_hls(
        &self,
        track_id: u64,
        stream_info: &StreamInfo,
        part_path: &Path,
        cancel: &CancellationToken,
    ) -> Result<(u64, String), JobError> {
        let validated_m3u8 = self
            .sc
            .is_allowed_media_url(&stream_info.url)
            .map_err(|e| JobError::Failed(format!("invalid HLS playlist URL: {e}")))?;

        let m3u8_resp = send_request_with_cancel(
            self.sc.http_client().get(validated_m3u8),
            cancel,
            "HLS playlist",
        )
        .await?;
        let final_m3u8_url = m3u8_resp.url().clone();
        self.sc
            .is_allowed_media_url(final_m3u8_url.as_str())
            .map_err(|e| JobError::Failed(format!("blocked HLS playlist redirect: {e}")))?;
        if !m3u8_resp.status().is_success() {
            return Err(JobError::Failed(format!(
                "HTTP {} fetching HLS playlist",
                m3u8_resp.status()
            )));
        }
        let playlist_bytes =
            read_response_bytes_capped(m3u8_resp, MAX_HLS_PLAYLIST_BYTES, cancel, "HLS playlist")
                .await?;
        let playlist_text = String::from_utf8_lossy(&playlist_bytes);
        let playlist = parse_m3u8_playlist(&playlist_text, final_m3u8_url.as_str());
        if playlist.segments.is_empty() {
            return Err(JobError::Failed("HLS playlist contained 0 segments".to_string()));
        }
        if playlist.segments.len() > MAX_HLS_SEGMENTS {
            return Err(JobError::Failed(format!(
                "HLS playlist exceeded segment limit ({})",
                playlist.segments.len()
            )));
        }

        if let Some(ref init_url) = playlist.init_map_url {
            self.sc
                .is_allowed_media_url(init_url)
                .map_err(|e| JobError::Failed(format!("blocked HLS init URL: {e}")))?;
        }
        for seg in &playlist.segments {
            self.sc
                .is_allowed_media_url(&seg.url)
                .map_err(|e| JobError::Failed(format!("blocked HLS segment URL: {e}")))?;
        }

        let file = File::create(part_path)
            .map_err(|e| JobError::Failed(format!("failed to create .part file: {e}")))?;
        let mut writer = BufWriter::with_capacity(64 * 1024, file);
        let mut stream_offset: u64 = 0;
        let has_init_map = playlist.init_map_url.is_some();
        let mut detected_ext: Option<&'static str> = None;

        if let Some(ref init_url) = playlist.init_map_url {
            let init_bytes = self
                .fetch_validated_bytes(init_url, MAX_HLS_SEGMENT_BYTES, cancel, "HLS init")
                .await?;
            if init_bytes.is_empty() {
                return Err(JobError::Failed("empty HLS init segment".to_string()));
            }
            if stream_offset.saturating_add(init_bytes.len() as u64) > MAX_AUDIO_DOWNLOAD_BYTES {
                return Err(JobError::Failed("HLS download exceeded size cap".to_string()));
            }
            writer
                .write_all(&init_bytes)
                .map_err(|e| JobError::Failed(format!("disk write error: {e}")))?;
            stream_offset += init_bytes.len() as u64;
            detected_ext = Some("m4a");
        }

        let total_segs = playlist.segments.len();
        let mut reporter = ProgressThrottle::new(track_id, self);

        for (idx, seg) in playlist.segments.iter().enumerate() {
            if cancel.is_cancelled() {
                return Err(JobError::Cancelled);
            }
            let raw = self
                .fetch_validated_bytes(&seg.url, MAX_HLS_SEGMENT_BYTES, cancel, "HLS segment")
                .await?;

            if has_init_map || looks_like_fmp4_segment(&raw) {
                let mut patched = raw;
                patch_fmp4_segment_base_offsets(&mut patched, stream_offset);
                stream_offset = stream_offset
                    .checked_add(patched.len() as u64)
                    .filter(|n| *n <= MAX_AUDIO_DOWNLOAD_BYTES)
                    .ok_or_else(|| JobError::Failed("HLS download exceeded size cap".to_string()))?;
                writer
                    .write_all(&patched)
                    .map_err(|e| JobError::Failed(format!("disk write error: {e}")))?;
                detected_ext.get_or_insert("m4a");
            } else if is_mpeg_ts_segment(&raw) {
                let unpacked = unpack_mpeg_ts_audio(&raw).map_err(JobError::Failed)?;
                stream_offset = stream_offset
                    .checked_add(unpacked.len() as u64)
                    .filter(|n| *n <= MAX_AUDIO_DOWNLOAD_BYTES)
                    .ok_or_else(|| JobError::Failed("HLS download exceeded size cap".to_string()))?;
                writer
                    .write_all(&unpacked)
                    .map_err(|e| JobError::Failed(format!("disk write error: {e}")))?;
                if detected_ext.is_none() {
                    detected_ext = Some(if looks_like_adts_aac(&unpacked) {
                        "aac"
                    } else {
                        "mp3"
                    });
                }
            } else if raw.starts_with(b"OggS") {
                stream_offset = stream_offset
                    .checked_add(raw.len() as u64)
                    .filter(|n| *n <= MAX_AUDIO_DOWNLOAD_BYTES)
                    .ok_or_else(|| JobError::Failed("HLS download exceeded size cap".to_string()))?;
                writer
                    .write_all(&raw)
                    .map_err(|e| JobError::Failed(format!("disk write error: {e}")))?;
                detected_ext.get_or_insert("ogg");
            } else {
                let clean = skip_id3(&raw);
                if !clean.is_empty() {
                    stream_offset = stream_offset
                        .checked_add(clean.len() as u64)
                        .filter(|n| *n <= MAX_AUDIO_DOWNLOAD_BYTES)
                        .ok_or_else(|| {
                            JobError::Failed("HLS download exceeded size cap".to_string())
                        })?;
                    writer
                        .write_all(clean)
                        .map_err(|e| JobError::Failed(format!("disk write error: {e}")))?;
                }
                if detected_ext.is_none() {
                    detected_ext = Some(ext_from_mime_and_preset(
                        &stream_info.mime_type,
                        stream_info.preset.as_deref(),
                    ));
                }
            }

            let progress = ((idx + 1) as f32 / total_segs.max(1) as f32).clamp(0.0, 0.99);
            reporter.maybe_emit(stream_offset, None, progress);
        }

        tokio::task::spawn_blocking(move || flush_and_sync_writer(writer))
            .await
            .map_err(|e| JobError::Failed(format!("disk sync join error: {e}")))??;
        if stream_offset == 0 {
            return Err(JobError::Failed("assembled HLS stream was empty".to_string()));
        }
        let ext = detected_ext.unwrap_or_else(|| {
            ext_from_mime_and_preset(&stream_info.mime_type, stream_info.preset.as_deref())
        });
        Ok((stream_offset, ext.to_string()))
    }

    async fn fetch_validated_bytes(
        &self,
        url: &str,
        max_bytes: usize,
        cancel: &CancellationToken,
        label: &str,
    ) -> Result<Vec<u8>, JobError> {
        let parsed = self
            .sc
            .is_allowed_media_url(url)
            .map_err(|e| JobError::Failed(format!("blocked {label} URL: {e}")))?;
        let resp =
            send_request_with_cancel(self.sc.http_client().get(parsed), cancel, label).await?;
        self.sc
            .is_allowed_media_url(resp.url().as_str())
            .map_err(|e| JobError::Failed(format!("blocked {label} redirect: {e}")))?;
        if !resp.status().is_success() {
            return Err(JobError::Failed(format!(
                "HTTP {} fetching {label}",
                resp.status()
            )));
        }
        read_response_bytes_capped(resp, max_bytes, cancel, label).await
    }

    async fn download_cover_best_effort(
        &self,
        track_id: u64,
        artwork_url: Option<&str>,
        covers_dir: &Path,
        cancel: &CancellationToken,
    ) -> Option<PathBuf> {
        let raw = artwork_url?.trim();
        if raw.is_empty() || raw.contains("default_avatar") {
            return None;
        }
        let preferred = normalize_soundcloud_artwork_url(raw);
        let mut candidates = vec![preferred.clone()];
        if let Some(fallback) = fallback_soundcloud_artwork_url(&preferred) {
            candidates.push(fallback);
        } else if preferred != raw {
            candidates.push(raw.to_string());
        }

        let target = covers_dir.join(format!("{track_id}.jpg"));
        let part = covers_dir.join(format!("{track_id}.jpg.part"));

        for candidate in candidates {
            if cancel.is_cancelled() {
                return None;
            }
            let Ok(parsed) = self.sc.is_allowed_media_url(&candidate) else {
                continue;
            };
            let Ok(resp) = send_request_with_cancel(
                self.sc.artwork_http_client().get(parsed),
                cancel,
                "cover art",
            )
            .await
            else {
                continue;
            };
            if self.sc.is_allowed_media_url(resp.url().as_str()).is_err()
                || !resp.status().is_success()
            {
                continue;
            }
            let Ok(bytes) =
                read_response_bytes_capped(resp, MAX_COVER_DOWNLOAD_BYTES, cancel, "cover art")
                    .await
            else {
                continue;
            };
            if bytes.is_empty() {
                continue;
            }
            let part_clone = part.clone();
            let target_clone = target.clone();
            let saved = tokio::task::spawn_blocking(move || -> Result<(), ()> {
                if decode_image_bytes(&bytes, COVER_DECODE_BYTES).is_err() {
                    return Err(());
                }
                let mut guard = PartFileGuard::new(part_clone.clone());
                let file = File::create(&part_clone).map_err(|_| ())?;
                let mut writer = BufWriter::new(file);
                writer.write_all(&bytes).map_err(|_| ())?;
                writer.flush().map_err(|_| ())?;
                let inner = writer.into_inner().map_err(|_| ())?;
                inner.sync_all().map_err(|_| ())?;
                drop(inner);
                atomic_replace_file(&part_clone, &target_clone).map_err(|_| ())?;
                guard.disarm();
                Ok(())
            })
            .await
            .ok()
            .is_some_and(|r| r.is_ok());

            if saved {
                return Some(target);
            }
        }
        None
    }
}

enum JobError {
    Cancelled,
    Failed(String),
}

struct ProgressThrottle<'a> {
    track_id: u64,
    mgr: &'a DownloadManager,
    last_emit_at: Option<Instant>,
    last_progress: f32,
}

impl<'a> ProgressThrottle<'a> {
    fn new(track_id: u64, mgr: &'a DownloadManager) -> Self {
        Self {
            track_id,
            mgr,
            last_emit_at: None,
            last_progress: -1.0,
        }
    }

    fn maybe_emit(&mut self, bytes_downloaded: u64, total_bytes: Option<u64>, progress: f32) {
        let now = Instant::now();
        let time_due = self
            .last_emit_at
            .is_none_or(|t| now.saturating_duration_since(t) >= PROGRESS_MIN_INTERVAL);
        let delta_due =
            self.last_progress < 0.0 || (progress - self.last_progress).abs() >= PROGRESS_MIN_DELTA;
        if time_due || delta_due {
            self.last_emit_at = Some(now);
            self.last_progress = progress;
            self.mgr.emit(DownloadEvent::Progress {
                track_id: self.track_id,
                bytes_downloaded,
                total_bytes,
                progress,
            });
        }
    }
}

fn flush_and_sync_writer(mut writer: BufWriter<File>) -> Result<(), JobError> {
    writer
        .flush()
        .map_err(|e| JobError::Failed(format!("disk flush error: {e}")))?;
    let file = writer
        .into_inner()
        .map_err(|e| JobError::Failed(format!("disk flush error: {e}")))?;
    file.sync_all()
        .map_err(|e| JobError::Failed(format!("disk sync error: {e}")))?;
    Ok(())
}

async fn send_request_with_cancel(
    req: reqwest::RequestBuilder,
    cancel: &CancellationToken,
    label: &str,
) -> Result<reqwest::Response, JobError> {
    tokio::select! {
        biased;
        _ = cancel.cancelled() => Err(JobError::Cancelled),
        res = tokio::time::timeout(DOWNLOAD_CHUNK_TIMEOUT, req.send()) => match res {
            Ok(Ok(resp)) => Ok(resp),
            Ok(Err(err)) => Err(JobError::Failed(format!("{label} request error: {err}"))),
            Err(_) => Err(JobError::Failed(format!("{label} request timed out"))),
        },
    }
}

async fn next_chunk_with_cancel(
    resp: &mut reqwest::Response,
    cancel: &CancellationToken,
    label: &str,
) -> Result<Option<Vec<u8>>, JobError> {
    tokio::select! {
        biased;
        _ = cancel.cancelled() => Err(JobError::Cancelled),
        res = tokio::time::timeout(DOWNLOAD_CHUNK_TIMEOUT, resp.chunk()) => match res {
            Ok(Ok(Some(chunk))) => Ok(Some(chunk.to_vec())),
            Ok(Ok(None)) => Ok(None),
            Ok(Err(err)) => Err(JobError::Failed(format!("{label} read error: {err}"))),
            Err(_) => Err(JobError::Failed(format!("{label} stalled"))),
        },
    }
}

async fn read_response_bytes_capped(
    mut resp: reqwest::Response,
    max_bytes: usize,
    cancel: &CancellationToken,
    label: &str,
) -> Result<Vec<u8>, JobError> {
    if let Some(len) = resp.content_length() {
        if len > max_bytes as u64 {
            return Err(JobError::Failed(format!(
                "{label} exceeded {max_bytes} byte limit"
            )));
        }
    }
    let init_cap = usize::try_from(resp.content_length().unwrap_or(0))
        .unwrap_or(0)
        .min(256 * 1024);
    let mut out = Vec::with_capacity(init_cap);
    while let Some(chunk) = next_chunk_with_cancel(&mut resp, cancel, label).await? {
        if out.len().saturating_add(chunk.len()) > max_bytes {
            return Err(JobError::Failed(format!(
                "{label} exceeded {max_bytes} byte limit"
            )));
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

fn looks_like_adts_aac(data: &[u8]) -> bool {
    data.len() >= 7 && data[0] == 0xFF && (data[1] & 0xF6) == 0xF0
}

fn ext_from_mime_and_preset(mime_type: &str, preset: Option<&str>) -> &'static str {
    let mime = mime_type.to_ascii_lowercase();
    let preset = preset.unwrap_or("").to_ascii_lowercase();
    if mime.contains("opus") || preset.starts_with("opus") {
        if mime.contains("mp4") {
            "m4a"
        } else {
            "ogg"
        }
    } else if mime.contains("ogg") {
        "ogg"
    } else if mime.contains("mp4") || mime.contains("m4a") || preset.starts_with("aac") {
        "m4a"
    } else if mime.contains("aac") {
        "aac"
    } else if mime.contains("wav") {
        "wav"
    } else if mime.contains("flac") {
        "flac"
    } else {
        "mp3"
    }
}

pub const COVER_DECODE_BYTES: u64 = 64 * 1024 * 1024;
pub const WALLPAPER_DECODE_BYTES: u64 = 128 * 1024 * 1024;

pub fn decode_image(
    mut reader: image::ImageReader<impl std::io::BufRead + std::io::Seek>,
    max_alloc: u64,
) -> image::ImageResult<image::DynamicImage> {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(max_alloc);
    reader.limits(limits);
    reader.decode()
}

pub fn decode_image_bytes(bytes: &[u8], max_alloc: u64) -> image::ImageResult<image::DynamicImage> {
    let reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()?;
    decode_image(reader, max_alloc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_decode_accepts_jpeg_and_png_and_rejects_oversized_png() {
        let image = image::DynamicImage::new_rgb8(8, 4);
        for format in [image::ImageFormat::Jpeg, image::ImageFormat::Png] {
            let mut bytes = std::io::Cursor::new(Vec::new());
            image.write_to(&mut bytes, format).unwrap();
            let decoded = decode_image_bytes(bytes.get_ref(), COVER_DECODE_BYTES).unwrap();
            assert_eq!((decoded.width(), decoded.height()), (8, 4));
            assert!(matches!(
                decode_image_bytes(bytes.get_ref(), 16),
                Err(image::ImageError::Limits(_))
            ));
        }

        // PNG signature and valid IHDR for a 20,000 x 20,000 RGBA image.
        let png = [
            137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 78, 32, 0, 0, 78,
            32, 8, 6, 0, 0, 0, 227, 112, 70, 57,
        ];
        assert!(matches!(
            decode_image_bytes(&png, WALLPAPER_DECODE_BYTES),
            Err(image::ImageError::Limits(_))
        ));
    }

    #[test]
    fn explorer_select_arg_quotes_path() {
        let p = Path::new(r"C:\Users\a b\Downloads\x.m4a");
        assert_eq!(
            explorer_select_arg(p),
            "/select,\"C:\\Users\\a b\\Downloads\\x.m4a\""
        );
    }

    #[test]
    fn progress_interval_is_fast_enough_for_short_tracks() {
        assert!(PROGRESS_MIN_INTERVAL <= Duration::from_millis(50));
    }

    use crate::audio::decoder::spawn_local_file_decoder_verified;
    use crate::models::{StreamProtocol, Transcoding};
    use crate::sc_api::validate_media_url;
    use ringbuf::traits::Consumer;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    fn temp_test_dir(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "bong_dl_test_{tag}_{}_{}",
            std::process::id(),
            nanos
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn make_wav_bytes(frames: usize) -> Vec<u8> {
        let data_bytes = (frames * 4) as u32;
        let mut wav = Vec::with_capacity(44 + data_bytes as usize);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36u32 + data_bytes).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&48_000u32.to_le_bytes());
        wav.extend_from_slice(&192_000u32.to_le_bytes());
        wav.extend_from_slice(&4u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_bytes.to_le_bytes());
        for i in 0..frames {
            let s = if i % 40 < 20 { 7_000i16 } else { -7_000i16 };
            wav.extend_from_slice(&s.to_le_bytes());
            wav.extend_from_slice(&s.to_le_bytes());
        }
        wav
    }

    fn mp4_box(box_type: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let size = (8 + payload.len()) as u32;
        let mut out = Vec::with_capacity(size as usize);
        out.extend_from_slice(&size.to_be_bytes());
        out.extend_from_slice(box_type);
        out.extend_from_slice(payload);
        out
    }

    fn mp4_fullbox(box_type: &[u8; 4], version: u8, flags: u32, payload: &[u8]) -> Vec<u8> {
        let mut inner = Vec::with_capacity(4 + payload.len());
        inner.push(version);
        inner.extend_from_slice(&flags.to_be_bytes()[1..4]);
        inner.extend_from_slice(payload);
        mp4_box(box_type, &inner)
    }

    fn build_fmp4_init_and_segments() -> (Vec<u8>, Vec<u8>, Vec<u8>) {
        let ftyp = mp4_box(b"ftyp", b"isom\x00\x00\x02\x00isomiso6");
        let mut mvhd_payload = vec![0u8; 96];
        mvhd_payload[8..12].copy_from_slice(&44_100u32.to_be_bytes());
        mvhd_payload[92..96].copy_from_slice(&2u32.to_be_bytes());
        let mvhd = mp4_fullbox(b"mvhd", 0, 0, &mvhd_payload);

        let mut tkhd_payload = vec![0u8; 80];
        tkhd_payload[8..12].copy_from_slice(&1u32.to_be_bytes());
        let tkhd = mp4_fullbox(b"tkhd", 0, 0x000007, &tkhd_payload);

        let mut mdhd_payload = vec![0u8; 20];
        mdhd_payload[8..12].copy_from_slice(&44_100u32.to_be_bytes());
        let mdhd = mp4_fullbox(b"mdhd", 0, 0, &mdhd_payload);
        let hdlr = mp4_fullbox(
            b"hdlr",
            0,
            0,
            b"\x00\x00\x00\x00soun\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00SoundHandler\x00",
        );
        let esds_payload = [
            0x03, 0x19, 0x00, 0x01, 0x00, 0x04, 0x11, 0x40, 0x15, 0x00, 0x00, 0x00, 0x00, 0x02,
            0x71, 0x00, 0x00, 0x02, 0x71, 0x00, 0x05, 0x02, 0x12, 0x10, 0x06, 0x01, 0x02,
        ];
        let esds = mp4_fullbox(b"esds", 0, 0, &esds_payload);
        let mut mp4a_payload = vec![0u8; 28];
        mp4a_payload[6..8].copy_from_slice(&1u16.to_be_bytes());
        mp4a_payload[16..18].copy_from_slice(&2u16.to_be_bytes());
        mp4a_payload[18..20].copy_from_slice(&16u16.to_be_bytes());
        mp4a_payload[24..28].copy_from_slice(&(44_100u32 << 16).to_be_bytes());
        mp4a_payload.extend_from_slice(&esds);
        let mp4a = mp4_box(b"mp4a", &mp4a_payload);
        let mut stsd_payload = vec![0u8; 4];
        stsd_payload[0..4].copy_from_slice(&1u32.to_be_bytes());
        stsd_payload.extend_from_slice(&mp4a);
        let stsd = mp4_fullbox(b"stsd", 0, 0, &stsd_payload);
        let stts = mp4_fullbox(b"stts", 0, 0, &0u32.to_be_bytes());
        let stsc = mp4_fullbox(b"stsc", 0, 0, &0u32.to_be_bytes());
        let stsz = mp4_fullbox(b"stsz", 0, 0, &[0u8; 8]);
        let stco = mp4_fullbox(b"stco", 0, 0, &0u32.to_be_bytes());
        let mut stbl_inner = Vec::new();
        for b in [&stsd, &stts, &stsc, &stsz, &stco] {
            stbl_inner.extend_from_slice(b);
        }
        let stbl = mp4_box(b"stbl", &stbl_inner);
        let smhd = mp4_fullbox(b"smhd", 0, 0, &[0u8; 4]);
        let dref = mp4_fullbox(
            b"dref",
            0,
            0,
            &[0, 0, 0, 1, 0, 0, 0, 12, b'u', b'r', b'l', b' ', 0, 0, 0, 1],
        );
        let dinf = mp4_box(b"dinf", &dref);
        let mut minf_inner = smhd;
        minf_inner.extend_from_slice(&dinf);
        minf_inner.extend_from_slice(&stbl);
        let minf = mp4_box(b"minf", &minf_inner);
        let mut mdia_inner = mdhd;
        mdia_inner.extend_from_slice(&hdlr);
        mdia_inner.extend_from_slice(&minf);
        let mdia = mp4_box(b"mdia", &mdia_inner);
        let mut trak_inner = tkhd;
        trak_inner.extend_from_slice(&mdia);
        let trak = mp4_box(b"trak", &trak_inner);

        let mut trex_payload = Vec::new();
        trex_payload.extend_from_slice(&1u32.to_be_bytes());
        trex_payload.extend_from_slice(&1u32.to_be_bytes());
        trex_payload.extend_from_slice(&1024u32.to_be_bytes());
        trex_payload.extend_from_slice(&0u32.to_be_bytes());
        trex_payload.extend_from_slice(&0u32.to_be_bytes());
        let trex = mp4_fullbox(b"trex", 0, 0, &trex_payload);
        let mvex = mp4_box(b"mvex", &trex);

        let mut moov_inner = mvhd;
        moov_inner.extend_from_slice(&trak);
        moov_inner.extend_from_slice(&mvex);
        let moov = mp4_box(b"moov", &moov_inner);
        let mut init = ftyp;
        init.extend_from_slice(&moov);

        // Valid minimal 44.1 kHz stereo AAC-LC silent frame (6 bytes).
        const SILENT_AAC_FRAME: [u8; 6] = [0x21, 0x10, 0x04, 0x60, 0x8C, 0x1C];
        let make_seg = |seq: u32, stale_bdo: u64| -> Vec<u8> {
            let sample_count = 16u32;
            let mfhd = mp4_fullbox(b"mfhd", 0, 0, &seq.to_be_bytes());
            let mut tfhd_p = Vec::new();
            tfhd_p.extend_from_slice(&1u32.to_be_bytes());
            tfhd_p.extend_from_slice(&stale_bdo.to_be_bytes());
            let tfhd = mp4_fullbox(b"tfhd", 0, 0x000001, &tfhd_p);

            let build_moof = |data_off: i32| {
                let mut trun_p = Vec::new();
                trun_p.extend_from_slice(&sample_count.to_be_bytes());
                trun_p.extend_from_slice(&data_off.to_be_bytes());
                for _ in 0..sample_count {
                    trun_p.extend_from_slice(&(SILENT_AAC_FRAME.len() as u32).to_be_bytes());
                }
                let trun = mp4_fullbox(b"trun", 0, 0x000201, &trun_p);
                let mut traf_p = tfhd.clone();
                traf_p.extend_from_slice(&trun);
                let traf = mp4_box(b"traf", &traf_p);
                let mut moof_p = mfhd.clone();
                moof_p.extend_from_slice(&traf);
                mp4_box(b"moof", &moof_p)
            };
            let moof_sz = build_moof(0).len();
            let moof = build_moof((moof_sz + 8) as i32);
            let mut sample_payload = Vec::with_capacity(SILENT_AAC_FRAME.len() * sample_count as usize);
            for _ in 0..sample_count {
                sample_payload.extend_from_slice(&SILENT_AAC_FRAME);
            }
            let mdat = mp4_box(b"mdat", &sample_payload);
            let mut seg = moof;
            seg.extend_from_slice(&mdat);
            seg
        };

        (init, make_seg(1, 0), make_seg(2, 999_999))
    }

    fn make_jpeg_bytes() -> Vec<u8> {
        let mut img = image::RgbImage::new(4, 4);
        for p in img.pixels_mut() {
            *p = image::Rgb([220, 64, 96]);
        }
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Jpeg).unwrap();
        out.into_inner()
    }

    #[test]
    fn atomic_replace_orphan_part_sweep_and_missing_file_reconciliation() {
        let root = temp_test_dir("reconcile");
        let audio_dir = root.join("audio");
        let covers_dir = root.join("covers");
        std::fs::create_dir_all(&audio_dir).unwrap();
        std::fs::create_dir_all(&covers_dir).unwrap();

        // 1. Atomic replace overwrites existing file cleanly and removes `.part`.
        let target = audio_dir.join("111.mp3");
        std::fs::write(&target, b"old-bytes").unwrap();
        let part = audio_dir.join("111.part");
        std::fs::write(&part, b"new-audio-bytes").unwrap();
        atomic_replace_file(&part, &target).unwrap();
        assert!(!part.exists());
        assert_eq!(std::fs::read(&target).unwrap(), b"new-audio-bytes");

        // 2. Orphan `.part` files in audio/ and covers/ are swept; valid files stay.
        let orphan_a = audio_dir.join("999.part");
        let orphan_c = covers_dir.join("999.jpg.part");
        std::fs::write(&orphan_a, b"partial").unwrap();
        std::fs::write(&orphan_c, b"partial-cover").unwrap();

        let db = Db::open_in_memory().unwrap();
        let valid_cover = covers_dir.join("111.jpg");
        std::fs::write(&valid_cover, b"jpg").unwrap();
        db.upsert_download(&DownloadedTrack {
            track_id: 111,
            title: "Keep".into(),
            artist: "A".into(),
            artist_url: None,
            artwork_url: None,
            duration_ms: 1000,
            audio_path: target.to_string_lossy().into_owned(),
            cover_path: Some(valid_cover.to_string_lossy().into_owned()),
            preset: Some("mp3_0_0".into()),
            mime: Some("audio/mpeg".into()),
            file_bytes: 15,
            downloaded_at: 10,
            playlist_id: None,
        })
        .unwrap();

        // Missing file row (222) + orphan cover should be reconciled out of SQLite.
        let ghost_cover = covers_dir.join("222.jpg");
        std::fs::write(&ghost_cover, b"ghost-cover").unwrap();
        db.upsert_download(&DownloadedTrack {
            track_id: 222,
            title: "Ghost".into(),
            artist: "B".into(),
            artist_url: None,
            artwork_url: None,
            duration_ms: 1000,
            audio_path: audio_dir.join("222.mp3").to_string_lossy().into_owned(),
            cover_path: Some(ghost_cover.to_string_lossy().into_owned()),
            preset: None,
            mime: None,
            file_bytes: 500,
            downloaded_at: 20,
            playlist_id: None,
        })
        .unwrap();

        let index = DownloadIndex::new();
        let stale = reconcile_storage(&db, &root, &index);
        assert_eq!(stale, vec![222]);
        assert!(!orphan_a.exists());
        assert!(!orphan_c.exists());
        assert!(!ghost_cover.exists());
        assert!(target.exists());
        assert!(valid_cover.exists());
        assert!(index.contains(111));
        assert!(!index.contains(222));
        assert!(db.get_download_by_track_id(222).unwrap().is_none());
        assert!(db.get_download_by_track_id(111).unwrap().is_some());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn validate_media_url_blocks_untrusted_and_allows_cdn_and_api_base() {
        let base = reqwest::Url::parse("http://127.0.0.1:45123").unwrap();
        assert!(validate_media_url("https://cf-hls-media.sndcdn.com/media/1.m4a", Some(&base)).is_ok());
        assert!(validate_media_url("https://i1.sndcdn.com/artworks-1-t300x300.jpg", Some(&base)).is_ok());
        assert!(validate_media_url("https://d123.cloudfront.net/seg.ts", Some(&base)).is_ok());
        assert!(validate_media_url("https://a.akamaized.net/seg.mp3", Some(&base)).is_ok());
        assert!(validate_media_url("http://127.0.0.1:45123/stream.wav", Some(&base)).is_ok());

        assert!(validate_media_url("http://cf-media.sndcdn.com/1.mp3", Some(&base)).is_err());
        assert!(validate_media_url("https://evil.example.com/1.mp3", Some(&base)).is_err());
        assert!(validate_media_url("https://user:pass@cf-media.sndcdn.com/1.mp3", Some(&base)).is_err());
    }

    #[test]
    fn progressive_download_writes_audio_and_cover_atomically_and_verifies_symphonia() {
        let root = temp_test_dir("progressive");
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let wav = make_wav_bytes(12_000);
        let jpg = make_jpeg_bytes();

        rt.block_on(async {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let base = format!("http://127.0.0.1:{}", addr.port());
            let srv_cancel = CancellationToken::new();
            let srv_cancel_c = srv_cancel.clone();
            let base_srv = base.clone();
            let wav_srv = wav.clone();
            let jpg_srv = jpg.clone();

            tokio::spawn(async move {
                loop {
                    let accepted = tokio::select! {
                        _ = srv_cancel_c.cancelled() => break,
                        res = listener.accept() => res,
                    };
                    let Ok((mut sock, _)) = accepted else { break };
                    let b = base_srv.clone();
                    let w = wav_srv.clone();
                    let j = jpg_srv.clone();
                    tokio::spawn(async move {
                        let mut buf = [0u8; 2048];
                        let Ok(n) = sock.read(&mut buf).await else { return };
                        let req = String::from_utf8_lossy(&buf[..n]);
                        let path = req
                            .lines()
                            .next()
                            .and_then(|l| l.split_whitespace().nth(1))
                            .unwrap_or("/");
                        if path.starts_with("/resolve-prog") {
                            let body = format!(r#"{{"url":"{b}/audio.wav"}}"#);
                            let resp = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                body.len(),
                                body
                            );
                            let _ = sock.write_all(resp.as_bytes()).await;
                        } else if path.starts_with("/audio.wav") {
                            let hdr = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: audio/wav\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                w.len()
                            );
                            let _ = sock.write_all(hdr.as_bytes()).await;
                            let _ = sock.write_all(&w).await;
                        } else if path.starts_with("/art") {
                            let hdr = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                j.len()
                            );
                            let _ = sock.write_all(hdr.as_bytes()).await;
                            let _ = sock.write_all(&j).await;
                        } else {
                            let _ = sock.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n").await;
                        }
                    });
                }
            });

            let db = Db::open_in_memory().unwrap();
            db.set_cached_client_id("dl-prog-cid").unwrap();
            let sc = ScClient::new_with_api_base(db.clone(), &base).unwrap();
            let (mgr, rx) =
                DownloadManager::new(root.clone(), db.clone(), sc, tokio::runtime::Handle::current());

            let track = Track {
                id: 5001,
                title: "Progressive Song".into(),
                artist: "Artist P".into(),
                duration_ms: 250,
                artwork_url: Some(format!("{base}/art-large.jpg")),
                waveform_url: None,
                permalink_url: "https://soundcloud.com/p/5001".into(),
                transcodings: vec![Transcoding {
                    url: format!("{base}/resolve-prog"),
                    protocol: StreamProtocol::Progressive,
                    mime_type: "audio/wav".into(),
                    quality: "hq".into(),
                    preset: None,
                    snipped: false,
                }],
            };

            assert!(mgr.enqueue(track.clone(), None));
            assert!(!mgr.enqueue(track.clone(), None), "duplicate enqueue must be ignored");

            let mut completed: Option<DownloadedTrack> = None;
            for _ in 0..100 {
                while let Ok(ev) = rx.try_recv() {
                    if let DownloadEvent::Completed { item } = ev {
                        completed = Some(item);
                    }
                }
                if completed.is_some() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            let item = completed.expect("progressive download must complete");
            assert_eq!(item.track_id, 5001);
            assert_eq!(item.file_bytes, wav.len() as u64);
            assert!(Path::new(&item.audio_path).is_file());
            assert!(item.cover_path.as_deref().is_some_and(|p| Path::new(p).is_file()));
            assert!(db.get_download_by_track_id(5001).unwrap().is_some());
            assert!(mgr.index().contains(5001));
            assert!(!mgr.enqueue(track, None), "already downloaded track must deduplicate");
            assert_eq!(
                verify_local_audio_file(Path::new(&item.audio_path), Some("wav"), None).unwrap(),
                48_000
            );

            srv_cancel.cancel();
        });

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn hls_download_assembles_fmp4_segments_and_decodes_pcm_via_symphonia() {
        let root = temp_test_dir("hls");
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let (init, seg1, seg2) = build_fmp4_init_and_segments();

        rt.block_on(async {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let base = format!("http://127.0.0.1:{}", addr.port());
            let srv_cancel = CancellationToken::new();
            let srv_cancel_c = srv_cancel.clone();
            let base_srv = base.clone();
            let init_srv = init.clone();
            let seg1_srv = seg1.clone();
            let seg2_srv = seg2.clone();

            tokio::spawn(async move {
                loop {
                    let accepted = tokio::select! {
                        _ = srv_cancel_c.cancelled() => break,
                        res = listener.accept() => res,
                    };
                    let Ok((mut sock, _)) = accepted else { break };
                    let b = base_srv.clone();
                    let init_b = init_srv.clone();
                    let s1_b = seg1_srv.clone();
                    let s2_b = seg2_srv.clone();
                    tokio::spawn(async move {
                        let mut buf = [0u8; 2048];
                        let Ok(n) = sock.read(&mut buf).await else { return };
                        let req = String::from_utf8_lossy(&buf[..n]);
                        let path = req
                            .lines()
                            .next()
                            .and_then(|l| l.split_whitespace().nth(1))
                            .unwrap_or("/");
                        if path.starts_with("/resolve-hls") {
                            let body = format!(r#"{{"url":"{b}/playlist.m3u8"}}"#);
                            let resp = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                body.len(),
                                body
                            );
                            let _ = sock.write_all(resp.as_bytes()).await;
                        } else if path.starts_with("/playlist.m3u8") {
                            let m3u8 = format!(
                                "#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-MAP:URI=\"{b}/init.mp4\"\n#EXTINF:0.371,\n{b}/seg1.m4s\n#EXTINF:0.371,\n{b}/seg2.m4s\n#EXT-X-ENDLIST\n"
                            );
                            let resp = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/vnd.apple.mpegurl\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                m3u8.len(),
                                m3u8
                            );
                            let _ = sock.write_all(resp.as_bytes()).await;
                        } else if path.starts_with("/init.mp4") {
                            let hdr = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: audio/mp4\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                init_b.len()
                            );
                            let _ = sock.write_all(hdr.as_bytes()).await;
                            let _ = sock.write_all(&init_b).await;
                        } else if path.starts_with("/seg1.m4s") {
                            let hdr = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: audio/mp4\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                s1_b.len()
                            );
                            let _ = sock.write_all(hdr.as_bytes()).await;
                            let _ = sock.write_all(&s1_b).await;
                        } else if path.starts_with("/seg2.m4s") {
                            let hdr = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: audio/mp4\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                s2_b.len()
                            );
                            let _ = sock.write_all(hdr.as_bytes()).await;
                            let _ = sock.write_all(&s2_b).await;
                        } else {
                            let _ = sock.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n").await;
                        }
                    });
                }
            });

            let db = Db::open_in_memory().unwrap();
            db.set_cached_client_id("dl-hls-cid").unwrap();
            let sc = ScClient::new_with_api_base(db.clone(), &base).unwrap();
            let (mgr, rx) =
                DownloadManager::new(root.clone(), db.clone(), sc, tokio::runtime::Handle::current());

            let track = Track {
                id: 5002,
                title: "HLS AAC Song".into(),
                artist: "Artist H".into(),
                duration_ms: 740,
                artwork_url: None,
                waveform_url: None,
                permalink_url: "https://soundcloud.com/h/5002".into(),
                transcodings: vec![Transcoding {
                    url: format!("{base}/resolve-hls"),
                    protocol: StreamProtocol::Hls,
                    mime_type: r#"audio/mp4; codecs="mp4a.40.2""#.into(),
                    quality: "hq".into(),
                    preset: Some("aac_160k".into()),
                    snipped: false,
                }],
            };

            assert!(mgr.enqueue(track, Some("pl-42".into())));
            let mut completed: Option<DownloadedTrack> = None;
            for _ in 0..100 {
                while let Ok(ev) = rx.try_recv() {
                    if let DownloadEvent::Completed { item } = ev {
                        completed = Some(item);
                    }
                }
                if completed.is_some() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            let item = completed.expect("HLS download must complete");
            assert!(item.audio_path.ends_with(".m4a"));
            assert_eq!(item.playlist_id.as_deref(), Some("pl-42"));

            // Verify assembled local .m4a file decodes PCM end-to-end via Symphonia.
            let dec_cancel = CancellationToken::new();
            let mut decoded = spawn_local_file_decoder_verified(
                &tokio::runtime::Handle::current(),
                PathBuf::from(&item.audio_path),
                item.mime.clone(),
                0,
                48_000,
                false,
                false,
                dec_cancel,
            )
            .await
            .expect("assembled HLS file must decode cleanly");
            assert_eq!(decoded.probed_sample_rate, 44_100);
            let mut pcm = [0.0f32; 256];
            let popped = decoded.pcm_rx.pop_slice(&mut pcm);
            assert!(popped > 0, "decoded HLS file must emit PCM samples");

            srv_cancel.cancel();
        });

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn cancel_download_cleans_up_part_file_and_inserts_no_db_row() {
        let root = temp_test_dir("cancel");
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();

        rt.block_on(async {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let base = format!("http://127.0.0.1:{}", addr.port());
            let srv_cancel = CancellationToken::new();
            let srv_cancel_c = srv_cancel.clone();
            let stream_started = Arc::new(tokio::sync::Notify::new());
            let stream_started_srv = Arc::clone(&stream_started);
            let base_srv = base.clone();

            tokio::spawn(async move {
                loop {
                    let accepted = tokio::select! {
                        _ = srv_cancel_c.cancelled() => break,
                        res = listener.accept() => res,
                    };
                    let Ok((mut sock, _)) = accepted else { break };
                    let b = base_srv.clone();
                    let started = Arc::clone(&stream_started_srv);
                    let hold_cancel = srv_cancel_c.clone();
                    tokio::spawn(async move {
                        let mut buf = [0u8; 2048];
                        let Ok(n) = sock.read(&mut buf).await else { return };
                        let req = String::from_utf8_lossy(&buf[..n]);
                        let path = req
                            .lines()
                            .next()
                            .and_then(|l| l.split_whitespace().nth(1))
                            .unwrap_or("/");
                        if path.starts_with("/resolve-slow") {
                            let body = format!(r#"{{"url":"{b}/slow.wav"}}"#);
                            let resp = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                body.len(),
                                body
                            );
                            let _ = sock.write_all(resp.as_bytes()).await;
                        } else if path.starts_with("/slow.wav") {
                            let hdr = "HTTP/1.1 200 OK\r\nContent-Type: audio/wav\r\nContent-Length: 1000000\r\n\r\n";
                            let _ = sock.write_all(hdr.as_bytes()).await;
                            let _ = sock.write_all(b"RIFF\x00\x00\x00\x00WAVE").await;
                            let _ = sock.flush().await;
                            started.notify_waiters();
                            hold_cancel.cancelled().await;
                        }
                    });
                }
            });

            let db = Db::open_in_memory().unwrap();
            db.set_cached_client_id("dl-cancel-cid").unwrap();
            let sc = ScClient::new_with_api_base(db.clone(), &base).unwrap();
            let (mgr, rx) =
                DownloadManager::new(root.clone(), db.clone(), sc, tokio::runtime::Handle::current());

            let track = Track {
                id: 5003,
                title: "Slow Cancel Track".into(),
                artist: "Artist C".into(),
                duration_ms: 10_000,
                artwork_url: None,
                waveform_url: None,
                permalink_url: "https://soundcloud.com/c/5003".into(),
                transcodings: vec![Transcoding {
                    url: format!("{base}/resolve-slow"),
                    protocol: StreamProtocol::Progressive,
                    mime_type: "audio/wav".into(),
                    quality: "hq".into(),
                    preset: None,
                    snipped: false,
                }],
            };

            assert!(mgr.enqueue(track, None));
            stream_started.notified().await;
            tokio::time::sleep(Duration::from_millis(20)).await;
            assert!(mgr.cancel_download(5003));

            let mut cancelled_seen = false;
            for _ in 0..100 {
                while let Ok(ev) = rx.try_recv() {
                    if matches!(ev, DownloadEvent::Cancelled { track_id: 5003 }) {
                        cancelled_seen = true;
                    }
                }
                if cancelled_seen {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            assert!(cancelled_seen, "must emit Cancelled event");
            assert!(db.get_download_by_track_id(5003).unwrap().is_none());
            assert!(!mgr.index().contains(5003));
            let has_parts = std::fs::read_dir(root.join("audio"))
                .map(|rd| {
                    rd.flatten()
                        .any(|e| e.path().extension().and_then(|x| x.to_str()) == Some("part"))
                })
                .unwrap_or(false);
            assert!(!has_parts, ".part file must be cleaned up on cancellation");

            srv_cancel.cancel();
        });

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn download_blocks_ssrf_redirect_before_contacting_untrusted_host() {
        let root = temp_test_dir("ssrf_redirect");
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();

        rt.block_on(async {
            let api_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let api_addr = api_listener.local_addr().unwrap();
            let base = format!("http://127.0.0.1:{}", api_addr.port());

            let target_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let target_addr = target_listener.local_addr().unwrap();
            let ssrf_hits = Arc::new(AtomicU64::new(0));
            let ssrf_hits_srv = Arc::clone(&ssrf_hits);
            let srv_cancel = CancellationToken::new();

            let c1 = srv_cancel.clone();
            tokio::spawn(async move {
                loop {
                    let accepted = tokio::select! {
                        _ = c1.cancelled() => break,
                        res = target_listener.accept() => res,
                    };
                    let Ok((mut sock, _)) = accepted else { break };
                    ssrf_hits_srv.fetch_add(1, Ordering::AcqRel);
                    let _ = sock
                        .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nleak")
                        .await;
                }
            });

            let c2 = srv_cancel.clone();
            let base_srv = base.clone();
            let target_port = target_addr.port();
            tokio::spawn(async move {
                loop {
                    let accepted = tokio::select! {
                        _ = c2.cancelled() => break,
                        res = api_listener.accept() => res,
                    };
                    let Ok((mut sock, _)) = accepted else { break };
                    let b = base_srv.clone();
                    tokio::spawn(async move {
                        let mut buf = [0u8; 2048];
                        let Ok(n) = sock.read(&mut buf).await else { return };
                        let req = String::from_utf8_lossy(&buf[..n]);
                        let path = req
                            .lines()
                            .next()
                            .and_then(|l| l.split_whitespace().nth(1))
                            .unwrap_or("/");
                        if path.starts_with("/resolve-redir") {
                            let body = format!(r#"{{"url":"{b}/redir.wav"}}"#);
                            let resp = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                body.len(),
                                body
                            );
                            let _ = sock.write_all(resp.as_bytes()).await;
                        } else if path.starts_with("/redir.wav") {
                            let resp = format!(
                                "HTTP/1.1 302 Found\r\nLocation: http://localhost:{target_port}/internal\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                            );
                            let _ = sock.write_all(resp.as_bytes()).await;
                        }
                    });
                }
            });

            let db = Db::open_in_memory().unwrap();
            db.set_cached_client_id("dl-ssrf-cid").unwrap();
            let sc = ScClient::new_with_api_base(db.clone(), &base).unwrap();
            let (mgr, rx) =
                DownloadManager::new(root.clone(), db.clone(), sc, tokio::runtime::Handle::current());

            let track = Track {
                id: 5004,
                title: "Redirect SSRF Track".into(),
                artist: "Artist S".into(),
                duration_ms: 1_000,
                artwork_url: None,
                waveform_url: None,
                permalink_url: "https://soundcloud.com/s/5004".into(),
                transcodings: vec![Transcoding {
                    url: format!("{base}/resolve-redir"),
                    protocol: StreamProtocol::Progressive,
                    mime_type: "audio/wav".into(),
                    quality: "hq".into(),
                    preset: None,
                    snipped: false,
                }],
            };

            assert!(mgr.enqueue(track, None));
            let mut failed = false;
            for _ in 0..100 {
                while let Ok(ev) = rx.try_recv() {
                    if matches!(ev, DownloadEvent::Failed { track_id: 5004, .. }) {
                        failed = true;
                    }
                }
                if failed {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            assert!(failed, "redirect to untrusted host must fail");
            assert_eq!(
                ssrf_hits.load(Ordering::Acquire),
                0,
                "untrusted redirect target must never be contacted"
            );

            srv_cancel.cancel();
        });

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn re_enqueue_after_deleted_file_emits_no_racing_removed_event() {
        let root = temp_test_dir("re_enqueue_stale");
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let wav = make_wav_bytes(6_000);

        rt.block_on(async {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let base = format!("http://127.0.0.1:{}", addr.port());
            let srv_cancel = CancellationToken::new();
            let srv_cancel_c = srv_cancel.clone();
            let base_srv = base.clone();
            let wav_srv = wav.clone();

            tokio::spawn(async move {
                loop {
                    let accepted = tokio::select! {
                        _ = srv_cancel_c.cancelled() => break,
                        res = listener.accept() => res,
                    };
                    let Ok((mut sock, _)) = accepted else { break };
                    let b = base_srv.clone();
                    let w = wav_srv.clone();
                    tokio::spawn(async move {
                        let mut buf = [0u8; 2048];
                        let Ok(n) = sock.read(&mut buf).await else { return };
                        let req = String::from_utf8_lossy(&buf[..n]);
                        let path = req
                            .lines()
                            .next()
                            .and_then(|l| l.split_whitespace().nth(1))
                            .unwrap_or("/");
                        if path.starts_with("/resolve-re") {
                            let body = format!(r#"{{"url":"{b}/re.wav"}}"#);
                            let resp = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                body.len(),
                                body
                            );
                            let _ = sock.write_all(resp.as_bytes()).await;
                        } else if path.starts_with("/re.wav") {
                            let hdr = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: audio/wav\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                w.len()
                            );
                            let _ = sock.write_all(hdr.as_bytes()).await;
                            let _ = sock.write_all(&w).await;
                        }
                    });
                }
            });

            let db = Db::open_in_memory().unwrap();
            db.set_cached_client_id("dl-re-cid").unwrap();
            db.upsert_download(&DownloadedTrack {
                track_id: 5005,
                title: "Stale Song".into(),
                artist: "Artist R".into(),
                artist_url: None,
                artwork_url: None,
                duration_ms: 125,
                audio_path: root.join("audio/5005.wav").to_string_lossy().into_owned(),
                cover_path: None,
                preset: None,
                mime: Some("audio/wav".into()),
                file_bytes: 100,
                downloaded_at: 1,
                playlist_id: None,
            })
            .unwrap();
            let sc = ScClient::new_with_api_base(db.clone(), &base).unwrap();
            let (mgr, rx) =
                DownloadManager::new(root.clone(), db.clone(), sc, tokio::runtime::Handle::current());
            assert!(mgr.index().contains(5005));

            let track = Track {
                id: 5005,
                title: "Stale Song".into(),
                artist: "Artist R".into(),
                duration_ms: 125,
                artwork_url: None,
                waveform_url: None,
                permalink_url: "https://soundcloud.com/r/5005".into(),
                transcodings: vec![Transcoding {
                    url: format!("{base}/resolve-re"),
                    protocol: StreamProtocol::Progressive,
                    mime_type: "audio/wav".into(),
                    quality: "hq".into(),
                    preset: None,
                    snipped: false,
                }],
            };

            assert!(mgr.enqueue(track, None));
            let mut saw_removed = false;
            let mut completed = false;
            for _ in 0..100 {
                while let Ok(ev) = rx.try_recv() {
                    match ev {
                        DownloadEvent::Removed { track_id: 5005 } => saw_removed = true,
                        DownloadEvent::Completed { item } if item.track_id == 5005 => {
                            completed = true;
                        }
                        _ => {}
                    }
                }
                if completed {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            assert!(completed, "re-enqueued stale track must complete");
            assert!(!saw_removed, "stale re-enqueue must not emit racing Removed event");
            assert!(db.get_download_by_track_id(5005).unwrap().is_some());
            assert!(mgr.index().contains(5005));

            srv_cancel.cancel();
        });

        let _ = std::fs::remove_dir_all(&root);
    }
}
