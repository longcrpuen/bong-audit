use std::collections::HashSet;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{params, Connection, OptionalExtension};

use crate::models::{
    CrossfadeStyle, DownloadedTrack, LocalPlaylistSummary, MAX_CROSSFADE_MS, PlayHistoryEntry,
    RepeatMode, Track, Transcoding,
};

const DEFAULT_CROSSFADE_MS: u32 = 3500;
const DEFAULT_VOLUME: f32 = 1.0;
const DEFAULT_AUTO_RADIO_ENABLED: bool = true;
const DEFAULT_INSTANT_PAUSE: bool = false;
const KEY_CROSSFADE_MS: &str = "crossfade_ms";
const KEY_CROSSFADE_STYLE: &str = "crossfade_style";
const KEY_REPEAT_MODE: &str = "repeat_mode";
const KEY_SHUFFLE_ENABLED: &str = "shuffle_enabled";
const KEY_VOLUME: &str = "volume";
const KEY_AUTO_RADIO_ENABLED: &str = "auto_radio_enabled";
const KEY_INSTANT_PAUSE: &str = "instant_pause";
const KEY_MASCOT_ENABLED: &str = "mascot_enabled";
const KEY_MASCOT_INTRO_ENABLED: &str = "mascot_intro_enabled";
const KEY_MASCOT_DOCK_SLOT: &str = "mascot_dock_slot";
const KEY_MASCOT_FORM_MODE: &str = "mascot_form_mode";
const KEY_MASCOT_FIXED_FORM: &str = "mascot_fixed_form";
const KEY_MASCOT_POOL_MASK: &str = "mascot_pool_mask";
const KEY_MASCOT_SWAP_INTERVAL: &str = "mascot_swap_interval";
const KEY_MASCOT_DECAY_OVERRIDE: &str = "mascot_decay_override";
const KEY_MASCOT_DOCK_SCALE: &str = "mascot_dock_scale";
const KEY_MASCOT_MOTION_SPEED: &str = "mascot_motion_speed";
const KEY_MASCOT_PARTIAL_DECAY: &str = "mascot_partial_decay";
const KEY_MASCOT_FULL_MATRIX: &str = "mascot_full_matrix";
const KEY_MASCOT_MELT_ACTIVE: &str = "mascot_melt_active";

const MASCOT_FULL_POOL_MASK: u16 = 0x01FF; // 9 base forms
const MASCOT_MAX_FIXED_FORM: u8 = 9; // 0=BasicAuto + 1..=9 base forms

/// Persisted mascot preferences stored in the SQLite `settings` key-value table.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MascotDbSettings {
    pub enabled: bool,              // default true
    pub intro_enabled: bool,        // default true
    pub dock_slot: u8,              // 0=Auto (Badge primary) [default], 1=TopLeft, 2=Playbar
    pub form_mode: u8,              // 0=Fixed, 1=PoolRandom [default]
    pub fixed_form: u8,             // 0=BasicAuto, 1..=4 Basic*, 5..=9 Material*
    pub pool_mask: u16,             // 1..=0x01FF (9 base forms), default 0x01FF
    pub swap_interval: u8,          // 0=ClickOnly, 1=Every1Track [default], 2=Every2Tracks
    pub decay_override: f32,        // 0.0..=1.0, default 0.35
    pub dock_scale: f32,            // 0.75..=1.35, default 1.0
    pub motion_speed: f32,          // 0.4..=2.0, default 1.0
    pub partial_decay_active: bool, // default false
    pub full_matrix_active: bool,   // default false
    pub melt_active: bool,          // default false
}

impl Default for MascotDbSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            intro_enabled: true,
            dock_slot: 0,
            form_mode: 1,
            fixed_form: 0,
            pool_mask: MASCOT_FULL_POOL_MASK,
            swap_interval: 1,
            decay_override: 0.35,
            dock_scale: 1.0,
            motion_speed: 1.0,
            partial_decay_active: false,
            full_matrix_active: false,
            melt_active: false,
        }
    }
}

impl MascotDbSettings {
    /// Clamps numeric fields, resets non-finite floats to defaults, and guarantees a non-zero 9-bit pool mask.
    pub fn sanitize(self) -> Self {
        let defaults = Self::default();
        let masked_pool = self.pool_mask & MASCOT_FULL_POOL_MASK;
        Self {
            enabled: self.enabled,
            intro_enabled: self.intro_enabled,
            dock_slot: self.dock_slot.min(2),
            form_mode: self.form_mode.min(1),
            fixed_form: self.fixed_form.min(MASCOT_MAX_FIXED_FORM),
            pool_mask: if masked_pool == 0 {
                defaults.pool_mask
            } else {
                masked_pool
            },
            swap_interval: self.swap_interval.min(2),
            decay_override: if self.decay_override.is_finite() {
                self.decay_override.clamp(0.0, 1.0)
            } else {
                defaults.decay_override
            },
            dock_scale: if self.dock_scale.is_finite() {
                self.dock_scale.clamp(0.75, 1.35)
            } else {
                defaults.dock_scale
            },
            motion_speed: if self.motion_speed.is_finite() {
                self.motion_speed.clamp(0.4, 2.0)
            } else {
                defaults.motion_speed
            },
            partial_decay_active: self.partial_decay_active,
            full_matrix_active: self.full_matrix_active,
            melt_active: self.melt_active,
        }
    }
}

const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS client_id_cache (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    client_id TEXT NOT NULL,
    fetched_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS liked_tracks (
    track_id INTEGER PRIMARY KEY,
    title TEXT NOT NULL,
    artist TEXT NOT NULL,
    duration_ms INTEGER NOT NULL,
    artwork_url TEXT,
    permalink_url TEXT NOT NULL,
    transcodings_json TEXT NOT NULL,
    liked_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS playlists (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL UNIQUE,
    created_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS playlist_tracks (
    playlist_id INTEGER NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
    track_id INTEGER NOT NULL,
    position INTEGER NOT NULL,
    title TEXT NOT NULL,
    artist TEXT NOT NULL,
    duration_ms INTEGER NOT NULL,
    artwork_url TEXT,
    permalink_url TEXT NOT NULL,
    transcodings_json TEXT NOT NULL,
    PRIMARY KEY (playlist_id, track_id)
);

CREATE TABLE IF NOT EXISTS play_history (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    track_id INTEGER NOT NULL,
    title TEXT NOT NULL,
    artist TEXT NOT NULL,
    duration_ms INTEGER NOT NULL,
    permalink_url TEXT NOT NULL,
    artwork_url TEXT,
    transcodings_json TEXT,
    waveform_url TEXT,
    played_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS downloads (
    track_id INTEGER PRIMARY KEY,
    title TEXT NOT NULL,
    artist TEXT NOT NULL,
    artist_url TEXT,
    artwork_url TEXT,
    duration_ms INTEGER NOT NULL,
    audio_path TEXT NOT NULL,
    cover_path TEXT,
    preset TEXT,
    mime TEXT,
    file_bytes INTEGER NOT NULL,
    downloaded_at INTEGER NOT NULL,
    playlist_id TEXT
);

CREATE INDEX IF NOT EXISTS idx_downloads_downloaded_at ON downloads(downloaded_at DESC);

CREATE TABLE IF NOT EXISTS daily_listening_stats (
    date_ymd TEXT PRIMARY KEY,
    play_seconds INTEGER NOT NULL DEFAULT 0,
    tracks_played INTEGER NOT NULL DEFAULT 0
);
"#;

#[derive(Debug, thiserror::Error)]
pub enum DbError {
    #[error("SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Database mutex poisoned")]
    LockPoisoned,
    #[error("Invalid setting value for '{key}': {value}")]
    InvalidSetting { key: String, value: String },
}

#[derive(Clone)]
pub struct Db {
    conn: Arc<Mutex<Connection>>,
}

struct TrackRow {
    track_id: i64,
    title: String,
    artist: String,
    duration_ms: i64,
    artwork_url: Option<String>,
    permalink_url: String,
    transcodings_json: String,
}

impl TrackRow {
    fn from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            track_id: row.get(0)?,
            title: row.get(1)?,
            artist: row.get(2)?,
            duration_ms: row.get(3)?,
            artwork_url: row.get(4)?,
            permalink_url: row.get(5)?,
            transcodings_json: row.get(6)?,
        })
    }

    fn into_track(self) -> Result<Track, DbError> {
        let transcodings: Vec<Transcoding> = serde_json::from_str(&self.transcodings_json)?;
        Ok(Track {
            id: self.track_id as u64,
            title: self.title,
            artist: self.artist,
            duration_ms: self.duration_ms as u64,
            artwork_url: self.artwork_url,
            waveform_url: None,
            permalink_url: self.permalink_url,
            transcodings,
        })
    }
}

fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalDateTime {
    pub year: i32,
    pub month: u8,
    pub day: u8,
    pub weekday: u8, // 0=Sun..6=Sat
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

/// Converts a Gregorian civil date `(year, month, day)` to days since `1970-01-01`
/// using Howard Hinnant's civil-from-days / days-from-civil algorithm.
pub fn days_from_civil(year: i32, month: u8, day: u8) -> i64 {
    let y = year as i64 - if month <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = month as i64;
    let d = day as i64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Converts days since `1970-01-01` to Gregorian `(year, month, day)`.
pub fn civil_from_days(z: i64) -> (i32, u8, u8) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    (year as i32, m as u8, d as u8)
}

pub fn format_ymd(year: i32, month: u8, day: u8) -> String {
    format!("{year:04}-{month:02}-{day:02}")
}

pub fn parse_ymd(s: &str) -> Option<(i32, u8, u8)> {
    let trimmed = s.trim();
    let bytes = trimmed.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    let year: i32 = trimmed[0..4].parse().ok()?;
    let month: u8 = trimmed[5..7].parse().ok()?;
    let day: u8 = trimmed[8..10].parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let days = days_from_civil(year, month, day);
    if civil_from_days(days) != (year, month, day) {
        return None;
    }
    Some((year, month, day))
}

pub fn offset_ymd(ymd: &str, delta_days: i64) -> Option<String> {
    let (year, month, day) = parse_ymd(ymd)?;
    let shifted = days_from_civil(year, month, day).checked_add(delta_days)?;
    let (ny, nm, nd) = civil_from_days(shifted);
    Some(format_ymd(ny, nm, nd))
}

#[cfg(windows)]
pub fn local_now() -> LocalDateTime {
    #[repr(C)]
    struct SystemTimeWin {
        year: u16,
        month: u16,
        day_of_week: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        milliseconds: u16,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetLocalTime(lp_system_time: *mut SystemTimeWin);
    }

    let mut st = SystemTimeWin {
        year: 0,
        month: 0,
        day_of_week: 0,
        day: 0,
        hour: 0,
        minute: 0,
        second: 0,
        milliseconds: 0,
    };
    // SAFETY: `st` is a valid, stack-allocated Win32 `SYSTEMTIME` out-struct.
    unsafe {
        GetLocalTime(&mut st);
    }
    LocalDateTime {
        year: st.year as i32,
        month: st.month as u8,
        day: st.day as u8,
        weekday: (st.day_of_week % 7) as u8,
        hour: st.hour as u8,
        minute: st.minute as u8,
        second: st.second as u8,
    }
}

#[cfg(not(windows))]
pub fn local_now() -> LocalDateTime {
    let secs = now_unix_secs().max(0);
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    // 1970-01-01 was Thursday (4 in 0=Sun..6=Sat).
    let weekday = (days + 4).rem_euclid(7) as u8;
    LocalDateTime {
        year,
        month,
        day,
        weekday,
        hour: (rem / 3600) as u8,
        minute: ((rem % 3600) / 60) as u8,
        second: (rem % 60) as u8,
    }
}

pub fn today_ymd() -> String {
    let now = local_now();
    format_ymd(now.year, now.month, now.day)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DailyListeningStat {
    pub date_ymd: String,
    pub play_seconds: u64,
    pub tracks_played: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ListeningStatsSnapshot {
    pub today_ymd: String,
    pub days: Vec<DailyListeningStat>,
    pub today_seconds: u64,
    pub today_tracks: u64,
    pub last_7d_seconds: u64,
    pub last_7d_tracks: u64,
    pub active_streak_days: u32,
    pub total_tracks: u64,
    pub total_seconds: u64,
}

impl Db {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, DbError> {
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }

        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA busy_timeout = 5000; PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON; PRAGMA cache_size = -1024; PRAGMA mmap_size = 0;",
        )?;

        let db = Self {
            conn: Arc::new(Mutex::new(conn)),
        };
        db.init_schema()?;
        Ok(db)
    }

    pub fn open_in_memory() -> Result<Self, DbError> {
        let conn = Connection::open_in_memory()?;
        conn.execute_batch(
            "PRAGMA foreign_keys = ON; PRAGMA cache_size = -1024; PRAGMA mmap_size = 0;",
        )?;

        let db = Self {
            conn: Arc::new(Mutex::new(conn)),
        };
        db.init_schema()?;
        Ok(db)
    }

    fn lock(&self) -> Result<MutexGuard<'_, Connection>, DbError> {
        self.conn.lock().map_err(|_| DbError::LockPoisoned)
    }

    fn init_schema(&self) -> Result<(), DbError> {
        let conn = self.lock()?;
        conn.execute_batch(SCHEMA_SQL)?;
        migrate_play_history(&conn)?;
        Ok(())
    }

    pub fn get_cached_client_id(&self, ttl_secs: i64) -> Result<Option<String>, DbError> {
        if ttl_secs <= 0 {
            return Ok(None);
        }

        let conn = self.lock()?;
        let row: Option<(String, i64)> = conn
            .query_row(
                "SELECT client_id, fetched_at FROM client_id_cache WHERE id = 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;

        match row {
            Some((client_id, fetched_at)) => {
                let age = now_unix_secs().saturating_sub(fetched_at);
                if age < ttl_secs {
                    Ok(Some(client_id))
                } else {
                    Ok(None)
                }
            }
            None => Ok(None),
        }
    }

    pub fn set_cached_client_id(&self, client_id: &str) -> Result<(), DbError> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO client_id_cache (id, client_id, fetched_at)
             VALUES (1, ?1, ?2)
             ON CONFLICT(id) DO UPDATE SET
                 client_id = excluded.client_id,
                 fetched_at = excluded.fetched_at",
            params![client_id, now_unix_secs()],
        )?;
        Ok(())
    }

    pub fn clear_cached_client_id(&self) -> Result<(), DbError> {
        let conn = self.lock()?;
        conn.execute("DELETE FROM client_id_cache WHERE id = 1", [])?;
        Ok(())
    }

    pub fn toggle_like(&self, track: &Track) -> Result<bool, DbError> {
        let transcodings_json = serde_json::to_string(&track.transcodings)?;
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;

        let exists = tx
            .query_row(
                "SELECT 1 FROM liked_tracks WHERE track_id = ?1",
                params![track.id as i64],
                |_| Ok(()),
            )
            .optional()?
            .is_some();

        let liked = if exists {
            tx.execute(
                "DELETE FROM liked_tracks WHERE track_id = ?1",
                params![track.id as i64],
            )?;
            false
        } else {
            tx.execute(
                "INSERT INTO liked_tracks (
                     track_id, title, artist, duration_ms, artwork_url,
                     permalink_url, transcodings_json, liked_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    track.id as i64,
                    track.title,
                    track.artist,
                    track.duration_ms as i64,
                    track.artwork_url,
                    track.permalink_url,
                    transcodings_json,
                    now_unix_secs(),
                ],
            )?;
            true
        };

        tx.commit()?;
        Ok(liked)
    }

    pub fn is_liked(&self, track_id: u64) -> Result<bool, DbError> {
        let conn = self.lock()?;
        let exists = conn
            .query_row(
                "SELECT 1 FROM liked_tracks WHERE track_id = ?1",
                params![track_id as i64],
                |_| Ok(()),
            )
            .optional()?
            .is_some();
        Ok(exists)
    }

    pub fn list_liked_tracks(&self) -> Result<Vec<Track>, DbError> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT track_id, title, artist, duration_ms, artwork_url,
                    permalink_url, transcodings_json
             FROM liked_tracks
             ORDER BY liked_at DESC, rowid DESC",
        )?;

        let rows = stmt
            .query_map([], TrackRow::from_row)?
            .collect::<Result<Vec<_>, _>>()?;

        rows.into_iter().map(TrackRow::into_track).collect()
    }

    /// Merges remote SoundCloud liked tracks into `liked_tracks` in a single transaction,
    /// preserving local likes and returning the merged list ordered by recency.
    pub fn merge_remote_liked_tracks(&self, remote_tracks: &[Track]) -> Result<Vec<Track>, DbError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let base_ts = now_unix_secs();
        {
            let mut stmt = tx.prepare(
                "INSERT INTO liked_tracks (
                     track_id, title, artist, duration_ms, artwork_url,
                     permalink_url, transcodings_json, liked_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT(track_id) DO UPDATE SET
                     title = excluded.title,
                     artist = excluded.artist,
                     duration_ms = excluded.duration_ms,
                     artwork_url = COALESCE(excluded.artwork_url, liked_tracks.artwork_url),
                     permalink_url = CASE
                         WHEN excluded.permalink_url != '' THEN excluded.permalink_url
                         ELSE liked_tracks.permalink_url
                     END,
                     transcodings_json = CASE
                         WHEN excluded.transcodings_json != '[]' THEN excluded.transcodings_json
                         ELSE liked_tracks.transcodings_json
                     END",
            )?;
            for (idx, track) in remote_tracks.iter().enumerate() {
                let transcodings_json = serde_json::to_string(&track.transcodings)?;
                let liked_at = base_ts.saturating_sub(idx as i64);
                stmt.execute(params![
                    track.id as i64,
                    track.title,
                    track.artist,
                    track.duration_ms as i64,
                    track.artwork_url,
                    track.permalink_url,
                    transcodings_json,
                    liked_at,
                ])?;
            }
        }
        tx.commit()?;
        drop(conn);
        self.list_liked_tracks()
    }

    pub fn create_playlist(&self, name: &str) -> Result<i64, DbError> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO playlists (name, created_at) VALUES (?1, ?2)",
            params![name, now_unix_secs()],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn delete_playlist(&self, playlist_id: i64) -> Result<(), DbError> {
        let conn = self.lock()?;
        conn.execute("DELETE FROM playlists WHERE id = ?1", params![playlist_id])?;
        Ok(())
    }

    pub fn list_playlists(&self) -> Result<Vec<LocalPlaylistSummary>, DbError> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT p.id, p.name, COUNT(pt.track_id)
             FROM playlists p
             LEFT JOIN playlist_tracks pt ON pt.playlist_id = p.id
             GROUP BY p.id, p.name
             ORDER BY p.created_at ASC, p.id ASC",
        )?;

        let rows = stmt
            .query_map([], |row| {
                let count: i64 = row.get(2)?;
                Ok(LocalPlaylistSummary {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    track_count: usize::try_from(count).unwrap_or(0),
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;

        Ok(rows)
    }

    pub fn add_track_to_playlist(&self, playlist_id: i64, track: &Track) -> Result<(), DbError> {
        let transcodings_json = serde_json::to_string(&track.transcodings)?;
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;

        let next_pos: i64 = tx.query_row(
            "SELECT COALESCE(MAX(position), -1) + 1 FROM playlist_tracks WHERE playlist_id = ?1",
            params![playlist_id],
            |row| row.get(0),
        )?;

        tx.execute(
            "INSERT INTO playlist_tracks (
                 playlist_id, track_id, position, title, artist, duration_ms,
                 artwork_url, permalink_url, transcodings_json
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(playlist_id, track_id) DO UPDATE SET
                 title = excluded.title,
                 artist = excluded.artist,
                 duration_ms = excluded.duration_ms,
                 artwork_url = excluded.artwork_url,
                 permalink_url = excluded.permalink_url,
                 transcodings_json = excluded.transcodings_json",
            params![
                playlist_id,
                track.id as i64,
                next_pos,
                track.title,
                track.artist,
                track.duration_ms as i64,
                track.artwork_url,
                track.permalink_url,
                transcodings_json,
            ],
        )?;

        tx.commit()?;
        Ok(())
    }

    pub fn remove_track_from_playlist(
        &self,
        playlist_id: i64,
        track_id: u64,
    ) -> Result<(), DbError> {
        let conn = self.lock()?;
        conn.execute(
            "DELETE FROM playlist_tracks WHERE playlist_id = ?1 AND track_id = ?2",
            params![playlist_id, track_id as i64],
        )?;
        Ok(())
    }

    pub fn get_playlist_tracks(&self, playlist_id: i64) -> Result<Vec<Track>, DbError> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT track_id, title, artist, duration_ms, artwork_url,
                    permalink_url, transcodings_json
             FROM playlist_tracks
             WHERE playlist_id = ?1
             ORDER BY position ASC, rowid ASC",
        )?;

        let rows = stmt
            .query_map(params![playlist_id], TrackRow::from_row)?
            .collect::<Result<Vec<_>, _>>()?;

        rows.into_iter().map(TrackRow::into_track).collect()
    }

    pub fn record_play(&self, track: &Track) -> Result<(), DbError> {
        let transcodings_json = serde_json::to_string(&track.transcodings)?;
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO play_history (
                 track_id, title, artist, duration_ms, permalink_url,
                 artwork_url, transcodings_json, waveform_url, played_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(track_id) DO UPDATE SET
                 title = excluded.title,
                 artist = excluded.artist,
                 duration_ms = excluded.duration_ms,
                 permalink_url = excluded.permalink_url,
                 artwork_url = excluded.artwork_url,
                 transcodings_json = excluded.transcodings_json,
                 waveform_url = COALESCE(excluded.waveform_url, play_history.waveform_url),
                 played_at = excluded.played_at",
            params![
                track.id as i64,
                track.title,
                track.artist,
                track.duration_ms as i64,
                track.permalink_url,
                track.artwork_url,
                transcodings_json,
                track.waveform_url,
                now_unix_secs(),
            ],
        )?;
        Ok(())
    }

    pub fn list_play_history(&self, limit: usize) -> Result<Vec<PlayHistoryEntry>, DbError> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT id, track_id, title, artist, duration_ms, permalink_url,
                    artwork_url, transcodings_json, played_at, waveform_url
             FROM play_history
             ORDER BY played_at DESC, id DESC
             LIMIT ?1",
        )?;

        let limit_i64 = i64::try_from(limit).unwrap_or(i64::MAX);
        let rows = stmt
            .query_map(params![limit_i64], |row| {
                let track_id: i64 = row.get(1)?;
                let duration_ms: i64 = row.get(4)?;
                let transcodings_json: Option<String> = row.get(7)?;
                let transcodings = transcodings_json
                    .as_deref()
                    .and_then(|raw| serde_json::from_str::<Vec<Transcoding>>(raw).ok())
                    .unwrap_or_default();
                Ok(PlayHistoryEntry {
                    id: row.get(0)?,
                    track_id: track_id as u64,
                    title: row.get(2)?,
                    artist: row.get(3)?,
                    duration_ms: duration_ms as u64,
                    permalink_url: row.get(5)?,
                    artwork_url: row.get(6)?,
                    waveform_url: row.get(9)?,
                    transcodings,
                    played_at: row.get(8)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;

        Ok(rows)
    }

    /// Lists up to `limit` most recent `play_history` track IDs missing artwork or waveform metadata.
    pub fn list_history_ids_missing_metadata(&self, limit: usize) -> Result<Vec<u64>, DbError> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT track_id
             FROM play_history
             WHERE artwork_url IS NULL OR waveform_url IS NULL
             ORDER BY played_at DESC, id DESC
             LIMIT ?1",
        )?;
        let limit_i64 = i64::try_from(limit).unwrap_or(i64::MAX);
        let ids = stmt
            .query_map(params![limit_i64], |row| {
                let track_id: i64 = row.get(0)?;
                Ok(track_id as u64)
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(ids)
    }

    /// Backfills `artwork_url`, `waveform_url`, and `transcodings_json` by `track_id`
    /// without altering `played_at`.
    pub fn backfill_history_metadata(&self, tracks: &[Track]) -> Result<usize, DbError> {
        if tracks.is_empty() {
            return Ok(0);
        }
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let mut updated = 0usize;
        {
            let mut stmt = tx.prepare(
                "UPDATE play_history
                 SET artwork_url = COALESCE(?1, artwork_url),
                     waveform_url = COALESCE(?2, waveform_url),
                     transcodings_json = COALESCE(?3, transcodings_json)
                 WHERE track_id = ?4",
            )?;
            for track in tracks {
                let transcodings_json = if track.transcodings.is_empty() {
                    None
                } else {
                    Some(serde_json::to_string(&track.transcodings)?)
                };
                let rows = stmt.execute(params![
                    track.artwork_url,
                    track.waveform_url,
                    transcodings_json,
                    track.id as i64,
                ])?;
                updated += rows;
            }
        }
        tx.commit()?;
        Ok(updated)
    }

    pub fn get_setting(&self, key: &str) -> Result<Option<String>, DbError> {
        let conn = self.lock()?;
        let value = conn
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                params![key],
                |row| row.get(0),
            )
            .optional()?;
        Ok(value)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<(), DbError> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn get_crossfade_ms(&self) -> Result<u32, DbError> {
        match self.get_setting(KEY_CROSSFADE_MS)? {
            Some(value) => value
                .parse::<u32>()
                .map(|ms| ms.min(MAX_CROSSFADE_MS))
                .map_err(|_| DbError::InvalidSetting {
                    key: KEY_CROSSFADE_MS.to_string(),
                    value,
                }),
            None => Ok(DEFAULT_CROSSFADE_MS),
        }
    }

    pub fn set_crossfade_ms(&self, ms: u32) -> Result<(), DbError> {
        let clamped = ms.min(MAX_CROSSFADE_MS);
        self.set_setting(KEY_CROSSFADE_MS, &clamped.to_string())
    }

    pub fn get_volume(&self) -> Result<f32, DbError> {
        match self.get_setting(KEY_VOLUME)? {
            Some(value) => value
                .parse::<f32>()
                .map(|v| {
                    if v.is_finite() {
                        v.clamp(0.0, 1.0)
                    } else {
                        DEFAULT_VOLUME
                    }
                })
                .map_err(|_| DbError::InvalidSetting {
                    key: KEY_VOLUME.to_string(),
                    value,
                }),
            None => Ok(DEFAULT_VOLUME),
        }
    }

    pub fn set_volume(&self, volume: f32) -> Result<(), DbError> {
        let clamped = if volume.is_finite() {
            volume.clamp(0.0, 1.0)
        } else {
            DEFAULT_VOLUME
        };
        self.set_setting(KEY_VOLUME, &clamped.to_string())
    }

    pub fn get_auto_radio_enabled(&self) -> Result<bool, DbError> {
        match self.get_setting(KEY_AUTO_RADIO_ENABLED)? {
            Some(value) => match value.trim().to_ascii_lowercase().as_str() {
                "true" | "1" => Ok(true),
                "false" | "0" => Ok(false),
                _ => Err(DbError::InvalidSetting {
                    key: KEY_AUTO_RADIO_ENABLED.to_string(),
                    value,
                }),
            },
            None => Ok(DEFAULT_AUTO_RADIO_ENABLED),
        }
    }

    pub fn set_auto_radio_enabled(&self, enabled: bool) -> Result<(), DbError> {
        self.set_setting(
            KEY_AUTO_RADIO_ENABLED,
            if enabled { "true" } else { "false" },
        )
    }

    pub fn get_instant_pause(&self) -> Result<bool, DbError> {
        match self.get_setting(KEY_INSTANT_PAUSE)? {
            Some(value) => match value.trim().to_ascii_lowercase().as_str() {
                "true" | "1" => Ok(true),
                "false" | "0" => Ok(false),
                _ => Err(DbError::InvalidSetting {
                    key: KEY_INSTANT_PAUSE.to_string(),
                    value,
                }),
            },
            None => Ok(DEFAULT_INSTANT_PAUSE),
        }
    }

    pub fn set_instant_pause(&self, enabled: bool) -> Result<(), DbError> {
        self.set_setting(
            KEY_INSTANT_PAUSE,
            if enabled { "true" } else { "false" },
        )
    }

    pub fn get_crossfade_style(&self) -> Result<CrossfadeStyle, DbError> {
        match self.get_setting(KEY_CROSSFADE_STYLE)? {
            Some(value) => CrossfadeStyle::parse(&value).ok_or(DbError::InvalidSetting {
                key: KEY_CROSSFADE_STYLE.to_string(),
                value,
            }),
            None => Ok(CrossfadeStyle::default()),
        }
    }

    pub fn set_crossfade_style(&self, style: CrossfadeStyle) -> Result<(), DbError> {
        self.set_setting(KEY_CROSSFADE_STYLE, style.as_str())
    }

    pub fn get_repeat_mode(&self) -> Result<RepeatMode, DbError> {
        match self.get_setting(KEY_REPEAT_MODE)? {
            Some(value) => RepeatMode::parse(&value).ok_or(DbError::InvalidSetting {
                key: KEY_REPEAT_MODE.to_string(),
                value,
            }),
            None => Ok(RepeatMode::Off),
        }
    }

    pub fn set_repeat_mode(&self, mode: RepeatMode) -> Result<(), DbError> {
        self.set_setting(KEY_REPEAT_MODE, mode.as_str())
    }

    pub fn get_shuffle_enabled(&self) -> Result<bool, DbError> {
        match self.get_setting(KEY_SHUFFLE_ENABLED)? {
            Some(value) => match value.trim().to_ascii_lowercase().as_str() {
                "true" | "1" => Ok(true),
                "false" | "0" => Ok(false),
                _ => Err(DbError::InvalidSetting {
                    key: KEY_SHUFFLE_ENABLED.to_string(),
                    value,
                }),
            },
            None => Ok(false),
        }
    }

    pub fn set_shuffle_enabled(&self, enabled: bool) -> Result<(), DbError> {
        self.set_setting(
            KEY_SHUFFLE_ENABLED,
            if enabled { "true" } else { "false" },
        )
    }

    pub fn get_mascot_settings(&self) -> Result<MascotDbSettings, DbError> {
        let mut settings = MascotDbSettings::default();
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT key, value FROM settings WHERE key IN (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
        )?;
        let rows = stmt.query_map(
            params![
                KEY_MASCOT_ENABLED,
                KEY_MASCOT_INTRO_ENABLED,
                KEY_MASCOT_DOCK_SLOT,
                KEY_MASCOT_FORM_MODE,
                KEY_MASCOT_FIXED_FORM,
                KEY_MASCOT_POOL_MASK,
                KEY_MASCOT_SWAP_INTERVAL,
                KEY_MASCOT_DECAY_OVERRIDE,
                KEY_MASCOT_DOCK_SCALE,
                KEY_MASCOT_MOTION_SPEED,
                KEY_MASCOT_PARTIAL_DECAY,
                KEY_MASCOT_FULL_MATRIX,
                KEY_MASCOT_MELT_ACTIVE,
            ],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        )?;

        let parse_bool = |v: &str, fallback: bool| match v.trim().to_ascii_lowercase().as_str() {
            "true" | "1" => true,
            "false" | "0" => false,
            _ => fallback,
        };
        let parse_u8 = |v: &str, fallback: u8| match v.trim().parse::<u8>() {
            Ok(n) => n,
            Err(_) => fallback,
        };
        let parse_u16 = |v: &str, fallback: u16| match v.trim().parse::<u16>() {
            Ok(n) => n,
            Err(_) => fallback,
        };
        let parse_f32 = |v: &str, fallback: f32| match v.trim().parse::<f32>() {
            Ok(n) if n.is_finite() => n,
            _ => fallback,
        };

        let mut explicit_melt: Option<bool> = None;
        let mut explicit_decay: Option<bool> = None;
        let mut explicit_matrix: Option<bool> = None;
        let mut legacy_melt = false;
        let mut legacy_decay = false;
        let mut legacy_matrix = false;

        for row in rows {
            let (key, value) = row?;
            match key.as_str() {
                KEY_MASCOT_ENABLED => settings.enabled = parse_bool(&value, settings.enabled),
                KEY_MASCOT_INTRO_ENABLED => {
                    settings.intro_enabled = parse_bool(&value, settings.intro_enabled);
                }
                KEY_MASCOT_DOCK_SLOT => settings.dock_slot = parse_u8(&value, settings.dock_slot),
                KEY_MASCOT_FORM_MODE => settings.form_mode = parse_u8(&value, settings.form_mode),
                KEY_MASCOT_FIXED_FORM => {
                    let norm = value.trim().to_ascii_lowercase();
                    match norm.as_str() {
                        "melt_drip" | "meltdrip" => {
                            settings.fixed_form = 0; // BasicAuto
                            legacy_melt = true;
                        }
                        "partial_decay" | "partialdecay" => {
                            settings.fixed_form = 0;
                            legacy_decay = true;
                        }
                        "full_matrix" | "fullmatrix" => {
                            settings.fixed_form = 0;
                            legacy_matrix = true;
                        }
                        "basic" | "basic_auto" => settings.fixed_form = 0,
                        "basic_morning" => settings.fixed_form = 1,
                        "basic_noon" => settings.fixed_form = 2,
                        "basic_evening" => settings.fixed_form = 3,
                        "basic_night" => settings.fixed_form = 4,
                        "spirit_core" => settings.fixed_form = 5,
                        "fluffy" => settings.fixed_form = 6,
                        "quicksand_glow" => settings.fixed_form = 7,
                        "frosted" => settings.fixed_form = 8,
                        "titanium" => settings.fixed_form = 9,
                        _ => settings.fixed_form = parse_u8(&value, settings.fixed_form),
                    }
                }
                KEY_MASCOT_POOL_MASK => settings.pool_mask = parse_u16(&value, settings.pool_mask),
                KEY_MASCOT_SWAP_INTERVAL => {
                    settings.swap_interval = parse_u8(&value, settings.swap_interval);
                }
                KEY_MASCOT_DECAY_OVERRIDE => {
                    settings.decay_override = parse_f32(&value, settings.decay_override);
                }
                KEY_MASCOT_DOCK_SCALE => {
                    settings.dock_scale = parse_f32(&value, settings.dock_scale);
                }
                KEY_MASCOT_MOTION_SPEED => {
                    settings.motion_speed = parse_f32(&value, settings.motion_speed);
                }
                KEY_MASCOT_PARTIAL_DECAY => {
                    explicit_decay = Some(parse_bool(&value, settings.partial_decay_active));
                }
                KEY_MASCOT_FULL_MATRIX => {
                    explicit_matrix = Some(parse_bool(&value, settings.full_matrix_active));
                }
                KEY_MASCOT_MELT_ACTIVE => {
                    explicit_melt = Some(parse_bool(&value, settings.melt_active));
                }
                _ => {}
            }
        }
        settings.partial_decay_active = explicit_decay.unwrap_or(legacy_decay);
        settings.full_matrix_active = explicit_matrix.unwrap_or(legacy_matrix);
        settings.melt_active = explicit_melt.unwrap_or(legacy_melt);
        Ok(settings.sanitize())
    }

    pub fn set_mascot_settings(&self, s: &MascotDbSettings) -> Result<(), DbError> {
        let clean = s.sanitize();
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let entries: [(&str, String); 13] = [
            (
                KEY_MASCOT_ENABLED,
                if clean.enabled { "true" } else { "false" }.to_string(),
            ),
            (
                KEY_MASCOT_INTRO_ENABLED,
                if clean.intro_enabled { "true" } else { "false" }.to_string(),
            ),
            (KEY_MASCOT_DOCK_SLOT, clean.dock_slot.to_string()),
            (KEY_MASCOT_FORM_MODE, clean.form_mode.to_string()),
            (KEY_MASCOT_FIXED_FORM, clean.fixed_form.to_string()),
            (KEY_MASCOT_POOL_MASK, clean.pool_mask.to_string()),
            (KEY_MASCOT_SWAP_INTERVAL, clean.swap_interval.to_string()),
            (KEY_MASCOT_DECAY_OVERRIDE, clean.decay_override.to_string()),
            (KEY_MASCOT_DOCK_SCALE, clean.dock_scale.to_string()),
            (KEY_MASCOT_MOTION_SPEED, clean.motion_speed.to_string()),
            (
                KEY_MASCOT_PARTIAL_DECAY,
                if clean.partial_decay_active {
                    "true"
                } else {
                    "false"
                }
                .to_string(),
            ),
            (
                KEY_MASCOT_FULL_MATRIX,
                if clean.full_matrix_active {
                    "true"
                } else {
                    "false"
                }
                .to_string(),
            ),
            (
                KEY_MASCOT_MELT_ACTIVE,
                if clean.melt_active { "true" } else { "false" }.to_string(),
            ),
        ];
        for (key, value) in entries {
            tx.execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![key, value],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn upsert_download(&self, item: &DownloadedTrack) -> Result<(), DbError> {
        let downloaded_at = if item.downloaded_at > 0 {
            item.downloaded_at
        } else {
            now_unix_secs()
        };
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO downloads (
                track_id, title, artist, artist_url, artwork_url, duration_ms,
                audio_path, cover_path, preset, mime, file_bytes, downloaded_at, playlist_id
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
            ON CONFLICT(track_id) DO UPDATE SET
                title = excluded.title,
                artist = excluded.artist,
                artist_url = excluded.artist_url,
                artwork_url = excluded.artwork_url,
                duration_ms = excluded.duration_ms,
                audio_path = excluded.audio_path,
                cover_path = excluded.cover_path,
                preset = excluded.preset,
                mime = excluded.mime,
                file_bytes = excluded.file_bytes,
                downloaded_at = excluded.downloaded_at,
                playlist_id = COALESCE(excluded.playlist_id, downloads.playlist_id)",
            params![
                item.track_id as i64,
                item.title,
                item.artist,
                item.artist_url,
                item.artwork_url,
                item.duration_ms as i64,
                item.audio_path,
                item.cover_path,
                item.preset,
                item.mime,
                item.file_bytes as i64,
                downloaded_at,
                item.playlist_id,
            ],
        )?;
        Ok(())
    }

    pub fn delete_download(&self, track_id: u64) -> Result<bool, DbError> {
        let conn = self.lock()?;
        let changed = conn.execute(
            "DELETE FROM downloads WHERE track_id = ?1",
            params![track_id as i64],
        )?;
        Ok(changed > 0)
    }

    pub fn clear_all_downloads(&self) -> Result<usize, DbError> {
        let conn = self.lock()?;
        let changed = conn.execute("DELETE FROM downloads", [])?;
        Ok(changed)
    }

    pub fn list_downloads(&self) -> Result<Vec<DownloadedTrack>, DbError> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT track_id, title, artist, artist_url, artwork_url, duration_ms,
                    audio_path, cover_path, preset, mime, file_bytes, downloaded_at, playlist_id
             FROM downloads
             ORDER BY downloaded_at DESC, track_id DESC",
        )?;
        let rows = stmt.query_map([], map_downloaded_track_row)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn get_download_by_track_id(
        &self,
        track_id: u64,
    ) -> Result<Option<DownloadedTrack>, DbError> {
        let conn = self.lock()?;
        let row = conn
            .query_row(
                "SELECT track_id, title, artist, artist_url, artwork_url, duration_ms,
                        audio_path, cover_path, preset, mime, file_bytes, downloaded_at, playlist_id
                 FROM downloads
                 WHERE track_id = ?1",
                params![track_id as i64],
                map_downloaded_track_row,
            )
            .optional()?;
        Ok(row)
    }

    pub fn total_downloads_bytes(&self) -> Result<u64, DbError> {
        let conn = self.lock()?;
        let total: i64 = conn.query_row(
            "SELECT COALESCE(SUM(file_bytes), 0) FROM downloads",
            [],
            |r| r.get(0),
        )?;
        Ok(total.max(0) as u64)
    }

    pub fn increment_daily_listening_stats(
        &self,
        date_ymd: &str,
        add_seconds: u64,
        add_tracks: u64,
    ) -> Result<(), DbError> {
        let date_ymd = date_ymd.trim();
        if date_ymd.is_empty() || (add_seconds == 0 && add_tracks == 0) {
            return Ok(());
        }
        let secs = i64::try_from(add_seconds).unwrap_or(i64::MAX);
        let tracks = i64::try_from(add_tracks).unwrap_or(i64::MAX);
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO daily_listening_stats (date_ymd, play_seconds, tracks_played)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(date_ymd) DO UPDATE SET
                 play_seconds = play_seconds + excluded.play_seconds,
                 tracks_played = tracks_played + excluded.tracks_played",
            params![date_ymd, secs, tracks],
        )?;
        Ok(())
    }

    pub fn list_daily_listening_stats(
        &self,
        since_ymd: &str,
    ) -> Result<Vec<DailyListeningStat>, DbError> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT date_ymd, play_seconds, tracks_played
             FROM daily_listening_stats
             WHERE date_ymd >= ?1
             ORDER BY date_ymd ASC",
        )?;
        let rows = stmt
            .query_map(params![since_ymd], |row| {
                let play_seconds: i64 = row.get(1)?;
                let tracks_played: i64 = row.get(2)?;
                Ok(DailyListeningStat {
                    date_ymd: row.get(0)?,
                    play_seconds: play_seconds.max(0) as u64,
                    tracks_played: tracks_played.max(0) as u64,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn get_listening_stats_snapshot(
        &self,
        today_ymd: &str,
        lookback_days: u32,
    ) -> Result<ListeningStatsSnapshot, DbError> {
        let since_ymd =
            offset_ymd(today_ymd, -(lookback_days as i64)).unwrap_or_else(|| today_ymd.to_string());
        let seven_days_ago =
            offset_ymd(today_ymd, -6).unwrap_or_else(|| today_ymd.to_string());

        let conn = self.lock()?;

        let days = {
            let mut stmt = conn.prepare(
                "SELECT date_ymd, play_seconds, tracks_played
                 FROM daily_listening_stats
                 WHERE date_ymd >= ?1
                 ORDER BY date_ymd ASC",
            )?;
            let rows = stmt
                .query_map(params![since_ymd], |row| {
                    let play_seconds: i64 = row.get(1)?;
                    let tracks_played: i64 = row.get(2)?;
                    Ok(DailyListeningStat {
                        date_ymd: row.get(0)?,
                        play_seconds: play_seconds.max(0) as u64,
                        tracks_played: tracks_played.max(0) as u64,
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?;
            rows
        };

        let (today_seconds, today_tracks) = days
            .iter()
            .find(|d| d.date_ymd == today_ymd)
            .map(|d| (d.play_seconds, d.tracks_played))
            .unwrap_or((0, 0));

        let (last_7d_seconds, last_7d_tracks): (u64, u64) = conn.query_row(
            "SELECT COALESCE(SUM(MAX(play_seconds, 0)), 0),
                    COALESCE(SUM(MAX(tracks_played, 0)), 0)
             FROM daily_listening_stats
             WHERE date_ymd >= ?1 AND date_ymd <= ?2",
            params![seven_days_ago, today_ymd],
            |row| {
                let s: i64 = row.get(0)?;
                let t: i64 = row.get(1)?;
                Ok((s.max(0) as u64, t.max(0) as u64))
            },
        )?;

        let (total_seconds, total_tracks): (u64, u64) = conn.query_row(
            "SELECT COALESCE(SUM(MAX(play_seconds, 0)), 0),
                    COALESCE(SUM(MAX(tracks_played, 0)), 0)
             FROM daily_listening_stats",
            [],
            |row| {
                let s: i64 = row.get(0)?;
                let t: i64 = row.get(1)?;
                Ok((s.max(0) as u64, t.max(0) as u64))
            },
        )?;

        let active_streak_days = if let Some((ty, tm, td)) = parse_ymd(today_ymd) {
            let today_days = days_from_civil(ty, tm, td);
            let mut stmt = conn.prepare(
                "SELECT date_ymd
                 FROM daily_listening_stats
                 WHERE date_ymd <= ?1 AND (play_seconds > 0 OR tracks_played > 0)
                 ORDER BY date_ymd DESC",
            )?;
            let mut rows = stmt.query(params![today_ymd])?;
            let mut streak = 0u32;
            let mut expected_days: Option<i64> = None;
            while let Some(row) = rows.next()? {
                let date_str: String = row.get(0)?;
                let Some((y, m, d)) = parse_ymd(&date_str) else {
                    continue;
                };
                let day_num = days_from_civil(y, m, d);
                match expected_days {
                    None => {
                        if day_num == today_days || day_num == today_days - 1 {
                            streak = 1;
                            expected_days = Some(day_num - 1);
                        } else {
                            break;
                        }
                    }
                    Some(exp) => {
                        if day_num == exp {
                            streak = streak.saturating_add(1);
                            expected_days = Some(exp - 1);
                        } else if day_num < exp {
                            break;
                        }
                    }
                }
            }
            streak
        } else {
            0
        };

        Ok(ListeningStatsSnapshot {
            today_ymd: today_ymd.to_string(),
            days,
            today_seconds,
            today_tracks,
            last_7d_seconds,
            last_7d_tracks,
            active_streak_days,
            total_tracks,
            total_seconds,
        })
    }
}

fn map_downloaded_track_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<DownloadedTrack> {
    let track_id: i64 = row.get(0)?;
    let duration_ms: i64 = row.get(5)?;
    let file_bytes: i64 = row.get(10)?;
    Ok(DownloadedTrack {
        track_id: track_id.max(0) as u64,
        title: row.get(1)?,
        artist: row.get(2)?,
        artist_url: row.get(3)?,
        artwork_url: row.get(4)?,
        duration_ms: duration_ms.max(0) as u64,
        audio_path: row.get(6)?,
        cover_path: row.get(7)?,
        preset: row.get(8)?,
        mime: row.get(9)?,
        file_bytes: file_bytes.max(0) as u64,
        downloaded_at: row.get(11)?,
        playlist_id: row.get(12)?,
    })
}

fn migrate_play_history(conn: &Connection) -> Result<(), DbError> {
    let mut existing_cols = HashSet::new();
    {
        let mut stmt = conn.prepare("PRAGMA table_info(play_history)")?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let name: String = row.get(1)?;
            existing_cols.insert(name);
        }
    }

    if !existing_cols.contains("artwork_url") {
        conn.execute("ALTER TABLE play_history ADD COLUMN artwork_url TEXT", [])?;
    }
    if !existing_cols.contains("transcodings_json") {
        conn.execute(
            "ALTER TABLE play_history ADD COLUMN transcodings_json TEXT",
            [],
        )?;
    }
    if !existing_cols.contains("waveform_url") {
        conn.execute("ALTER TABLE play_history ADD COLUMN waveform_url TEXT", [])?;
    }

    // Deduplicate any legacy duplicate track_id rows keeping the newest (played_at, id).
    conn.execute(
        "DELETE FROM play_history
         WHERE id NOT IN (
             SELECT p1.id FROM play_history p1
             WHERE NOT EXISTS (
                 SELECT 1 FROM play_history p2
                 WHERE p2.track_id = p1.track_id
                   AND (p2.played_at > p1.played_at OR (p2.played_at = p1.played_at AND p2.id > p1.id))
             )
         )",
        [],
    )?;

    conn.execute(
        "CREATE UNIQUE INDEX IF NOT EXISTS idx_play_history_track_id ON play_history(track_id)",
        [],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::StreamProtocol;

    fn sample_track(id: u64, title: &str) -> Track {
        Track {
            id,
            title: title.to_string(),
            artist: format!("Artist {id}"),
            duration_ms: 180_000 + id,
            artwork_url: Some(format!("https://i1.sndcdn.com/artworks-{id}-large.jpg")),
            waveform_url: None,
            permalink_url: format!("https://soundcloud.com/artist-{id}/track-{id}"),
            transcodings: vec![
                Transcoding {
                    url: format!("https://api-v2.soundcloud.com/media/opus/{id}"),
                    protocol: StreamProtocol::Hls,
                    mime_type: "audio/ogg; codecs=\"opus\"".to_string(),
                    quality: "hq".to_string(),
                    preset: Some("opus_0_0".to_string()),
                    snipped: false,
                },
                Transcoding {
                    url: format!("https://api-v2.soundcloud.com/media/mp3/{id}"),
                    protocol: StreamProtocol::Progressive,
                    mime_type: "audio/mpeg".to_string(),
                    quality: "sq".to_string(),
                    preset: Some("mp3_0_0".to_string()),
                    snipped: false,
                },
            ],
        }
    }

    #[test]
    fn open_file_db_creates_parent_dirs_and_enables_wal() {
        let base = std::env::temp_dir().join(format!(
            "bong_db_test_{}_{}",
            std::process::id(),
            now_unix_secs()
        ));
        let db_path = base.join("nested").join("bong.sqlite");

        let db = Db::open(&db_path).expect("file db should open");
        let conn = db.lock().expect("lock should succeed");
        let journal_mode: String = conn
            .query_row("PRAGMA journal_mode;", [], |r| r.get(0))
            .expect("journal_mode pragma");
        let foreign_keys: i64 = conn
            .query_row("PRAGMA foreign_keys;", [], |r| r.get(0))
            .expect("foreign_keys pragma");
        let cache_size: i64 = conn
            .query_row("PRAGMA cache_size;", [], |r| r.get(0))
            .expect("cache_size pragma");
        let mmap_size: i64 = conn
            .query_row("PRAGMA mmap_size;", [], |r| r.get(0))
            .expect("mmap_size pragma");

        let busy_timeout: i64 = conn
            .query_row("PRAGMA busy_timeout;", [], |r| r.get(0))
            .expect("busy_timeout pragma");
        assert_eq!(busy_timeout, 5000);
        assert_eq!(journal_mode.to_lowercase(), "wal");
        assert_eq!(foreign_keys, 1);
        assert_eq!(cache_size, -1024);
        assert_eq!(mmap_size, 0);

        drop(conn);
        drop(db);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn client_id_cache_ttl_and_clear() {
        let db = Db::open_in_memory().expect("in-memory db");

        assert_eq!(db.get_cached_client_id(86_400).unwrap(), None);

        db.set_cached_client_id("abc123").unwrap();
        assert_eq!(
            db.get_cached_client_id(86_400).unwrap(),
            Some("abc123".to_string())
        );
        assert_eq!(db.get_cached_client_id(0).unwrap(), None);

        // Overwrite existing row (id = 1 constraint)
        db.set_cached_client_id("xyz789").unwrap();
        assert_eq!(
            db.get_cached_client_id(86_400).unwrap(),
            Some("xyz789".to_string())
        );

        // Simulate expired timestamp
        {
            let conn = db.lock().unwrap();
            conn.execute(
                "UPDATE client_id_cache SET fetched_at = ?1 WHERE id = 1",
                params![now_unix_secs() - 90_000],
            )
            .unwrap();
        }
        assert_eq!(db.get_cached_client_id(86_400).unwrap(), None);

        // Refresh and clear
        db.set_cached_client_id("fresh_id").unwrap();
        assert_eq!(
            db.get_cached_client_id(86_400).unwrap(),
            Some("fresh_id".to_string())
        );
        db.clear_cached_client_id().unwrap();
        assert_eq!(db.get_cached_client_id(86_400).unwrap(), None);
    }

    #[test]
    fn liked_tracks_toggle_and_ordering() {
        let db = Db::open_in_memory().unwrap();
        let t1 = sample_track(101, "First");
        let t2 = sample_track(102, "Second");

        assert!(!db.is_liked(t1.id).unwrap());
        assert!(db.toggle_like(&t1).unwrap());
        assert!(db.is_liked(t1.id).unwrap());

        assert!(db.toggle_like(&t2).unwrap());
        {
            let conn = db.lock().unwrap();
            conn.execute(
                "UPDATE liked_tracks SET liked_at = 100 WHERE track_id = ?1",
                params![t1.id as i64],
            )
            .unwrap();
            conn.execute(
                "UPDATE liked_tracks SET liked_at = 200 WHERE track_id = ?1",
                params![t2.id as i64],
            )
            .unwrap();
        }

        let listed = db.list_liked_tracks().unwrap();
        assert_eq!(listed, vec![t2.clone(), t1.clone()]);

        // Toggle off t2
        assert!(!db.toggle_like(&t2).unwrap());
        assert!(!db.is_liked(t2.id).unwrap());
        assert_eq!(db.list_liked_tracks().unwrap(), vec![t1]);
    }

    #[test]
    fn playlist_crud_and_cascade_delete() {
        let db = Db::open_in_memory().unwrap();
        let t1 = sample_track(1, "Alpha");
        let t2 = sample_track(2, "Beta");

        let p1 = db.create_playlist("Chill").unwrap();
        let p2 = db.create_playlist("Focus").unwrap();

        // Duplicate playlist name violates UNIQUE
        assert!(db.create_playlist("Chill").is_err());

        // Adding to non-existent playlist violates FOREIGN KEY
        assert!(db.add_track_to_playlist(9999, &t1).is_err());

        db.add_track_to_playlist(p1, &t1).unwrap();
        db.add_track_to_playlist(p1, &t2).unwrap();

        // Re-adding updates metadata without duplicating or changing order
        let mut t1_updated = t1.clone();
        t1_updated.title = "Alpha Remastered".to_string();
        db.add_track_to_playlist(p1, &t1_updated).unwrap();

        let tracks = db.get_playlist_tracks(p1).unwrap();
        assert_eq!(tracks, vec![t1_updated.clone(), t2.clone()]);

        let summaries = db.list_playlists().unwrap();
        assert_eq!(
            summaries,
            vec![
                LocalPlaylistSummary {
                    id: p1,
                    name: "Chill".to_string(),
                    track_count: 2,
                },
                LocalPlaylistSummary {
                    id: p2,
                    name: "Focus".to_string(),
                    track_count: 0,
                },
            ]
        );

        db.remove_track_from_playlist(p1, t1.id).unwrap();
        assert_eq!(db.get_playlist_tracks(p1).unwrap(), vec![t2]);

        // Cascade delete removes rows in playlist_tracks
        db.delete_playlist(p1).unwrap();
        assert!(db.get_playlist_tracks(p1).unwrap().is_empty());
        let remaining_rows: i64 = db
            .lock()
            .unwrap()
            .query_row(
                "SELECT COUNT(*) FROM playlist_tracks WHERE playlist_id = ?1",
                params![p1],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(remaining_rows, 0);
        assert_eq!(db.list_playlists().unwrap().len(), 1);
    }

    #[test]
    fn play_history_ordering_and_limit() {
        let db = Db::open_in_memory().unwrap();
        let t1 = sample_track(10, "One");
        let t2 = sample_track(20, "Two");
        let mut t1_updated = t1.clone();
        t1_updated.title = "One Updated".to_string();

        db.record_play(&t1).unwrap();
        db.record_play(&t2).unwrap();
        // Upsert on conflict(track_id) keeps unique row and updates metadata
        db.record_play(&t1_updated).unwrap();

        {
            let conn = db.lock().unwrap();
            conn.execute(
                "UPDATE play_history SET played_at = 150 WHERE track_id = ?1",
                params![t2.id as i64],
            )
            .unwrap();
            conn.execute(
                "UPDATE play_history SET played_at = 250 WHERE track_id = ?1",
                params![t1.id as i64],
            )
            .unwrap();
        }

        let all = db.list_play_history(10).unwrap();
        assert_eq!(all.len(), 2, "play_history must deduplicate on track_id");
        assert_eq!(all[0].track_id, t1.id);
        assert_eq!(all[0].title, "One Updated");
        assert_eq!(all[0].artwork_url, t1_updated.artwork_url);
        assert_eq!(all[0].transcodings, t1_updated.transcodings);
        assert_eq!(all[0].to_track(), t1_updated);
        assert_eq!(all[1].track_id, t2.id);

        let top_one = db.list_play_history(1).unwrap();
        assert_eq!(top_one.len(), 1);
        assert_eq!(top_one[0].track_id, t1.id);

        assert!(db.list_play_history(0).unwrap().is_empty());
    }

    #[test]
    fn play_history_migration_dedups_legacy_rows_and_adds_columns() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE play_history (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                track_id INTEGER NOT NULL,
                title TEXT NOT NULL,
                artist TEXT NOT NULL,
                duration_ms INTEGER NOT NULL,
                permalink_url TEXT NOT NULL,
                played_at INTEGER NOT NULL
            );
            INSERT INTO play_history (id, track_id, title, artist, duration_ms, permalink_url, played_at)
            VALUES
                (1, 100, 'Old A', 'Artist', 120000, 'https://soundcloud.com/a', 10),
                (2, 200, 'B', 'Artist B', 150000, 'https://soundcloud.com/b', 20),
                (3, 100, 'New A', 'Artist', 120000, 'https://soundcloud.com/a', 30),
                (4, 300, 'Tie 1', 'Artist C', 180000, 'https://soundcloud.com/c', 25),
                (5, 300, 'Tie 2', 'Artist C', 180000, 'https://soundcloud.com/c', 25);",
        )
        .unwrap();

        // Run migration twice to confirm idempotency.
        migrate_play_history(&conn).unwrap();
        migrate_play_history(&conn).unwrap();

        let db = Db {
            conn: Arc::new(Mutex::new(conn)),
        };
        let entries = db.list_play_history(20).unwrap();
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].track_id, 100);
        assert_eq!(entries[0].title, "New A");
        assert_eq!(entries[0].artwork_url, None);
        assert!(entries[0].transcodings.is_empty());
        assert_eq!(entries[1].track_id, 300);
        assert_eq!(entries[1].title, "Tie 2");
        assert_eq!(entries[2].track_id, 200);

        // Subsequent upsert preserves uniqueness and populates artwork/transcodings/waveform_url.
        let mut fresh_a = sample_track(100, "Fresh A");
        fresh_a.waveform_url = Some("https://wave.sndcdn.com/fresh-a.json".to_string());
        db.record_play(&fresh_a).unwrap();
        let after = db.list_play_history(20).unwrap();
        assert_eq!(after.len(), 3);
        assert_eq!(after[0].track_id, 100);
        assert_eq!(
            after[0].waveform_url.as_deref(),
            Some("https://wave.sndcdn.com/fresh-a.json")
        );
        assert_eq!(after[0].to_track(), fresh_a);
    }

    #[test]
    fn settings_crossfade_and_volume() {
        let db = Db::open_in_memory().unwrap();

        assert_eq!(db.get_setting("theme").unwrap(), None);
        assert_eq!(db.get_crossfade_ms().unwrap(), 3500);
        assert!((db.get_volume().unwrap() - 1.0).abs() < f32::EPSILON);

        db.set_setting("theme", "bong_warm").unwrap();
        assert_eq!(db.get_setting("theme").unwrap(), Some("bong_warm".to_string()));
        db.set_setting("theme", "m3e_tonal").unwrap();
        assert_eq!(db.get_setting("theme").unwrap(), Some("m3e_tonal".to_string()));

        db.set_crossfade_ms(4000).unwrap();
        assert_eq!(db.get_crossfade_ms().unwrap(), 4000);
        db.set_crossfade_ms(20_000).unwrap();
        assert_eq!(db.get_crossfade_ms().unwrap(), 20_000);
        db.set_crossfade_ms(25_000).unwrap();
        assert_eq!(db.get_crossfade_ms().unwrap(), MAX_CROSSFADE_MS);
        db.set_setting("crossfade_ms", "30000").unwrap();
        assert_eq!(db.get_crossfade_ms().unwrap(), MAX_CROSSFADE_MS);

        db.set_volume(0.65).unwrap();
        assert!((db.get_volume().unwrap() - 0.65).abs() < f32::EPSILON);

        // Clamping bounds
        db.set_volume(1.5).unwrap();
        assert!((db.get_volume().unwrap() - 1.0).abs() < f32::EPSILON);
        db.set_volume(-0.2).unwrap();
        assert!((db.get_volume().unwrap() - 0.0).abs() < f32::EPSILON);

        // Auto-radio setting defaults true and persists toggles
        assert!(db.get_auto_radio_enabled().unwrap());
        db.set_auto_radio_enabled(false).unwrap();
        assert!(!db.get_auto_radio_enabled().unwrap());
        db.set_auto_radio_enabled(true).unwrap();
        assert!(db.get_auto_radio_enabled().unwrap());

        assert!(!db.get_instant_pause().unwrap());
        db.set_instant_pause(true).unwrap();
        assert!(db.get_instant_pause().unwrap());
        db.set_instant_pause(false).unwrap();
        assert!(!db.get_instant_pause().unwrap());
    }

    #[test]
    fn settings_legacy_transition_style_is_ignored() {
        let db = Db::open_in_memory().unwrap();
        db.set_setting("transition_style", "equal_power_bass_swap")
            .unwrap();
        db.set_setting("transition_style", "invalid_legacy_value")
            .unwrap();

        assert_eq!(db.get_crossfade_ms().unwrap(), 3500);
        assert!((db.get_volume().unwrap() - 1.0).abs() < f32::EPSILON);

        db.set_crossfade_ms(4500).unwrap();
        db.set_volume(0.75).unwrap();
        assert_eq!(db.get_crossfade_ms().unwrap(), 4500);
        assert!((db.get_volume().unwrap() - 0.75).abs() < f32::EPSILON);
    }

    #[test]
    fn settings_crossfade_style_repeat_and_shuffle_roundtrip() {
        let db = Db::open_in_memory().unwrap();
        assert_eq!(db.get_crossfade_style().unwrap(), CrossfadeStyle::AutoDj);
        assert_eq!(db.get_repeat_mode().unwrap(), RepeatMode::Off);
        assert!(!db.get_shuffle_enabled().unwrap());

        for style in [
            CrossfadeStyle::Linear,
            CrossfadeStyle::AutoDj,
            CrossfadeStyle::Smooth,
        ] {
            db.set_crossfade_style(style).unwrap();
            assert_eq!(db.get_crossfade_style().unwrap(), style);
        }

        // Backwards-compatible legacy value deserialization.
        db.set_setting("crossfade_style", "bass_swap").unwrap();
        assert_eq!(db.get_crossfade_style().unwrap(), CrossfadeStyle::AutoDj);

        for mode in [RepeatMode::All, RepeatMode::One, RepeatMode::Off] {
            db.set_repeat_mode(mode).unwrap();
            assert_eq!(db.get_repeat_mode().unwrap(), mode);
        }

        db.set_shuffle_enabled(true).unwrap();
        assert!(db.get_shuffle_enabled().unwrap());
        db.set_shuffle_enabled(false).unwrap();
        assert!(!db.get_shuffle_enabled().unwrap());

        db.set_setting("crossfade_style", "bogus").unwrap();
        assert!(matches!(
            db.get_crossfade_style(),
            Err(DbError::InvalidSetting { .. })
        ));
    }

    #[test]
    fn settings_mascot_roundtrip() {
        let db = Db::open_in_memory().unwrap();

        let defaults = db.get_mascot_settings().unwrap();
        assert_eq!(defaults, MascotDbSettings::default());
        assert!(defaults.enabled);
        assert!(defaults.intro_enabled);
        assert_eq!(defaults.dock_slot, 0);
        assert_eq!(defaults.form_mode, 1);
        assert_eq!(defaults.fixed_form, 0);
        assert_eq!(defaults.pool_mask, MASCOT_FULL_POOL_MASK);
        assert_eq!(defaults.swap_interval, 1);
        assert!((defaults.decay_override - 0.35).abs() < f32::EPSILON);
        assert!((defaults.dock_scale - 1.0).abs() < f32::EPSILON);
        assert!((defaults.motion_speed - 1.0).abs() < f32::EPSILON);
        assert!(!defaults.partial_decay_active);
        assert!(!defaults.full_matrix_active);
        assert!(!defaults.melt_active);

        let custom = MascotDbSettings {
            enabled: false,
            intro_enabled: false,
            dock_slot: 2,
            form_mode: 0,
            fixed_form: 7,
            pool_mask: 0b1_0101_0011,
            swap_interval: 2,
            decay_override: 0.72,
            dock_scale: 1.25,
            motion_speed: 1.6,
            partial_decay_active: true,
            full_matrix_active: true,
            melt_active: true,
        };
        db.set_mascot_settings(&custom).unwrap();
        assert_eq!(db.get_mascot_settings().unwrap(), custom);

        // Out-of-range, non-finite, and zero-mask inputs sanitize cleanly.
        let wild = MascotDbSettings {
            enabled: true,
            intro_enabled: true,
            dock_slot: 99,
            form_mode: 7,
            fixed_form: 42,
            pool_mask: 0,
            swap_interval: 9,
            decay_override: f32::NAN,
            dock_scale: 9.0,
            motion_speed: -2.0,
            partial_decay_active: false,
            full_matrix_active: false,
            melt_active: false,
        };
        db.set_mascot_settings(&wild).unwrap();
        let clamped = db.get_mascot_settings().unwrap();
        assert_eq!(clamped.dock_slot, 2);
        assert_eq!(clamped.form_mode, 1);
        assert_eq!(clamped.fixed_form, MASCOT_MAX_FIXED_FORM);
        assert_eq!(clamped.pool_mask, MASCOT_FULL_POOL_MASK);
        assert_eq!(clamped.swap_interval, 2);
        assert!((clamped.decay_override - 0.35).abs() < f32::EPSILON);
        assert!((clamped.dock_scale - 1.35).abs() < f32::EPSILON);
        assert!((clamped.motion_speed - 0.4).abs() < f32::EPSILON);

        // High-bit-only pool_mask and corrupt raw strings fall back safely.
        db.set_setting(KEY_MASCOT_POOL_MASK, "65024").unwrap();
        db.set_setting(KEY_MASCOT_DOCK_SCALE, "not_a_float").unwrap();
        db.set_setting(KEY_MASCOT_MOTION_SPEED, "inf").unwrap();
        db.set_setting(KEY_MASCOT_ENABLED, "garbage").unwrap();
        db.set_setting(KEY_MASCOT_DOCK_SLOT, "-1").unwrap();
        db.set_setting(KEY_MASCOT_DECAY_OVERRIDE, "1.8").unwrap();
        let recovered = db.get_mascot_settings().unwrap();
        assert_eq!(recovered.pool_mask, MASCOT_FULL_POOL_MASK);
        assert!((recovered.dock_scale - 1.0).abs() < f32::EPSILON);
        assert!((recovered.motion_speed - 1.0).abs() < f32::EPSILON);
        assert!(recovered.enabled);
        assert_eq!(recovered.dock_slot, 0);
        assert!((recovered.decay_override - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn settings_mascot_migrates_legacy_melt_drip_string() {
        let db = Db::open_in_memory().unwrap();
        db.set_setting(KEY_MASCOT_FIXED_FORM, "melt_drip").unwrap();
        let migrated = db.get_mascot_settings().unwrap();
        assert_eq!(migrated.fixed_form, 0); // BasicAuto
        assert!(migrated.melt_active);
    }

    #[test]
    fn play_history_backfill_updates_metadata_and_preserves_played_at() {
        let db = Db::open_in_memory().unwrap();
        let legacy_played_at = 1_700_000_000_i64;
        {
            let conn = db.lock().unwrap();
            conn.execute(
                "INSERT INTO play_history (track_id, title, artist, duration_ms, permalink_url, artwork_url, waveform_url, transcodings_json, played_at)
                 VALUES (4242, 'Legacy Track', 'Legacy Artist', 180000, 'https://soundcloud.com/a/b', NULL, NULL, NULL, ?1)",
                params![legacy_played_at],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO play_history (track_id, title, artist, duration_ms, permalink_url, artwork_url, waveform_url, transcodings_json, played_at)
                 VALUES (4243, 'Already Complete', 'Artist', 180000, 'https://soundcloud.com/a/c', 'https://art/4243.jpg', 'https://wave/4243.json', '[]', ?1)",
                params![legacy_played_at + 10],
            )
            .unwrap();
        }

        let missing = db.list_history_ids_missing_metadata(50).unwrap();
        assert_eq!(missing, vec![4242]);

        let mut hydrated = sample_track(4242, "Legacy Track");
        hydrated.artwork_url = Some("https://i1.sndcdn.com/artworks-4242-large.jpg".to_string());
        hydrated.waveform_url = Some("https://wave.sndcdn.com/4242_m.json".to_string());

        let updated = db.backfill_history_metadata(&[hydrated.clone()]).unwrap();
        assert_eq!(updated, 1);

        assert!(db.list_history_ids_missing_metadata(50).unwrap().is_empty());

        let history = db.list_play_history(10).unwrap();
        let entry = history
            .into_iter()
            .find(|e| e.track_id == 4242)
            .expect("backfilled entry");
        assert_eq!(entry.played_at, legacy_played_at);
        assert_eq!(entry.artwork_url, hydrated.artwork_url);
        assert_eq!(entry.waveform_url, hydrated.waveform_url);
        assert_eq!(entry.transcodings, hydrated.transcodings);
    }

    #[test]
    fn downloads_crud_idempotent_migration_and_total_bytes() {
        let db = Db::open_in_memory().unwrap();
        // Idempotent schema re-run must preserve rows and succeed.
        db.init_schema().unwrap();
        assert_eq!(db.total_downloads_bytes().unwrap(), 0);
        assert!(db.list_downloads().unwrap().is_empty());

        let d1 = DownloadedTrack {
            track_id: 1001,
            title: "Track One".to_string(),
            artist: "Artist One".to_string(),
            artist_url: Some("https://soundcloud.com/a1".to_string()),
            artwork_url: Some("https://i1.sndcdn.com/art-1001-t300x300.jpg".to_string()),
            duration_ms: 195_000,
            audio_path: "downloads/audio/1001.m4a".to_string(),
            cover_path: Some("downloads/covers/1001.jpg".to_string()),
            preset: Some("aac_160k".to_string()),
            mime: Some("audio/mp4; codecs=\"mp4a.40.2\"".to_string()),
            file_bytes: 3_500_000,
            downloaded_at: 100,
            playlist_id: Some("pl-1".to_string()),
        };
        let d2 = DownloadedTrack {
            track_id: 1002,
            title: "Track Two".to_string(),
            artist: "Artist Two".to_string(),
            artist_url: None,
            artwork_url: None,
            duration_ms: 210_000,
            audio_path: "downloads/audio/1002.mp3".to_string(),
            cover_path: None,
            preset: Some("mp3_0_0".to_string()),
            mime: Some("audio/mpeg".to_string()),
            file_bytes: 4_500_000,
            downloaded_at: 200,
            playlist_id: None,
        };

        db.upsert_download(&d1).unwrap();
        db.upsert_download(&d2).unwrap();
        db.init_schema().unwrap();

        assert_eq!(db.total_downloads_bytes().unwrap(), 8_000_000);
        let listed = db.list_downloads().unwrap();
        assert_eq!(listed, vec![d2.clone(), d1.clone()]);
        assert_eq!(db.get_download_by_track_id(1001).unwrap(), Some(d1.clone()));
        assert_eq!(db.get_download_by_track_id(9999).unwrap(), None);

        // Upsert updates existing track while keeping newest-first order.
        let mut d1_updated = d1.clone();
        d1_updated.title = "Track One Remix".to_string();
        d1_updated.file_bytes = 5_000_000;
        d1_updated.downloaded_at = 300;
        d1_updated.playlist_id = None;
        db.upsert_download(&d1_updated).unwrap();
        let fetched = db.get_download_by_track_id(1001).unwrap().unwrap();
        assert_eq!(fetched.title, "Track One Remix");
        assert_eq!(fetched.playlist_id.as_deref(), Some("pl-1"));
        assert_eq!(db.total_downloads_bytes().unwrap(), 9_500_000);
        assert_eq!(
            db.list_downloads()
                .unwrap()
                .into_iter()
                .map(|d| d.track_id)
                .collect::<Vec<_>>(),
            vec![1001, 1002]
        );

        assert!(db.delete_download(1002).unwrap());
        assert!(!db.delete_download(1002).unwrap());
        assert_eq!(db.total_downloads_bytes().unwrap(), 5_000_000);

        assert_eq!(db.clear_all_downloads().unwrap(), 1);
        assert_eq!(db.total_downloads_bytes().unwrap(), 0);
        assert!(db.list_downloads().unwrap().is_empty());
    }

    #[test]
    fn merge_remote_liked_tracks_preserves_local_likes_and_updates_metadata() {
        let db = Db::open_in_memory().unwrap();
        let local_only = Track {
            id: 10,
            title: "Local Track".to_string(),
            artist: "Local Artist".to_string(),
            duration_ms: 120_000,
            artwork_url: None,
            waveform_url: None,
            permalink_url: "https://soundcloud.com/local/10".to_string(),
            transcodings: vec![],
        };
        assert!(db.toggle_like(&local_only).unwrap());

        let remote_1 = Track {
            id: 20,
            title: "Remote One".to_string(),
            artist: "Artist R1".to_string(),
            duration_ms: 180_000,
            artwork_url: Some("https://i1.sndcdn.com/r1-t300x300.jpg".to_string()),
            waveform_url: None,
            permalink_url: "https://soundcloud.com/r1/20".to_string(),
            transcodings: vec![],
        };
        let remote_local_updated = Track {
            id: 10,
            title: "Local Track (HQ)".to_string(),
            artist: "Local Artist".to_string(),
            duration_ms: 125_000,
            artwork_url: Some("https://i1.sndcdn.com/l1-t300x300.jpg".to_string()),
            waveform_url: None,
            permalink_url: "https://soundcloud.com/local/10".to_string(),
            transcodings: vec![],
        };

        let merged = db
            .merge_remote_liked_tracks(&[remote_1, remote_local_updated])
            .unwrap();
        assert_eq!(merged.len(), 2);
        let ids: Vec<u64> = merged.iter().map(|t| t.id).collect();
        assert!(ids.contains(&10));
        assert!(ids.contains(&20));
        let updated_10 = merged.iter().find(|t| t.id == 10).unwrap();
        assert_eq!(updated_10.title, "Local Track (HQ)");
        assert!(updated_10.artwork_url.is_some());
    }

    #[test]
    fn date_helpers_roundtrip_leap_years_and_offsets() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(
            civil_from_days(days_from_civil(2024, 2, 29) + 1),
            (2024, 3, 1)
        );
        assert_eq!(offset_ymd("2025-03-01", -1), Some("2025-02-28".to_string()));
        assert_eq!(offset_ymd("2024-03-01", -1), Some("2024-02-29".to_string()));
        assert_eq!(offset_ymd("2025-01-01", -1), Some("2024-12-31".to_string()));
        assert_eq!(parse_ymd("2025-02-29"), None);
        assert_eq!(parse_ymd("not-a-date"), None);
        assert!(parse_ymd(&today_ymd()).is_some());
    }

    #[test]
    fn daily_listening_stats_schema_increment_and_snapshot_work() {
        let db = Db::open_in_memory().unwrap();
        db.init_schema().unwrap();

        // No-op on empty date or zero increments.
        db.increment_daily_listening_stats("", 30, 1).unwrap();
        db.increment_daily_listening_stats("2025-03-03", 0, 0).unwrap();
        assert!(db.list_daily_listening_stats("2020-01-01").unwrap().is_empty());

        // Accumulate across month boundary: Feb 27, Feb 28, Mar 1, Mar 2, with today = Mar 3 (0 activity).
        db.increment_daily_listening_stats("2025-02-10", 600, 3).unwrap();
        db.increment_daily_listening_stats("2025-02-27", 120, 1).unwrap();
        db.increment_daily_listening_stats("2025-02-28", 180, 2).unwrap();
        db.increment_daily_listening_stats("2025-03-01", 240, 2).unwrap();
        db.increment_daily_listening_stats("2025-03-01", 60, 1).unwrap();
        db.increment_daily_listening_stats("2025-03-02", 90, 1).unwrap();

        let listed = db.list_daily_listening_stats("2025-02-28").unwrap();
        assert_eq!(
            listed,
            vec![
                DailyListeningStat {
                    date_ymd: "2025-02-28".to_string(),
                    play_seconds: 180,
                    tracks_played: 2,
                },
                DailyListeningStat {
                    date_ymd: "2025-03-01".to_string(),
                    play_seconds: 300,
                    tracks_played: 3,
                },
                DailyListeningStat {
                    date_ymd: "2025-03-02".to_string(),
                    play_seconds: 90,
                    tracks_played: 1,
                },
            ]
        );

        // Today (2025-03-03) has 0, so streak counts consecutive days ending yesterday (Feb 27..Mar 2 = 4 days).
        let snap_yesterday_streak = db.get_listening_stats_snapshot("2025-03-03", 6).unwrap();
        assert_eq!(snap_yesterday_streak.today_ymd, "2025-03-03");
        assert_eq!(snap_yesterday_streak.today_seconds, 0);
        assert_eq!(snap_yesterday_streak.today_tracks, 0);
        assert_eq!(snap_yesterday_streak.last_7d_seconds, 120 + 180 + 300 + 90);
        assert_eq!(snap_yesterday_streak.last_7d_tracks, 1 + 2 + 3 + 1);
        assert_eq!(snap_yesterday_streak.active_streak_days, 4);
        assert_eq!(snap_yesterday_streak.total_seconds, 600 + 120 + 180 + 300 + 90);
        assert_eq!(snap_yesterday_streak.total_tracks, 3 + 1 + 2 + 3 + 1);
        // Lookback of 6 days from 2025-03-03 starts at 2025-02-25, excluding 2025-02-10.
        assert_eq!(snap_yesterday_streak.days.len(), 4);

        // Adding activity today extends streak to 5.
        db.increment_daily_listening_stats("2025-03-03", 45, 1).unwrap();
        let snap_today = db.get_listening_stats_snapshot("2025-03-03", 30).unwrap();
        assert_eq!(snap_today.today_seconds, 45);
        assert_eq!(snap_today.today_tracks, 1);
        assert_eq!(snap_today.active_streak_days, 5);
        assert_eq!(snap_today.last_7d_seconds, 120 + 180 + 300 + 90 + 45);
        assert_eq!(snap_today.last_7d_tracks, 8);
        // Lookback of 30 days from 2025-03-03 includes 2025-02-10 plus Feb 27..Mar 3.
        assert_eq!(snap_today.days.len(), 6);
        assert_eq!(snap_today.days[0].date_ymd, "2025-02-10");
    }
}
