use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant, SystemTime};

use egui::{Color32, ColorImage, TextureHandle, TextureOptions};
use tokio::sync::Semaphore;

pub const ARTWORK_DIM: u32 = 160;
const DISK_CACHE_KEY_PREFIX: &[u8] = b"t160v4:";
pub const BACKDROP_DIM: usize = 64;
pub const PALETTE_SAMPLE_SIZE: usize = 64;
pub const BACKDROP_TINT: f32 = 0.45;
pub const BACKDROP_TINT_LUMA: f32 = 110.0;
/// GPU texture memory budget (mip0 + mip1 accounted) before least-recently-drawn covers are evicted.
pub const TEXTURE_BUDGET: usize = 14 * 1024 * 1024;
pub const TEXTURE_EVICT_TARGET: usize = 10 * 1024 * 1024;
/// Covers >= 1 MiB not drawn for 30s are evicted even under budget.
pub const BIG_TEXTURE_BYTES: usize = 1024 * 1024;
pub const BIG_UNUSED: Duration = Duration::from_secs(30);
/// Smaller covers not drawn for 60s are evicted on periodic sweeps.
pub const SMALL_UNUSED: Duration = Duration::from_secs(60);
/// On-disk thumbnail cache cap, trimmed oldest-first at startup.
pub const DISK_BUDGET: u64 = 64 * 1024 * 1024;
const DISK_MAX_FILE: usize = 256 * 1024;
static DISK_TEMP_ID: AtomicU64 = AtomicU64::new(0);
const SWEEP_INTERVAL: Duration = Duration::from_secs(1);
const MAX_CONCURRENT_FETCHES: usize = 4;
const MAX_IMAGE_BYTES: usize = 8 * 1024 * 1024;
const MAX_FAILED_CACHE: usize = 256;

/// Rewrites small SoundCloud CDN artwork/avatar URLs (`-large.`, `-t50x50.`, `-badge.`,
/// `-small.`, `-t120x120.`, etc.) to `-t300x300.` while preserving `-t500x500.` and non-`sndcdn.com`
/// URLs untouched.
pub fn preferred_artwork_url(url: &str) -> String {
    bong::models::normalize_soundcloud_artwork_url(url)
}

/// Ordered candidate URLs for fetching artwork: upgraded `-t300x300.` first, then original/baseline
/// `-large.` fallback in case `-t300x300.` returns HTTP 404.
pub fn artwork_fetch_candidates(url: &str) -> Vec<String> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let preferred = preferred_artwork_url(trimmed);
    let mut candidates = vec![preferred.clone()];
    if preferred != trimmed {
        candidates.push(trimmed.to_string());
    } else if let Some(fallback) = bong::models::fallback_soundcloud_artwork_url(&preferred) {
        candidates.push(fallback);
    }
    candidates
}

/// Detects SoundCloud default placeholder avatar URLs so we can paint a clean tonal silhouette.
pub fn is_default_avatar_url(url: &str) -> bool {
    url.contains("default_avatar")
}

/// Box-averages any cover image down to `64x64` (nearest-cell fallback for tiny inputs).
pub fn downscale_backdrop(src: &ColorImage) -> ColorImage {
    let [w, h] = src.size;
    let mut out = ColorImage::new([BACKDROP_DIM; 2], Color32::BLACK);
    if w == 0 || h == 0 {
        return out;
    }
    for cy in 0..BACKDROP_DIM {
        let y0 = cy * h / BACKDROP_DIM;
        let y1 = ((cy + 1) * h / BACKDROP_DIM).max(y0 + 1).min(h);
        for cx in 0..BACKDROP_DIM {
            let x0 = cx * w / BACKDROP_DIM;
            let x1 = ((cx + 1) * w / BACKDROP_DIM).max(x0 + 1).min(w);
            let (mut r, mut g, mut b, mut n) = (0u32, 0u32, 0u32, 0u32);
            for y in y0..y1 {
                for x in x0..x1 {
                    let p = src.pixels[y * w + x];
                    r += u32::from(p.r());
                    g += u32::from(p.g());
                    b += u32::from(p.b());
                    n += 1;
                }
            }
            out.pixels[cy * BACKDROP_DIM + cx] =
                Color32::from_rgb((r / n) as u8, (g / n) as u8, (b / n) as u8);
        }
    }
    out
}

struct CachedArtwork {
    texture: TextureHandle,
    accent: Color32,
    bytes: usize,
    last_used: u64,
    drawn: Instant,
}

enum ArtworkLoadResult {
    Full {
        gen_id: u64,
        url: String,
        image: Option<ColorImage>,
    },
    BackdropSmall {
        gen_id: u64,
        url: String,
        small: Option<ColorImage>,
    },
}

/// GPU-backed artwork texture cache with byte budget, periodic TTL eviction, active-track
/// pinning, zero retained CPU copies after upload, and bounded on-disk thumbnail cache.
pub struct ArtworkCache {
    entries: HashMap<String, CachedArtwork>,
    pinned: HashSet<String>,
    active_url: Option<String>,
    /// Only the active track's `64x64` backdrop source is kept on CPU (16 KiB max).
    active_small: Option<(String, ColorImage)>,
    small_in_flight: Option<String>,
    small_attempted: Option<String>,
    total_bytes: usize,
    max_entries: Option<usize>,
    last_sweep: Instant,
    access_clock: u64,
    fetch_gen: Arc<AtomicU64>,
    in_flight: HashSet<String>,
    failed: HashSet<String>,
    local_covers: HashMap<String, PathBuf>,
    disk_dir: Option<PathBuf>,
    semaphore: Arc<Semaphore>,
    http: reqwest::Client,
    rt: tokio::runtime::Handle,
    tx: mpsc::Sender<ArtworkLoadResult>,
    rx: mpsc::Receiver<ArtworkLoadResult>,
}

impl ArtworkCache {
    pub fn new(http: reqwest::Client, rt: tokio::runtime::Handle) -> Self {
        Self::create(http, rt, None, None)
    }

    pub fn new_with_disk_dir(
        http: reqwest::Client,
        rt: tokio::runtime::Handle,
        disk_dir: PathBuf,
    ) -> Self {
        let _ = std::fs::create_dir_all(&disk_dir);
        let trim_dir = disk_dir.clone();
        rt.spawn_blocking(move || trim_disk_cache(&trim_dir, DISK_BUDGET));
        Self::create(http, rt, None, Some(disk_dir))
    }

    #[cfg(test)]
    pub fn with_capacity(
        http: reqwest::Client,
        rt: tokio::runtime::Handle,
        max_entries: usize,
    ) -> Self {
        Self::create(http, rt, Some(max_entries.max(1)), None)
    }

    fn create(
        http: reqwest::Client,
        rt: tokio::runtime::Handle,
        max_entries: Option<usize>,
        disk_dir: Option<PathBuf>,
    ) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            entries: HashMap::new(),
            pinned: HashSet::new(),
            active_url: None,
            active_small: None,
            small_in_flight: None,
            small_attempted: None,
            total_bytes: 0,
            max_entries,
            last_sweep: Instant::now(),
            access_clock: 0,
            fetch_gen: Arc::new(AtomicU64::new(0)),
            in_flight: HashSet::new(),
            failed: HashSet::new(),
            local_covers: HashMap::new(),
            disk_dir,
            semaphore: Arc::new(Semaphore::new(MAX_CONCURRENT_FETCHES)),
            http,
            rt,
            tx,
            rx,
        }
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[cfg(test)]
    pub fn contains(&self, url: &str) -> bool {
        self.entries.contains_key(url)
    }

    #[cfg(test)]
    pub fn total_bytes(&self) -> usize {
        self.total_bytes
    }

    #[cfg(test)]
    pub fn in_flight_len(&self) -> usize {
        self.in_flight.len()
    }

    #[cfg(test)]
    pub fn entry_drawn_at(&self, url: &str) -> Option<Instant> {
        self.entries.get(url.trim()).map(|e| e.drawn)
    }

    #[cfg(test)]
    pub fn fetch_gen(&self) -> u64 {
        self.fetch_gen.load(Ordering::Acquire)
    }

    /// Registers a locally downloaded cover path for `artwork_url` (and its normalized
    /// `-t300x300` variant / `file://` key) so offline covers load directly from disk before HTTP.
    pub fn register_local_cover(&mut self, artwork_url: Option<&str>, cover_path: &Path) {
        let path_buf = cover_path.to_path_buf();
        let file_key = format!("file://{}", cover_path.display());
        self.failed.remove(&file_key);
        self.local_covers.insert(file_key, path_buf.clone());
        if let Some(raw) = artwork_url.map(str::trim).filter(|s| !s.is_empty()) {
            self.failed.remove(raw);
            self.local_covers.insert(raw.to_string(), path_buf.clone());
            let pref = preferred_artwork_url(raw);
            self.failed.remove(&pref);
            self.local_covers.insert(pref, path_buf);
        }
    }

    /// Unregisters local cover overrides for a deleted download.
    pub fn unregister_local_cover(&mut self, artwork_url: Option<&str>, cover_path: Option<&Path>) {
        if let Some(path) = cover_path {
            let file_key = format!("file://{}", path.display());
            self.local_covers.remove(&file_key);
            self.local_covers.retain(|_, v| v != path);
        }
        if let Some(raw) = artwork_url.map(str::trim).filter(|s| !s.is_empty()) {
            self.local_covers.remove(raw);
            self.local_covers.remove(&preferred_artwork_url(raw));
        }
    }

    pub fn clear_local_covers(&mut self) {
        self.local_covers.clear();
    }

    fn resolve_local_cover_path(&self, url: &str) -> Option<PathBuf> {
        self.local_covers.get(url).cloned()
    }

    fn is_fetchable_url(&self, url: &str) -> bool {
        is_http_url(url) || self.local_covers.contains_key(url)
    }

    /// Pins the currently playing/loading cover and active backdrop cover against eviction.
    /// If the active cover is already in the GPU cache without a `64x64` backdrop image, reloads
    /// the small image asynchronously from the disk thumbnail cache (or HTTP fallback).
    pub fn set_pinned(
        &mut self,
        ctx: &egui::Context,
        active_url: Option<&str>,
        backdrop_url: Option<&str>,
    ) {
        let active = active_url.map(str::trim).filter(|s| !s.is_empty());
        let backdrop = backdrop_url.map(str::trim).filter(|s| !s.is_empty());

        self.pinned.clear();
        if let Some(u) = active {
            self.pinned.insert(u.to_owned());
        }
        if let Some(u) = backdrop {
            self.pinned.insert(u.to_owned());
        }

        let active_changed = self.active_url.as_deref() != active;
        self.active_url = active.map(str::to_owned);
        if active_changed {
            self.active_small = None;
            self.small_in_flight = None;
            self.small_attempted = None;
        }
        if let Some(u) = active {
            if self.active_small.as_ref().is_some_and(|(k, _)| k == u) {
                return;
            }
            if self.entries.contains_key(u)
                && !self.in_flight.contains(u)
                && self.small_in_flight.as_deref() != Some(u)
                && self.small_attempted.as_deref() != Some(u)
                && self.is_fetchable_url(u)
            {
                let url_owned = u.to_owned();
                self.small_in_flight = Some(url_owned.clone());
                self.small_attempted = Some(url_owned.clone());
                self.spawn_fetch(ctx, url_owned, true);
            }
        }
    }

    fn spawn_fetch(&self, ctx: &egui::Context, url: String, backdrop_only: bool) {
        let sem = self.semaphore.clone();
        let http = self.http.clone();
        let disk_dir = self.disk_dir.clone();
        let local_cover = self.resolve_local_cover_path(&url);
        let tx = self.tx.clone();
        let repaint_ctx = ctx.clone();
        let fetch_gen = Arc::clone(&self.fetch_gen);
        let gen_id = fetch_gen.load(Ordering::Acquire);

        self.rt.spawn(async move {
            if fetch_gen.load(Ordering::Acquire) != gen_id {
                return;
            }
            let _permit = match sem.acquire_owned().await {
                Ok(p) => p,
                Err(_) => return,
            };
            if fetch_gen.load(Ordering::Acquire) != gen_id {
                return;
            }
            let decoded =
                fetch_or_load_cached(&http, &url, disk_dir.as_deref(), local_cover).await;
            if fetch_gen.load(Ordering::Acquire) != gen_id {
                return;
            }
            let msg = if backdrop_only {
                ArtworkLoadResult::BackdropSmall {
                    gen_id,
                    url,
                    small: decoded.map(|img| downscale_backdrop(&img)),
                }
            } else {
                ArtworkLoadResult::Full {
                    gen_id,
                    url,
                    image: decoded,
                }
            };
            let _ = tx.send(msg);
            repaint_ctx.request_repaint();
        });
    }

    /// Returns the pre-computed ambient accent color for a cached artwork URL (O(1) lookup).
    pub fn accent_color(&self, url: &str) -> Option<Color32> {
        self.entries.get(url.trim()).map(|entry| entry.accent)
    }

    /// Returns the cached `64x64` box-averaged backdrop image for the active cover if ready.
    pub fn small_image(&self, url: &str) -> Option<&ColorImage> {
        let trimmed = url.trim();
        self.active_small
            .as_ref()
            .filter(|(k, _)| k == trimmed)
            .map(|(_, img)| img)
    }

    /// Uploads any finished background-decoded thumbnails into `egui` textures and drops CPU copies.
    pub fn poll(&mut self, ctx: &egui::Context) {
        let cur_gen = self.fetch_gen.load(Ordering::Acquire);
        while let Ok(res) = self.rx.try_recv() {
            match res {
                ArtworkLoadResult::Full { gen_id, url, image } => {
                    if gen_id != cur_gen {
                        continue;
                    }
                    self.in_flight.remove(&url);
                    match image {
                        Some(image) => {
                            self.insert_image(ctx, url, image);
                        }
                        None => {
                            if self.failed.len() >= MAX_FAILED_CACHE {
                                self.failed.clear();
                            }
                            self.failed.insert(url);
                        }
                    }
                }
                ArtworkLoadResult::BackdropSmall { gen_id, url, small } => {
                    if gen_id != cur_gen {
                        continue;
                    }
                    if self.small_in_flight.as_deref() == Some(url.as_str()) {
                        self.small_in_flight = None;
                    }
                    if let Some(img) = small {
                        if self.active_url.as_deref() == Some(url.as_str()) {
                            self.active_small = Some((url, img));
                        }
                    }
                }
            }
        }
    }

    pub fn insert_image(&mut self, ctx: &egui::Context, url: String, image: ColorImage) {
        let now = Instant::now();
        self.access_clock = self.access_clock.wrapping_add(1);
        let clock = self.access_clock;
        let accent = extract_vivid_accent(&image);
        if self.active_url.as_deref() == Some(url.as_str()) {
            self.active_small = Some((url.clone(), downscale_backdrop(&image)));
        }
        let tex_name = format!("art:{url}");
        // Moves `image` directly into egui's texture delta; no CPU pixel copy stays in cache.
        let texture = ctx.load_texture(tex_name, image, TextureOptions::LINEAR);
        // Account for the 2-mip D3D11 SRV chain (mip0 + 1/4-area mip1).
        let bytes = texture.byte_size().saturating_mul(5) / 4;
        if let Some(prev) = self.entries.insert(
            url,
            CachedArtwork {
                texture,
                accent,
                bytes,
                last_used: clock,
                drawn: now,
            },
        ) {
            self.total_bytes = self.total_bytes.saturating_sub(prev.bytes);
        }
        self.total_bytes = self.total_bytes.saturating_add(bytes);
        self.evict_if_needed();
    }

    #[cfg(test)]
    pub fn insert_with_bytes_at(
        &mut self,
        ctx: &egui::Context,
        url: String,
        bytes: usize,
        drawn: Instant,
    ) {
        self.access_clock = self.access_clock.wrapping_add(1);
        let clock = self.access_clock;
        let texture = ctx.load_texture(
            format!("art:{url}"),
            ColorImage::new([1, 1], Color32::GRAY),
            TextureOptions::LINEAR,
        );
        if let Some(prev) = self.entries.insert(
            url,
            CachedArtwork {
                texture,
                accent: Color32::GRAY,
                bytes,
                last_used: clock,
                drawn,
            },
        ) {
            self.total_bytes = self.total_bytes.saturating_sub(prev.bytes);
        }
        self.total_bytes = self.total_bytes.saturating_add(bytes);
        self.evict_if_needed();
    }

    /// Drops all GPU `TextureHandle`s (including pinned covers) after D3D11 device loss so
    /// every visible cover reloads onto the freshly created device.
    pub fn clear_gpu_textures(&mut self) {
        self.entries.clear();
        self.total_bytes = 0;
    }

    /// Evicts every non-pinned cached cover texture while keeping active and backdrop pins,
    /// bumps the fetch generation to ignore stale in-flight decodes, and drains pending channel
    /// payloads so decoded `ColorImage` buffers never sit stranded while minimized.
    /// Dropped `TextureHandle`s enqueue `textures_delta.free` in `egui::Context` so D3D11
    /// can release iGPU UMA allocations before `ClearState(); Flush(); Trim();`.
    pub fn evict_non_pinned(&mut self) {
        self.fetch_gen.fetch_add(1, Ordering::AcqRel);
        self.in_flight.clear();
        self.small_in_flight = None;
        if self.active_small.is_none() {
            self.small_attempted = None;
        }
        while self.rx.try_recv().is_ok() {}
        let mut removed_bytes = 0usize;
        let pinned = &self.pinned;
        self.entries.retain(|url, entry| {
            if pinned.contains(url) {
                true
            } else {
                removed_bytes = removed_bytes.saturating_add(entry.bytes);
                false
            }
        });
        self.total_bytes = self.total_bytes.saturating_sub(removed_bytes);
    }

    /// Periodic TTL + budget sweep. Runs at most once per second on active frames and never
    /// requests repaints or wakes idle `0 FPS` mode.
    pub fn sweep(&mut self, now: Instant) {
        if now.saturating_duration_since(self.last_sweep) < SWEEP_INTERVAL {
            return;
        }
        self.sweep_now(now);
    }

    pub fn sweep_now(&mut self, now: Instant) {
        self.last_sweep = now;
        let mut removed_bytes = 0usize;
        let pinned = &self.pinned;
        self.entries.retain(|url, entry| {
            if pinned.contains(url) {
                return true;
            }
            let unused_for = now.saturating_duration_since(entry.drawn);
            let keep = if entry.bytes >= BIG_TEXTURE_BYTES {
                unused_for < BIG_UNUSED
            } else {
                unused_for < SMALL_UNUSED
            };
            if !keep {
                removed_bytes = removed_bytes.saturating_add(entry.bytes);
            }
            keep
        });
        self.total_bytes = self.total_bytes.saturating_sub(removed_bytes);
        self.evict_if_needed();
    }

    fn evict_if_needed(&mut self) {
        if self.total_bytes > TEXTURE_BUDGET {
            let mut candidates: Vec<(u64, String)> = self
                .entries
                .iter()
                .filter(|(k, _)| !self.pinned.contains(*k))
                .map(|(k, e)| (e.last_used, k.clone()))
                .collect();
            candidates.sort_unstable_by_key(|(used, _)| *used);
            for (_, key) in candidates {
                if self.total_bytes <= TEXTURE_EVICT_TARGET {
                    break;
                }
                if let Some(evicted) = self.entries.remove(&key) {
                    self.total_bytes = self.total_bytes.saturating_sub(evicted.bytes);
                }
            }
        }
        if let Some(max_entries) = self.max_entries {
            while self.entries.len() > max_entries {
                let lru_key = self
                    .entries
                    .iter()
                    .filter(|(k, _)| !self.pinned.contains(*k))
                    .min_by_key(|(_, entry)| entry.last_used)
                    .map(|(k, _)| k.clone());
                let Some(key) = lru_key else {
                    break;
                };
                if let Some(evicted) = self.entries.remove(&key) {
                    self.total_bytes = self.total_bytes.saturating_sub(evicted.bytes);
                }
            }
        }
    }

    /// Returns an already-uploaded texture ID without updating LRU/TTL draw timestamps
    /// or enqueueing a network/disk fetch.
    pub fn get_cached_peek(&self, url: &str) -> Option<egui::TextureId> {
        self.entries.get(url.trim()).map(|entry| entry.texture.id())
    }

    /// Returns an already-uploaded texture ID without enqueueing a network or disk fetch.
    pub fn get_cached(&mut self, url: &str) -> Option<egui::TextureId> {
        let trimmed = url.trim();
        let entry = self.entries.get_mut(trimmed)?;
        self.access_clock = self.access_clock.wrapping_add(1);
        entry.last_used = self.access_clock;
        entry.drawn = Instant::now();
        Some(entry.texture.id())
    }

    pub fn get_or_request(&mut self, ctx: &egui::Context, url: &str) -> Option<egui::TextureId> {
        let trimmed = url.trim();
        if let Some(id) = self.get_cached(trimmed) {
            return Some(id);
        }

        if !self.is_fetchable_url(trimmed)
            || self.in_flight.contains(trimmed)
            || self.failed.contains(trimmed)
        {
            return None;
        }

        let url_owned = trimmed.to_string();
        self.in_flight.insert(url_owned.clone());
        self.spawn_fetch(ctx, url_owned, false);

        None
    }
}

fn is_http_url(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

/// Deterministic FNV-1a 64-bit filename (versioned by variant prefix so stale `100x100`
/// cache files refresh cleanly) so disk cache paths stay stable across launches.
pub fn disk_cache_path(dir: &Path, url: &str) -> PathBuf {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in DISK_CACHE_KEY_PREFIX.iter().chain(url.as_bytes()) {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    dir.join(format!("{hash:016x}"))
}

/// Keeps the on-disk thumbnail cache under `budget` bytes by deleting oldest-modified files first.
pub fn trim_disk_cache(dir: &Path, budget: u64) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(SystemTime, u64, PathBuf)> = rd
        .flatten()
        .filter_map(|entry| {
            let meta = entry.metadata().ok()?;
            if !meta.is_file() {
                return None;
            }
            Some((meta.modified().ok()?, meta.len(), entry.path()))
        })
        .collect();
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    if total <= budget {
        return;
    }
    files.sort_unstable_by_key(|a| a.0);
    for (_, len, path) in files {
        if total <= budget {
            break;
        }
        if std::fs::remove_file(path).is_ok() {
            total = total.saturating_sub(len);
        }
    }
}

pub fn is_vivid_color(c: Color32) -> bool {
    let max = c.r().max(c.g()).max(c.b());
    let min = c.r().min(c.g()).min(c.b());
    max.saturating_sub(min) >= 20
}

/// Minimum share of sampled pixels a hue sector needs to qualify (`ytm-rs/src/art.rs` `VIVID_SHARE`).
pub const VIVID_SHARE: f32 = 0.015;
const SECTORS: usize = 12;
/// Neutral cool slate used when no hue sector qualifies (grayscale / low-chroma selfies).
const NEUTRAL_HUE: f32 = 250.0;
const NEUTRAL_CHROMA: f32 = 0.025;
/// Light Mode page base (`ytm-rs/src/theme.rs` `BG_LIGHT`, `#f6f4f8`).
pub const BG_LIGHT: Color32 = Color32::from_rgb(246, 244, 248);

/// Clean, muddy-hue-free palette derived from a cover (OKLCH scored).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CoverPalette {
    pub dark_surface_tint: Color32,
    pub light_surface_tint: Color32,
    /// Accent lifted for legibility on dark (`L >= 0.65`).
    pub clean_accent: Color32,
    /// Accent deepened for `>= 3:1` contrast on `BG_LIGHT`.
    pub light_accent: Color32,
}

fn srgb_to_linear(v: f32) -> f32 {
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

fn linear_to_srgb(v: f32) -> f32 {
    if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

/// sRGB (0..=255) -> OKLCH `(L, C, h_deg)`.
pub fn rgb_to_oklch(r: u8, g: u8, b: u8) -> (f32, f32, f32) {
    let (r, g, b) = (
        srgb_to_linear(f32::from(r) / 255.0),
        srgb_to_linear(f32::from(g) / 255.0),
        srgb_to_linear(f32::from(b) / 255.0),
    );
    let l = (0.412_221_47 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    let ol = 0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s;
    let oa = 1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s;
    let ob = 0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s;
    (ol, oa.hypot(ob), ob.atan2(oa).to_degrees().rem_euclid(360.0))
}

fn oklch_to_linear(l: f32, c: f32, h_deg: f32) -> [f32; 3] {
    let (sin, cos) = h_deg.to_radians().sin_cos();
    let (a, b) = (c * cos, c * sin);
    let l_ = (l + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let m_ = (l - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let s_ = (l - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    [
        4.076_741_7 * l_ - 3.307_711_6 * m_ + 0.230_969_93 * s_,
        -1.268_438 * l_ + 2.609_757_4 * m_ - 0.341_319_4 * s_,
        -0.004_196_086 * l_ - 0.703_418_6 * m_ + 1.707_614_7 * s_,
    ]
}

/// OKLCH -> sRGB, shrinking chroma until the colour is inside the sRGB gamut.
pub fn oklch_to_color(l: f32, c: f32, h_deg: f32) -> Color32 {
    let mut chroma = c.max(0.0);
    let mut lin = oklch_to_linear(l, chroma, h_deg);
    for _ in 0..24 {
        if lin.iter().all(|v| (-0.001..=1.001).contains(v)) {
            break;
        }
        chroma *= 0.92;
        lin = oklch_to_linear(l, chroma, h_deg);
    }
    let [r, g, b] = lin.map(|v| (linear_to_srgb(v.clamp(0.0, 1.0)) * 255.0).round() as u8);
    Color32::from_rgb(r, g, b)
}

fn relative_luminance(c: Color32) -> f32 {
    0.2126 * srgb_to_linear(f32::from(c.r()) / 255.0)
        + 0.7152 * srgb_to_linear(f32::from(c.g()) / 255.0)
        + 0.0722 * srgb_to_linear(f32::from(c.b()) / 255.0)
}

fn contrast_ratio(a: Color32, b: Color32) -> f32 {
    let (la, lb) = (relative_luminance(a), relative_luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// Light Mode page base: bright, clean `#FAFAFC` regardless of how dark the cover is.
pub const LIGHT_BASE: Color32 = Color32::from_rgb(250, 250, 252);

/// Whisper of cover colour for Light Mode: `L = 0.972` (in `0.96..=0.985`), `C` in `0.012..=0.025`.
pub fn light_tint(avg_c: f32, h: f32) -> Color32 {
    oklch_to_color(0.972, (avg_c * 0.2).clamp(0.012, 0.025), h)
}

/// Light Mode tint for a cover accent, or `LIGHT_BASE` when the cover has none.
pub fn light_tint_for_accent(accent: Option<Color32>) -> Color32 {
    accent.map_or(LIGHT_BASE, |a| {
        let (_, c, h) = rgb_to_oklch(a.r(), a.g(), a.b());
        light_tint(c, h)
    })
}

/// Builds the clamped palette outputs from a chosen hue and its average lightness / chroma.
fn palette_from(h: f32, avg_l: f32, avg_c: f32, qualified: bool) -> CoverPalette {
    let accent_c = if qualified { avg_c.clamp(0.08, 0.22) } else { NEUTRAL_CHROMA };
    let clean_accent = oklch_to_color(avg_l.clamp(0.65, 0.85), accent_c, h);
    let mut l = avg_l.clamp(0.40, 0.60);
    let mut light_accent = oklch_to_color(l, accent_c, h);
    while contrast_ratio(light_accent, BG_LIGHT) < 3.0 && l > 0.05 {
        l -= 0.02;
        light_accent = oklch_to_color(l, accent_c, h);
    }
    CoverPalette {
        dark_surface_tint: oklch_to_color(
            (avg_l * 0.3).clamp(0.15, 0.20),
            (avg_c * 0.5).clamp(0.04, 0.08),
            h,
        ),
        light_surface_tint: light_tint(avg_c, h),
        clean_accent,
        light_accent,
    }
}

/// OKLCH hue-sector palette extraction tuned for SoundCloud selfies / tungsten photos:
/// ignores near-black/white/gray, penalises muddy beige/skin hues (`35..75` deg, low chroma),
/// and falls back to cool slate when no sector holds `VIVID_SHARE` of the sampled pixels.
/// Returns `None` when the image has no opaque pixels.
pub fn extract_cover_palette(image: &ColorImage) -> Option<CoverPalette> {
    let [w, h] = image.size;
    if w == 0 || h == 0 || image.pixels.is_empty() {
        return None;
    }
    let mut score = [0.0_f32; SECTORS];
    let mut count = [0u32; SECTORS];
    let (mut sum_l, mut sum_a, mut sum_b) = ([0.0_f32; SECTORS], [0.0_f32; SECTORS], [0.0_f32; SECTORS]);
    let mut valid = 0u32;
    let (step_x, step_y) = (w.min(PALETTE_SAMPLE_SIZE), h.min(PALETTE_SAMPLE_SIZE));
    for sy in 0..step_y {
        let y = sy * h / step_y;
        for sx in 0..step_x {
            let px = image.pixels[y * w + sx * w / step_x];
            if px.a() < 128 {
                continue;
            }
            valid += 1;
            let (l, c, hue) = rgb_to_oklch(px.r(), px.g(), px.b());
            if !(0.12..=0.92).contains(&l) || c < 0.03 {
                continue;
            }
            let muddy = (35.0..75.0).contains(&hue) && c < 0.12;
            let s = c * (1.0 - (l - 0.65).abs() * 1.2).clamp(0.1, 1.0) * if muddy { 0.25 } else { 1.0 };
            let i = ((hue / 30.0) as usize).min(SECTORS - 1);
            score[i] += s;
            count[i] += 1;
            sum_l[i] += l * s;
            let (sin, cos) = hue.to_radians().sin_cos();
            sum_a[i] += c * cos * s;
            sum_b[i] += c * sin * s;
        }
    }
    if valid == 0 {
        return None;
    }
    let best = (0..SECTORS)
        .filter(|&i| count[i] as f32 / valid as f32 >= VIVID_SHARE && score[i] > 1e-6)
        .max_by(|&a, &b| score[a].total_cmp(&score[b]));
    Some(match best {
        Some(i) => {
            let (a, b) = (sum_a[i] / score[i], sum_b[i] / score[i]);
            palette_from(b.atan2(a).to_degrees().rem_euclid(360.0), sum_l[i] / score[i], a.hypot(b), true)
        }
        None => palette_from(NEUTRAL_HUE, 0.65, NEUTRAL_CHROMA, false),
    })
}

/// Clean dark-mode accent for a cover (`YTM_IDLE_ACCENT`-style red when the image is empty).
pub fn extract_vivid_accent(image: &ColorImage) -> Color32 {
    extract_cover_palette(image).map_or(Color32::from_rgb(0xFF, 0x30, 0x48), |p| p.clean_accent)
}

async fn fetch_or_load_cached(
    http: &reqwest::Client,
    url: &str,
    disk_dir: Option<&Path>,
    local_cover: Option<PathBuf>,
) -> Option<ColorImage> {
    if let Some(path) = local_cover {
        if let Some(decoded) =
            tokio::task::spawn_blocking(move || read_and_decode_local_cover(&path))
                .await
                .ok()
                .flatten()
        {
            return Some(decoded);
        }
    }
    if !is_http_url(url) {
        return None;
    }

    let candidates = artwork_fetch_candidates(url);
    let cache_key = candidates.first().map(String::as_str).unwrap_or(url);
    if let Some(dir) = disk_dir {
        let file = disk_cache_path(dir, cache_key);
        if let Some(decoded) = tokio::task::spawn_blocking(move || read_and_decode_disk(&file))
            .await
            .ok()
            .flatten()
        {
            return Some(decoded);
        }
    }

    let cache_file = disk_dir.map(|dir| disk_cache_path(dir, cache_key));
    fetch_from_candidates(http, &candidates, cache_file).await
}

async fn fetch_from_candidates(
    http: &reqwest::Client,
    candidates: &[String],
    cache_file: Option<PathBuf>,
) -> Option<ColorImage> {
    for candidate in candidates {
        if let Some(decoded) = fetch_and_decode(http, candidate, cache_file.clone()).await {
            return Some(decoded);
        }
    }
    None
}

fn read_and_decode_local_cover(file: &Path) -> Option<ColorImage> {
    let meta = std::fs::metadata(file).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_IMAGE_BYTES as u64 {
        return None;
    }
    let bytes = std::fs::read(file).ok()?;
    decode_square(&bytes)
}

fn read_and_decode_disk(file: &Path) -> Option<ColorImage> {
    let bytes = std::fs::read(file).ok()?;
    let decoded = decode_square(&bytes);
    drop(bytes);
    if decoded.is_some() {
        let _ = std::fs::File::options()
            .write(true)
            .open(file)
            .and_then(|f| f.set_modified(SystemTime::now()));
    } else {
        let _ = std::fs::remove_file(file);
    }
    decoded
}

async fn fetch_and_decode(
    http: &reqwest::Client,
    url: &str,
    cache_file: Option<PathBuf>,
) -> Option<ColorImage> {
    let resp = http
        .get(url)
        .timeout(Duration::from_secs(10))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    if let Some(len) = resp.content_length() {
        if len > MAX_IMAGE_BYTES as u64 {
            return None;
        }
    }
    let bytes = resp.bytes().await.ok()?;
    if bytes.is_empty() || bytes.len() > MAX_IMAGE_BYTES {
        return None;
    }

    tokio::task::spawn_blocking(move || {
        let decoded = decode_square(&bytes);
        if decoded.is_some() && bytes.len() <= DISK_MAX_FILE {
            if let Some(file) = cache_file {
                let pid = std::process::id();
                let id = DISK_TEMP_ID.fetch_add(1, Ordering::Relaxed);
                let tmp = file.with_extension(format!("{pid}.{id}.tmp"));
                if std::fs::write(&tmp, &bytes)
                    .and_then(|()| std::fs::rename(&tmp, &file))
                    .is_err()
                {
                    let _ = std::fs::remove_file(&tmp);
                }
            }
        }
        drop(bytes);
        decoded
    })
    .await
    .ok()
    .flatten()
}

fn decode_square(bytes: &[u8]) -> Option<ColorImage> {
    let img =
        bong::downloads::decode_image_bytes(bytes, bong::downloads::COVER_DECODE_BYTES).ok()?;
    let rgba = if img.width() == ARTWORK_DIM && img.height() == ARTWORK_DIM {
        img.into_rgba8()
    } else {
        img.resize_to_fill(
            ARTWORK_DIM,
            ARTWORK_DIM,
            image::imageops::FilterType::CatmullRom,
        )
        .to_rgba8()
    };
    Some(ColorImage::from_rgba_unmultiplied(
        [ARTWORK_DIM as usize, ARTWORK_DIM as usize],
        rgba.as_raw(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preferred_artwork_url_rewrites_small_sndcdn_variants_and_preserves_t500_and_external() {
        assert_eq!(
            preferred_artwork_url("https://i1.sndcdn.com/artworks-000123-abc-large.jpg"),
            "https://i1.sndcdn.com/artworks-000123-abc-t300x300.jpg"
        );
        assert_eq!(
            preferred_artwork_url("https://i1.sndcdn.com/artworks-000123-abc-t50x50.jpg"),
            "https://i1.sndcdn.com/artworks-000123-abc-t300x300.jpg"
        );
        assert_eq!(
            preferred_artwork_url("https://i1.sndcdn.com/artworks-000123-abc-badge.jpg"),
            "https://i1.sndcdn.com/artworks-000123-abc-t300x300.jpg"
        );
        assert_eq!(
            preferred_artwork_url("https://i1.sndcdn.com/artworks-000123-abc-small.png"),
            "https://i1.sndcdn.com/artworks-000123-abc-t300x300.png"
        );
        assert_eq!(
            preferred_artwork_url("https://i1.sndcdn.com/artworks-000123-abc-t120x120.jpg?t=9"),
            "https://i1.sndcdn.com/artworks-000123-abc-t300x300.jpg?t=9"
        );
        assert_eq!(
            preferred_artwork_url("https://i1.sndcdn.com/artworks-000123-abc-t500x500.jpg"),
            "https://i1.sndcdn.com/artworks-000123-abc-t500x500.jpg"
        );
        assert_eq!(
            preferred_artwork_url("https://a1.sndcdn.com/images/default_avatar_large.png"),
            "https://a1.sndcdn.com/images/default_avatar_large.png"
        );
        assert_eq!(
            preferred_artwork_url("https://example.com/artworks-000123-abc-large.jpg"),
            "https://example.com/artworks-000123-abc-large.jpg"
        );
    }

    #[test]
    fn artwork_fetch_candidates_include_original_or_large_fallback_on_404() {
        assert_eq!(
            artwork_fetch_candidates("https://i1.sndcdn.com/artworks-1-large.jpg"),
            vec![
                "https://i1.sndcdn.com/artworks-1-t300x300.jpg".to_string(),
                "https://i1.sndcdn.com/artworks-1-large.jpg".to_string(),
            ]
        );
        assert_eq!(
            artwork_fetch_candidates("https://i1.sndcdn.com/artworks-1-t300x300.jpg"),
            vec![
                "https://i1.sndcdn.com/artworks-1-t300x300.jpg".to_string(),
                "https://i1.sndcdn.com/artworks-1-large.jpg".to_string(),
            ]
        );
        assert_eq!(
            artwork_fetch_candidates("https://i1.sndcdn.com/artworks-1-t500x500.jpg"),
            vec!["https://i1.sndcdn.com/artworks-1-t500x500.jpg".to_string()]
        );
        assert_eq!(
            artwork_fetch_candidates("https://example.com/art-large.jpg"),
            vec!["https://example.com/art-large.jpg".to_string()]
        );
    }

    #[test]
    fn decode_square_keeps_crisp_card_resolution_and_disk_key_is_versioned() {
        assert_eq!(ARTWORK_DIM, 160);
        assert_eq!(TEXTURE_BUDGET, 14 * 1024 * 1024);
        assert_eq!(TEXTURE_EVICT_TARGET, 10 * 1024 * 1024);
        assert_eq!(SMALL_UNUSED, Duration::from_secs(60));
        assert_eq!(DISK_BUDGET, 64 * 1024 * 1024);

        let img_500 = image::DynamicImage::ImageRgba8(image::ImageBuffer::from_pixel(
            500,
            500,
            image::Rgba([24, 180, 220, 255]),
        ));
        let mut png_bytes = Vec::new();
        img_500
            .write_to(&mut std::io::Cursor::new(&mut png_bytes), image::ImageFormat::Png)
            .expect("encode 500x500 png");
        let decoded = decode_square(&png_bytes).expect("decode 500x500 png");
        assert_eq!(decoded.size, [160, 160]);

        let url = "https://i1.sndcdn.com/artworks-000123-abc-t300x300.jpg";
        let fnv = |prefix: &[u8]| {
            let mut h: u64 = 0xcbf2_9ce4_8422_2325;
            for &b in prefix.iter().chain(url.as_bytes()) {
                h ^= u64::from(b);
                h = h.wrapping_mul(0x0100_0000_01b3);
            }
            Path::new("thumbs").join(format!("{h:016x}"))
        };
        let current = disk_cache_path(Path::new("thumbs"), url);
        assert_ne!(current, fnv(b""));
        assert_ne!(current, fnv(b"t300v2:"));
        assert_ne!(current, fnv(b"t240v3:"));
        assert_eq!(current, fnv(b"t160v4:"));
    }

    #[test]
    fn fetch_from_candidates_falls_back_when_primary_returns_404() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");

        rt.block_on(async {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind");
            let addr = listener.local_addr().expect("local addr");

            let img = image::DynamicImage::ImageRgba8(image::ImageBuffer::from_pixel(
                100,
                100,
                image::Rgba([255, 85, 0, 255]),
            ));
            let mut png_bytes = Vec::new();
            img.write_to(&mut std::io::Cursor::new(&mut png_bytes), image::ImageFormat::Png)
                .expect("encode fallback png");

            let srv = tokio::spawn(async move {
                for _ in 0..2 {
                    let Ok((mut sock, _)) = listener.accept().await else {
                        break;
                    };
                    let png = png_bytes.clone();
                    tokio::spawn(async move {
                        let mut buf = [0u8; 1024];
                        let n = sock.read(&mut buf).await.unwrap_or(0);
                        let req = String::from_utf8_lossy(&buf[..n]);
                        let first_line = req.lines().next().unwrap_or_default();
                        if first_line.contains("-t300x300.png") {
                            let resp = "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n";
                            let _ = sock.write_all(resp.as_bytes()).await;
                        } else {
                            let hdr = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\n\r\n",
                                png.len()
                            );
                            let _ = sock.write_all(hdr.as_bytes()).await;
                            let _ = sock.write_all(&png).await;
                        }
                    });
                }
            });

            let dir = std::env::temp_dir().join(format!(
                "bong-artwork-404-fallback-{}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("mkdir");
            let cache_file = disk_cache_path(&dir, "test-404-fallback");

            let candidates = vec![
                format!("http://{addr}/artworks-1-t300x300.png"),
                format!("http://{addr}/artworks-1-large.png"),
            ];
            let http = reqwest::Client::new();
            let decoded = fetch_from_candidates(&http, &candidates, Some(cache_file.clone()))
                .await
                .expect("fallback URL must succeed when -t300x300 returns 404");
            assert_eq!(decoded.size, [ARTWORK_DIM as usize, ARTWORK_DIM as usize]);
            assert!(cache_file.exists(), "fallback image must be written to disk cache");

            srv.abort();
            let _ = std::fs::remove_dir_all(&dir);
        });
    }

    #[test]
    fn artwork_cache_enforces_lru_eviction_bound() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let http = reqwest::Client::new();
        let ctx = egui::Context::default();
        let mut cache = ArtworkCache::with_capacity(http, rt.handle().clone(), 3);

        let img = ColorImage::new([4, 4], egui::Color32::GRAY);
        cache.insert_image(&ctx, "https://example.com/1.jpg".into(), img.clone());
        cache.insert_image(&ctx, "https://example.com/2.jpg".into(), img.clone());
        cache.insert_image(&ctx, "https://example.com/3.jpg".into(), img.clone());
        assert_eq!(cache.len(), 3);

        assert!(cache.get_or_request(&ctx, "https://example.com/1.jpg").is_some());

        cache.insert_image(&ctx, "https://example.com/4.jpg".into(), img);
        assert_eq!(cache.len(), 3);
        assert!(cache.contains("https://example.com/1.jpg"));
        assert!(!cache.contains("https://example.com/2.jpg"));
        assert!(cache.contains("https://example.com/3.jpg"));
        assert!(cache.contains("https://example.com/4.jpg"));
    }

    #[test]
    fn default_avatar_urls_are_detected() {
        assert!(is_default_avatar_url(
            "https://a1.sndcdn.com/images/default_avatar_large.png"
        ));
        assert!(!is_default_avatar_url(
            "https://i1.sndcdn.com/avatars-000123-abc-large.jpg"
        ));
    }

    #[test]
    fn extract_image_accent_never_falls_back_to_brown() {
        let empty = ColorImage::new([4, 4], Color32::TRANSPARENT);
        assert_eq!(
            extract_vivid_accent(&empty),
            Color32::from_rgb(0xFF, 0x30, 0x48)
        );
    }

    #[test]
    fn hue_bucketed_palette_keeps_greyscale_neutral_rejects_dark_noise_and_picks_vivid() {
        let grey = ColorImage::new([64, 64], Color32::from_rgb(130, 130, 130));
        // Grayscale / dark noise fall back to low-chroma cool slate, never a saturated or muddy hue.
        let slate = |c: Color32| rgb_to_oklch(c.r(), c.g(), c.b()).1 < 0.05;
        assert!(slate(extract_vivid_accent(&grey)));

        // 90% dark JPEG compression noise + 10% neutral grey must stay neutral, not muddy purple/brown.
        let mut dark_noise = ColorImage::new([64, 64], Color32::from_rgb(14, 6, 18));
        for px in dark_noise.pixels.iter_mut().take(400) {
            *px = Color32::from_rgb(42, 42, 42);
        }
        assert!(slate(extract_vivid_accent(&dark_noise)));

        // 70% dark backdrop + 30% vivid cyan must select vivid cyan accent.
        let mut vivid = ColorImage::new([64, 64], Color32::from_rgb(16, 14, 20));
        for px in vivid.pixels.iter_mut().take(64 * 20) {
            *px = Color32::from_rgb(24, 212, 238);
        }
        let v_acc = extract_vivid_accent(&vivid);
        assert!(is_vivid_color(v_acc), "expected vivid accent, got {v_acc:?}");
        assert!(v_acc.b() > 160 && v_acc.g() > 140 && v_acc.r() < 90);
    }

    #[test]
    fn oklch_roundtrips_and_picks_clean_hue_over_muddy_skin() {
        for rgb in [[200u8, 40, 60], [30, 90, 220], [20, 200, 120]] {
            let (l, c, h) = rgb_to_oklch(rgb[0], rgb[1], rgb[2]);
            let back = oklch_to_color(l, c, h);
            for (a, b) in [(back.r(), rgb[0]), (back.g(), rgb[1]), (back.b(), rgb[2])] {
                assert!(a.abs_diff(b) <= 2, "{rgb:?} -> {back:?}");
            }
        }
        // 60% beige skin tone + 12% cool indigo: indigo must win.
        let mut img = ColorImage::new([64, 64], Color32::from_rgb(196, 160, 130));
        for px in img.pixels.iter_mut().take(64 * 8) {
            *px = Color32::from_rgb(70, 60, 220);
        }
        let (_, _, h) = rgb_to_oklch(70, 60, 220);
        let acc = extract_vivid_accent(&img);
        let (_, _, ah) = rgb_to_oklch(acc.r(), acc.g(), acc.b());
        assert!((ah - h).abs() < 15.0, "accent hue {ah} should track indigo {h}");
        // Pure grayscale -> neutral cool slate palette.
        let p = extract_cover_palette(&ColorImage::new([64, 64], Color32::from_rgb(120, 120, 120))).unwrap();
        let (_, c, h) = rgb_to_oklch(p.clean_accent.r(), p.clean_accent.g(), p.clean_accent.b());
        assert!(c < 0.05 && (h - NEUTRAL_HUE).abs() < 25.0, "c={c} h={h}");
    }

    #[test]
    fn palette_tints_respect_lightness_chroma_clamps_and_contrast() {
        let mut img = ColorImage::new([64, 64], Color32::from_rgb(20, 200, 240));
        img.pixels[0] = Color32::from_rgb(250, 30, 30);
        let p = extract_cover_palette(&img).unwrap();
        let (l, c, _) = rgb_to_oklch(p.dark_surface_tint.r(), p.dark_surface_tint.g(), p.dark_surface_tint.b());
        assert!((0.14..=0.21).contains(&l) && (0.035..=0.085).contains(&c), "dark l={l} c={c}");
        let (l, c, _) = rgb_to_oklch(p.light_surface_tint.r(), p.light_surface_tint.g(), p.light_surface_tint.b());
        assert!((0.96..=0.985).contains(&l) && (0.01..=0.027).contains(&c), "light l={l} c={c}");
        for dark in [Color32::BLACK, Color32::from_rgb(40, 30, 25)] {
            let t = light_tint_for_accent(Some(dark));
            let (l, _, _) = rgb_to_oklch(t.r(), t.g(), t.b());
            assert!(l >= 0.96, "tint stays bright for dark cover accent: {l}");
        }
        assert_eq!(light_tint_for_accent(None), LIGHT_BASE);
        assert_eq!(LIGHT_BASE, Color32::from_rgb(250, 250, 252));
        let (l, _, _) = rgb_to_oklch(p.clean_accent.r(), p.clean_accent.g(), p.clean_accent.b());
        assert!(l >= 0.64, "accent l={l}");
        assert!(contrast_ratio(p.light_accent, BG_LIGHT) >= 3.0);
        assert_eq!(BG_LIGHT, Color32::from_rgb(0xf6, 0xf4, 0xf8));
        assert!(extract_cover_palette(&ColorImage::new([4, 4], Color32::TRANSPARENT)).is_none());
    }

    #[test]
    fn texture_budget_evicts_lru_down_to_target_and_accounts_mip1_overhead() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let ctx = egui::Context::default();
        let mut cache = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let now = Instant::now();

        // Verify `insert_image` accounts mip1 overhead (`byte_size * 5 / 4`).
        let art_160 = ColorImage::new([160, 160], Color32::from_rgb(40, 120, 200));
        cache.insert_image(&ctx, "https://example.com/mip-check.jpg".into(), art_160);
        assert_eq!(cache.total_bytes(), 160 * 160 * 4 * 5 / 4);
        cache.evict_non_pinned();
        assert_eq!(cache.total_bytes(), 0);

        let pinned_active = "https://example.com/active.jpg";
        let pinned_bg = "https://example.com/backdrop.jpg";
        cache.set_pinned(&ctx, Some(pinned_active), Some(pinned_bg));

        let pinned_chunk = 3 * 1024 * 1024;
        let unpinned_chunk = 4 * 1024 * 1024;
        // 3 + 3 + 4 + 4 = 14 MiB exact TEXTURE_BUDGET
        cache.insert_with_bytes_at(&ctx, pinned_active.into(), pinned_chunk, now);
        cache.insert_with_bytes_at(&ctx, pinned_bg.into(), pinned_chunk, now);
        cache.insert_with_bytes_at(&ctx, "https://example.com/old-1.jpg".into(), unpinned_chunk, now);
        cache.insert_with_bytes_at(&ctx, "https://example.com/old-2.jpg".into(), unpinned_chunk, now);
        assert_eq!(cache.total_bytes(), TEXTURE_BUDGET);

        // Exceeds 14 MiB -> evicts oldest unpinned entries down to <= 10 MiB (3+3+4 = 10 MiB), keeping pins & new.
        cache.insert_with_bytes_at(&ctx, "https://example.com/new.jpg".into(), unpinned_chunk, now);
        assert_eq!(cache.total_bytes(), TEXTURE_EVICT_TARGET);
        assert!(cache.contains(pinned_active));
        assert!(cache.contains(pinned_bg));
        assert!(!cache.contains("https://example.com/old-1.jpg"));
        assert!(!cache.contains("https://example.com/old-2.jpg"));
        assert!(cache.contains("https://example.com/new.jpg"));
    }

    #[test]
    fn get_cached_peek_does_not_refresh_drawn_timestamp_or_prevent_ttl_sweep() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let ctx = egui::Context::default();
        let mut cache = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let now = Instant::now();
        let old_drawn = now - SMALL_UNUSED - Duration::from_secs(2);
        let url = "https://example.com/offscreen-peek.jpg";

        cache.insert_with_bytes_at(&ctx, url.into(), 128 * 1024, old_drawn);
        assert!(cache.get_cached_peek(url).is_some());
        assert_eq!(
            cache.entry_drawn_at(url),
            Some(old_drawn),
            "get_cached_peek must not refresh entry.drawn"
        );

        // Because `drawn` stayed untouched, the TTL sweep evicts the off-screen entry.
        cache.sweep_now(now);
        assert!(!cache.contains(url));
    }

    #[test]
    fn evict_non_pinned_bumps_generation_drains_channel_and_ignores_stale_results() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let ctx = egui::Context::default();
        let mut cache = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let gen0 = cache.fetch_gen();

        // Queue a decoded payload before evict_non_pinned; it must be drained immediately.
        cache
            .tx
            .send(ArtworkLoadResult::Full {
                gen_id: gen0,
                url: "https://example.com/stranded.jpg".into(),
                image: Some(ColorImage::new([16, 16], Color32::GRAY)),
            })
            .expect("send stranded");
        cache.in_flight.insert("https://example.com/stranded.jpg".into());

        cache.evict_non_pinned();
        assert_eq!(cache.fetch_gen(), gen0 + 1);
        assert_eq!(cache.in_flight_len(), 0);
        assert!(cache.rx.try_recv().is_err(), "evict_non_pinned must drain rx");

        // A stale in-flight worker finishing after evict_non_pinned must be ignored by poll().
        cache
            .tx
            .send(ArtworkLoadResult::Full {
                gen_id: gen0,
                url: "https://example.com/stale-inflight.jpg".into(),
                image: Some(ColorImage::new([16, 16], Color32::GRAY)),
            })
            .expect("send stale");
        cache.poll(&ctx);
        assert!(!cache.contains("https://example.com/stale-inflight.jpg"));

        // A fresh-generation result IS accepted.
        cache
            .tx
            .send(ArtworkLoadResult::Full {
                gen_id: gen0 + 1,
                url: "https://example.com/fresh.jpg".into(),
                image: Some(ColorImage::new([16, 16], Color32::GRAY)),
            })
            .expect("send fresh");
        cache.poll(&ctx);
        assert!(cache.contains("https://example.com/fresh.jpg"));
    }

    #[test]
    fn periodic_sweep_evicts_big_30s_and_small_4m_ttl_but_preserves_pinned() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let ctx = egui::Context::default();
        let mut cache = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let now = Instant::now();

        let pinned_big = "https://example.com/pinned-big.jpg";
        cache.set_pinned(&ctx, Some(pinned_big), None);

        let stale_big_at = now - BIG_UNUSED - Duration::from_secs(1);
        let fresh_big_at = now - BIG_UNUSED + Duration::from_secs(5);
        let stale_small_at = now - SMALL_UNUSED - Duration::from_secs(1);
        let mid_small_at = now - BIG_UNUSED - Duration::from_secs(10);

        cache.insert_with_bytes_at(&ctx, pinned_big.into(), BIG_TEXTURE_BYTES, stale_big_at);
        cache.insert_with_bytes_at(&ctx, "https://example.com/stale-big.jpg".into(), BIG_TEXTURE_BYTES, stale_big_at);
        cache.insert_with_bytes_at(&ctx, "https://example.com/fresh-big.jpg".into(), BIG_TEXTURE_BYTES, fresh_big_at);
        cache.insert_with_bytes_at(&ctx, "https://example.com/stale-small.jpg".into(), 64 * 1024, stale_small_at);
        cache.insert_with_bytes_at(&ctx, "https://example.com/mid-small.jpg".into(), 64 * 1024, mid_small_at);

        cache.sweep_now(now);

        assert!(cache.contains(pinned_big), "pinned cover must never be evicted");
        assert!(!cache.contains("https://example.com/stale-big.jpg"), ">= 1 MiB stale after 30s");
        assert!(cache.contains("https://example.com/fresh-big.jpg"), ">= 1 MiB fresh under 30s");
        assert!(!cache.contains("https://example.com/stale-small.jpg"), "small cover stale after 4m");
        assert!(cache.contains("https://example.com/mid-small.jpg"), "small cover kept under 4m");
        assert_eq!(cache.total_bytes(), 2 * BIG_TEXTURE_BYTES + 64 * 1024);
    }

    #[test]
    fn disk_cache_trims_oldest_files_first_under_budget() {
        let dir = std::env::temp_dir().join(format!(
            "bong-thumbs-trim-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp thumbs dir");

        let now = SystemTime::now();
        let oldest = dir.join("oldest");
        let middle = dir.join("middle");
        let newest = dir.join("newest");
        for (path, age_secs) in [(&oldest, 300u64), (&middle, 100u64), (&newest, 10u64)] {
            std::fs::write(path, vec![0xABu8; 1024]).expect("write cache file");
            let t = now - Duration::from_secs(age_secs);
            std::fs::File::options()
                .write(true)
                .open(path)
                .expect("open cache file")
                .set_modified(t)
                .expect("set mtime");
        }

        trim_disk_cache(&dir, 2048);
        assert!(!oldest.exists(), "oldest file should be trimmed first");
        assert!(middle.exists());
        assert!(newest.exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn evict_non_pinned_keeps_active_and_backdrop_and_enqueues_egui_frees() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let ctx = egui::Context::default();
        let mut cache = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());
        let now = Instant::now();

        let pinned_active = "https://example.com/active.jpg";
        let pinned_bg = "https://example.com/backdrop.jpg";
        let unpinned_a = "https://example.com/list-a.jpg";
        let unpinned_b = "https://example.com/list-b.jpg";
        cache.set_pinned(&ctx, Some(pinned_active), Some(pinned_bg));

        let chunk = 64 * 1024;
        cache.insert_with_bytes_at(&ctx, pinned_active.into(), chunk, now);
        cache.insert_with_bytes_at(&ctx, pinned_bg.into(), chunk, now);
        cache.insert_with_bytes_at(&ctx, unpinned_a.into(), chunk, now);
        cache.insert_with_bytes_at(&ctx, unpinned_b.into(), chunk, now);
        // Drain initial creation deltas so we only observe frees from `evict_non_pinned`.
        let _ = ctx.tex_manager().write().take_delta();

        cache.evict_non_pinned();

        assert!(cache.contains(pinned_active));
        assert!(cache.contains(pinned_bg));
        assert!(!cache.contains(unpinned_a));
        assert!(!cache.contains(unpinned_b));
        assert_eq!(cache.len(), 2);
        assert_eq!(cache.total_bytes(), 2 * chunk);

        let delta = ctx.tex_manager().write().take_delta();
        assert_eq!(
            delta.free.len(),
            2,
            "evicted unpinned covers must enqueue egui texture frees for D3D11 release"
        );
    }

    #[test]
    fn offline_local_cover_resolves_from_disk_before_http() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio rt");
        let _guard = rt.enter();
        let ctx = egui::Context::default();
        let mut cache = ArtworkCache::new(reqwest::Client::new(), rt.handle().clone());

        let dir = std::env::temp_dir().join(format!(
            "bong_offline_cover_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let cover_path = dir.join("12345.jpg");

        // Write a valid 4x4 PNG/JPEG image to disk.
        let mut img_buf = image::RgbImage::new(4, 4);
        for p in img_buf.pixels_mut() {
            *p = image::Rgb([240, 80, 40]);
        }
        img_buf
            .save_with_format(&cover_path, image::ImageFormat::Jpeg)
            .unwrap();

        // Point to an unreachable/non-existent host URL, registered to the local cover file.
        let remote_url = "https://127.0.0.1:1/unreachable-artworks-12345-large.jpg";
        cache.register_local_cover(Some(remote_url), &cover_path);
        assert!(cache.get_or_request(&ctx, remote_url).is_none());

        rt.block_on(async {
            for _ in 0..40 {
                cache.poll(&ctx);
                if cache.contains(remote_url) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        });
        assert!(
            cache.contains(remote_url),
            "registered local cover must load purely from disk without HTTP"
        );

        let file_url = format!("file://{}", cover_path.display());
        assert!(cache.get_or_request(&ctx, &file_url).is_none());
        rt.block_on(async {
            for _ in 0..40 {
                cache.poll(&ctx);
                if cache.contains(&file_url) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        });
        assert!(
            cache.contains(&file_url),
            "file:// cover URL must decode from local disk"
        );

        // Unregistered arbitrary file:// URLs (including UNC paths) must be rejected.
        let unregistered = format!("file://{}", dir.join("unregistered.jpg").display());
        assert!(cache.get_or_request(&ctx, &unregistered).is_none());
        assert_eq!(
            cache.in_flight_len(),
            0,
            "unregistered file:// path must never be fetched"
        );
        assert!(cache.get_or_request(&ctx, "file://\\\\attacker.invalid\\share\\leak.jpg").is_none());
        assert_eq!(
            cache.in_flight_len(),
            0,
            "unregistered UNC file:// path must never be fetched"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
