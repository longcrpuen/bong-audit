//! Regenerable on-disk cache accounting and clearing.
//!
//! Only the directories listed in [`CACHE_DIRS`] are ever measured or cleared.
//! User data (`bong.db`, `bong.db-wal`, `bong.db-shm`, `config.json`, logs,
//! likes, history, playlists) is never touched.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

/// Regenerable cache subdirectories inside Bông's data directory.
pub const CACHE_DIRS: &[&str] = &["thumbs", "http_cache", "stream_cache"];

/// Minimum interval (seconds) between automatic background size re-measurements.
pub const REMEASURE: f64 = 10.0;

/// Resolve the data directory containing `bong.db`, `config.json`, and cache folders.
pub fn resolve_data_dir(config_path: Option<&Path>) -> PathBuf {
    if let Some(parent) = config_path.and_then(Path::parent) {
        if !parent.as_os_str().is_empty() {
            return parent.to_path_buf();
        }
    }
    if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
        let trimmed = local_app_data.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed).join("bong");
        }
    }
    PathBuf::from(".")
}

/// Total bytes occupied on disk across all [`CACHE_DIRS`].
pub fn size(data_dir: &Path) -> u64 {
    CACHE_DIRS.iter().map(|d| dir_size(&data_dir.join(d))).sum()
}

/// Clear contents of every directory in [`CACHE_DIRS`], keeping top-level cache
/// directories intact so active fetches can keep writing into them.
///
/// Locked or in-use files are skipped gracefully without panicking. Returns bytes freed.
pub fn clear(data_dir: &Path) -> u64 {
    CACHE_DIRS.iter().map(|d| clear_dir(&data_dir.join(d))).sum()
}

fn dir_size(dir: &Path) -> u64 {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return 0;
    };
    rd.flatten()
        .map(|entry| match entry.file_type() {
            Ok(ft) if ft.is_dir() => dir_size(&entry.path()),
            Ok(ft) if ft.is_file() => entry.metadata().map_or(0, |m| m.len()),
            _ => 0,
        })
        .sum()
}

fn clear_dir(dir: &Path) -> u64 {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut freed = 0u64;
    for entry in rd.flatten() {
        let path = entry.path();
        match entry.file_type() {
            Ok(ft) if ft.is_dir() => {
                freed += clear_dir(&path);
                let _ = std::fs::remove_dir(&path);
            }
            Ok(_) => {
                let len = entry.metadata().map_or(0, |m| m.len());
                if std::fs::remove_file(&path).is_ok() {
                    freed += len;
                }
            }
            Err(_) => {}
        }
    }
    freed
}

fn lock_inner(inner: &Mutex<Inner>) -> MutexGuard<'_, Inner> {
    inner.lock().unwrap_or_else(|e| e.into_inner())
}

/// Asynchronous off-UI-thread cache size tracker and cleaner.
#[derive(Default)]
pub struct Storage {
    inner: Arc<Mutex<Inner>>,
    measured: Option<f64>,
}

#[derive(Default)]
struct Inner {
    size: Option<u64>,
    clearing: bool,
    measuring: bool,
    discard_measurement: bool,
    freed: Option<u64>,
}

struct Measurement(Arc<Mutex<Inner>>);

impl Drop for Measurement {
    fn drop(&mut self) {
        let mut state = lock_inner(&self.0);
        state.measuring = false;
        state.discard_measurement = false;
    }
}

impl Storage {
    /// Return the most recently measured cache size, triggering a background
    /// re-measurement when stale (`> REMEASURE` seconds old) and no worker is active.
    pub fn size(&mut self, ctx: &egui::Context, data_dir: &Path, now: f64) -> Option<u64> {
        let stale = self.measured.is_none_or(|at| now - at > REMEASURE);
        let mut state = lock_inner(&self.inner);
        let cached = state.size;
        if stale && !state.clearing && !state.measuring {
            state.measuring = true;
            drop(state);

            let measurement = Measurement(self.inner.clone());
            let (dir, ctx) = (data_dir.to_owned(), ctx.clone());
            match std::thread::Builder::new().spawn(move || {
                let bytes = size(&dir);
                let mut state = lock_inner(&measurement.0);
                if !state.discard_measurement {
                    state.size = Some(bytes);
                }
                drop(state);
                drop(measurement);
                ctx.request_repaint();
            }) {
                Ok(_) => self.measured = Some(now),
                Err(err) => tracing::warn!("storage: could not start size measurement: {err}"),
            }
        }
        cached
    }

    /// Return the last known measured size without scheduling a new measurement.
    #[cfg(test)]
    pub fn known(&self) -> Option<u64> {
        lock_inner(&self.inner).size
    }

    /// Whether a background cache clear is currently in progress.
    pub fn clearing(&self) -> bool {
        lock_inner(&self.inner).clearing
    }

    /// Clear all regenerable cache directories on a background thread.
    pub fn clear(&mut self, ctx: &egui::Context, data_dir: &Path) {
        let mut g = lock_inner(&self.inner);
        if g.clearing {
            return;
        }
        g.clearing = true;
        // The clear worker will publish the size it measures after deleting files.
        g.discard_measurement = g.measuring;
        drop(g);

        let (inner, dir, ctx) = (self.inner.clone(), data_dir.to_owned(), ctx.clone());
        std::thread::spawn(move || {
            let freed = clear(&dir);
            let left = size(&dir);
            tracing::info!("storage: cleared cache, {freed} bytes freed, {left} bytes remaining");
            let mut g = lock_inner(&inner);
            (g.size, g.freed, g.clearing) = (Some(left), Some(freed), false);
            drop(g);
            ctx.request_repaint();
        });
    }

    /// Take the number of bytes freed by the last completed clear, if not yet consumed.
    pub fn take_freed(&self) -> Option<u64> {
        lock_inner(&self.inner).freed.take()
    }
}

/// Format a byte count into a compact human-readable storage label.
pub fn size_text(bytes: u64) -> String {
    const MIB: u64 = 1024 * 1024;
    const GIB: u64 = 1024 * 1024 * 1024;
    if bytes == 0 {
        "0 MB".to_owned()
    } else if bytes < MIB {
        "< 1 MB".to_owned()
    } else if bytes < GIB {
        format!("{} MB", (bytes as f64 / MIB as f64).round() as u64)
    } else {
        format!("{:.1} GB", bytes as f64 / GIB as f64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn make_temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("bong-cache-test-{}-{}", std::process::id(), name));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create test temp dir");
        dir
    }

    fn write_sized(base: &Path, rel: &str, len: usize) {
        let path = base.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create parent dir");
        }
        std::fs::write(&path, vec![b'x'; len]).expect("write test file");
    }

    #[test]
    fn clears_only_regenerable_cache_and_preserves_db_config_logs() {
        let dir = make_temp_dir("preserves");

        write_sized(&dir, "thumbs/a", 120);
        write_sized(&dir, "thumbs/sub/b", 80);
        write_sized(&dir, "http_cache/c", 300);
        write_sized(&dir, "stream_cache/d", 500);

        let preserved = [
            ("bong.db", 64),
            ("bong.db-wal", 32),
            ("bong.db-shm", 16),
            ("config.json", 48),
            ("logs/bong.log", 200),
            ("playlists/fav.json", 90),
        ];
        for (rel, len) in preserved {
            write_sized(&dir, rel, len);
        }

        assert_eq!(size(&dir), 1000);
        let freed = clear(&dir);
        assert_eq!(freed, 1000);
        assert_eq!(size(&dir), 0);

        assert!(dir.join("thumbs").is_dir());
        assert_eq!(
            std::fs::read_dir(dir.join("thumbs"))
                .expect("read thumbs dir")
                .count(),
            0
        );
        assert!(dir.join("http_cache").is_dir());
        assert!(dir.join("stream_cache").is_dir());

        for (rel, len) in preserved {
            let p = dir.join(rel);
            assert!(p.exists(), "{rel} must be preserved");
            assert_eq!(
                std::fs::metadata(&p).expect("stat preserved").len(),
                len as u64
            );
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn size_text_formats_human_readable_units() {
        assert_eq!(size_text(0), "0 MB");
        assert_eq!(size_text(1), "< 1 MB");
        assert_eq!(size_text(1000), "< 1 MB");
        assert_eq!(size_text(1_048_576), "1 MB");
        assert_eq!(size_text(98 * 1024 * 1024 + 300_000), "98 MB");
        assert_eq!(size_text(1536 * 1024 * 1024), "1.5 GB");
    }

    #[test]
    fn stale_size_calls_skip_an_in_flight_measurement() {
        let ctx = egui::Context::default();
        let mut storage = Storage::default();
        {
            let mut state = lock_inner(&storage.inner);
            state.size = Some(42);
            state.measuring = true;
        }
        let measurement = Measurement(storage.inner.clone());

        assert_eq!(storage.size(&ctx, Path::new("."), 1.0), Some(42));
        assert_eq!(
            storage.size(&ctx, Path::new("."), 1.0 + REMEASURE * 2.0),
            Some(42)
        );
        assert_eq!(storage.measured, None);
        assert!(lock_inner(&storage.inner).measuring);

        drop(measurement);
        assert!(!lock_inner(&storage.inner).measuring);
    }

    #[test]
    fn storage_measures_and_clears_off_ui_thread() {
        let dir = make_temp_dir("async");
        write_sized(&dir, "thumbs/cover.jpg", 4096);
        write_sized(&dir, "http_cache/feed.json", 1024);

        let ctx = egui::Context::default();
        let mut storage = Storage::default();

        let _ = storage.size(&ctx, &dir, 1.0);
        let deadline = Instant::now() + Duration::from_secs(5);
        while storage.known().is_none() {
            assert!(Instant::now() < deadline, "timed out waiting for size()");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(storage.known(), Some(5120));

        storage.clear(&ctx, &dir);
        let deadline = Instant::now() + Duration::from_secs(5);
        while storage.clearing() {
            assert!(Instant::now() < deadline, "timed out waiting for clear()");
            std::thread::sleep(Duration::from_millis(10));
        }

        assert_eq!(storage.take_freed(), Some(5120));
        assert_eq!(storage.take_freed(), None);
        assert_eq!(storage.known(), Some(0));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
