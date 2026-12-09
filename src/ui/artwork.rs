use std::collections::{HashMap, HashSet};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use egui::{Color32, ColorImage, TextureHandle, TextureOptions};
use tokio::sync::Semaphore;

pub const MAX_ARTWORK_TEXTURES: usize = 120;
pub const ARTWORK_DIM: u32 = 128;
pub const BACKDROP_DIM: usize = 32;
pub const PALETTE_SAMPLE_SIZE: usize = 64;
pub const VIVID_SCORE: f32 = 0.05;
pub const BACKDROP_TINT: f32 = 0.45;
pub const BACKDROP_TINT_LUMA: f32 = 110.0;
const MAX_CONCURRENT_FETCHES: usize = 4;
const MAX_IMAGE_BYTES: usize = 8 * 1024 * 1024;
const MAX_FAILED_CACHE: usize = 256;

/// Rewrites SoundCloud `-large.jpg` artwork URLs to `-t200x200.jpg` for smaller downloads.
pub fn preferred_artwork_url(url: &str) -> String {
    url.replace("-large.jpg", "-t200x200.jpg")
}

/// Detects SoundCloud default placeholder avatar URLs so we can paint a clean tonal silhouette.
pub fn is_default_avatar_url(url: &str) -> bool {
    url.contains("default_avatar")
}

/// Box-averages any cover image down to `32x32` (nearest-cell fallback for tiny inputs).
pub fn downscale_32(src: &ColorImage) -> ColorImage {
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
    /// `32x32` box downscale (4 KB) feeding blurred page/Now Playing backdrops.
    small: ColorImage,
    last_used: u64,
}

struct ArtworkLoadResult {
    url: String,
    image: Option<ColorImage>,
}

/// Pure `128x128` RGBA8 LRU texture cache with deduplicated async HTTP fetching.
pub struct ArtworkCache {
    entries: HashMap<String, CachedArtwork>,
    max_entries: usize,
    access_clock: u64,
    in_flight: HashSet<String>,
    failed: HashSet<String>,
    semaphore: Arc<Semaphore>,
    http: reqwest::Client,
    rt: tokio::runtime::Handle,
    tx: mpsc::Sender<ArtworkLoadResult>,
    rx: mpsc::Receiver<ArtworkLoadResult>,
}

impl ArtworkCache {
    pub fn new(http: reqwest::Client, rt: tokio::runtime::Handle) -> Self {
        Self::create(http, rt, MAX_ARTWORK_TEXTURES)
    }

    #[cfg(test)]
    pub fn with_capacity(
        http: reqwest::Client,
        rt: tokio::runtime::Handle,
        max_entries: usize,
    ) -> Self {
        Self::create(http, rt, max_entries)
    }

    fn create(http: reqwest::Client, rt: tokio::runtime::Handle, max_entries: usize) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            entries: HashMap::new(),
            max_entries: max_entries.max(1),
            access_clock: 0,
            in_flight: HashSet::new(),
            failed: HashSet::new(),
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

    /// Returns the pre-computed ambient accent color for a cached artwork URL (O(1) lookup).
    pub fn accent_color(&self, url: &str) -> Option<Color32> {
        self.entries.get(url.trim()).map(|entry| entry.accent)
    }

    /// Returns the cached `32x32` box-averaged image for `url` if already decoded.
    pub fn small_image(&self, url: &str) -> Option<&ColorImage> {
        self.entries.get(url.trim()).map(|entry| &entry.small)
    }

    /// Uploads any finished background-decoded thumbnails into `egui` textures.
    pub fn poll(&mut self, ctx: &egui::Context) {
        while let Ok(res) = self.rx.try_recv() {
            self.in_flight.remove(&res.url);
            match res.image {
                Some(image) => {
                    self.insert_image(ctx, res.url, image);
                }
                None => {
                    if self.failed.len() >= MAX_FAILED_CACHE {
                        self.failed.clear();
                    }
                    self.failed.insert(res.url);
                }
            }
        }
    }

    pub fn insert_image(&mut self, ctx: &egui::Context, url: String, image: ColorImage) {
        self.access_clock = self.access_clock.wrapping_add(1);
        let clock = self.access_clock;
        let accent = extract_vivid_accent(&image);
        let small = downscale_32(&image);
        let tex_name = format!("art:{url}");
        let texture = ctx.load_texture(tex_name, image, TextureOptions::LINEAR);
        self.entries.insert(
            url,
            CachedArtwork {
                texture,
                accent,
                small,
                last_used: clock,
            },
        );
        self.evict_if_needed();
    }

    fn evict_if_needed(&mut self) {
        while self.entries.len() > self.max_entries {
            let lru_key = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(k, _)| k.clone());
            let Some(key) = lru_key else {
                break;
            };
            self.entries.remove(&key);
        }
    }

    pub fn get_or_request(&mut self, ctx: &egui::Context, url: &str) -> Option<egui::TextureId> {
        if let Some(entry) = self.entries.get_mut(url) {
            self.access_clock = self.access_clock.wrapping_add(1);
            entry.last_used = self.access_clock;
            return Some(entry.texture.id());
        }

        let trimmed = url.trim();
        if (!trimmed.starts_with("https://") && !trimmed.starts_with("http://"))
            || self.in_flight.contains(trimmed)
            || self.failed.contains(trimmed)
        {
            return None;
        }

        let url_owned = trimmed.to_string();
        self.in_flight.insert(url_owned.clone());

        let sem = self.semaphore.clone();
        let http = self.http.clone();
        let tx = self.tx.clone();
        let repaint_ctx = ctx.clone();

        self.rt.spawn(async move {
            let _permit = match sem.acquire_owned().await {
                Ok(p) => p,
                Err(_) => return,
            };

            let preferred = preferred_artwork_url(&url_owned);
            let mut decoded = fetch_and_decode(&http, &preferred).await;
            if decoded.is_none() && preferred != url_owned {
                decoded = fetch_and_decode(&http, &url_owned).await;
            }

            let _ = tx.send(ArtworkLoadResult {
                url: url_owned,
                image: decoded,
            });
            repaint_ctx.request_repaint();
        });

        None
    }
}

pub fn is_vivid_color(c: Color32) -> bool {
    let max = c.r().max(c.g()).max(c.b());
    let min = c.r().min(c.g()).min(c.b());
    max.saturating_sub(min) >= 20
}

/// Hue-bucketed vividness palette extraction (`ytm-rs/src/art.rs` parity).
/// Rejects dark compression noise so dark/neutral covers never get muddy tinted accents.
pub fn extract_vivid_accent(image: &ColorImage) -> Color32 {
    let [w, h] = image.size;
    if w == 0 || h == 0 || image.pixels.is_empty() {
        return Color32::from_rgb(0xFF, 0x30, 0x48);
    }

    const BUCKETS: usize = 36;
    let mut score_sum = [0.0_f32; BUCKETS];
    let mut r_sum = [0.0_f32; BUCKETS];
    let mut g_sum = [0.0_f32; BUCKETS];
    let mut b_sum = [0.0_f32; BUCKETS];
    let mut luma_sum = 0.0_f32;
    let mut valid_count = 0u32;

    let step_x = w.min(PALETTE_SAMPLE_SIZE);
    let step_y = h.min(PALETTE_SAMPLE_SIZE);
    for sy in 0..step_y {
        let y = sy * h / step_y;
        for sx in 0..step_x {
            let x = sx * w / step_x;
            let px = image.pixels[y * w + x];
            if px.a() < 128 {
                continue;
            }
            let r = f32::from(px.r()) / 255.0;
            let g = f32::from(px.g()) / 255.0;
            let b = f32::from(px.b()) / 255.0;
            let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            luma_sum += luma;
            valid_count += 1;

            let max = r.max(g).max(b);
            let min = r.min(g).min(b);
            let delta = max - min;
            if delta < 0.08 || max < 0.14 || luma < 0.08 || (luma > 0.94 && delta < 0.15) {
                continue;
            }
            let sat = delta / max.max(1e-4);
            let luma_w = (1.0 - (luma - 0.50).abs() * 1.45).clamp(0.05, 1.0);
            let score = delta * sat * max * luma_w;
            if score < 0.02 {
                continue;
            }

            let hue_6 = if (max - r).abs() <= 1e-5 {
                ((g - b) / delta).rem_euclid(6.0)
            } else if (max - g).abs() <= 1e-5 {
                ((b - r) / delta) + 2.0
            } else {
                ((r - g) / delta) + 4.0
            };
            let bucket = ((hue_6 * (BUCKETS as f32 / 6.0)).floor() as usize) % BUCKETS;
            score_sum[bucket] += score;
            r_sum[bucket] += r * score;
            g_sum[bucket] += g * score;
            b_sum[bucket] += b * score;
        }
    }

    if valid_count == 0 {
        return Color32::from_rgb(0xFF, 0x30, 0x48);
    }

    let mut best_bucket = 0usize;
    let mut best_score = 0.0_f32;
    let norm = valid_count as f32;
    for i in 0..BUCKETS {
        let prev = (i + BUCKETS - 1) % BUCKETS;
        let next = (i + 1) % BUCKETS;
        let smoothed = (0.25 * score_sum[prev] + score_sum[i] + 0.25 * score_sum[next]) / norm;
        if smoothed > best_score {
            best_score = smoothed;
            best_bucket = i;
        }
    }

    if best_score >= VIVID_SCORE && score_sum[best_bucket] > 1e-5 {
        let w_sum = score_sum[best_bucket];
        let mut r = (r_sum[best_bucket] / w_sum).clamp(0.0, 1.0);
        let mut g = (g_sum[best_bucket] / w_sum).clamp(0.0, 1.0);
        let mut b = (b_sum[best_bucket] / w_sum).clamp(0.0, 1.0);
        let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        if luma > 1e-3 && luma < 0.30 {
            let lift = (0.30 / luma).clamp(1.0, 2.2);
            r = (r * lift).min(1.0);
            g = (g * lift).min(1.0);
            b = (b * lift).min(1.0);
        }
        return Color32::from_rgb(
            (r * 255.0).round() as u8,
            (g * 255.0).round() as u8,
            (b * 255.0).round() as u8,
        );
    }

    let avg_g = ((luma_sum / norm) * 255.0).round().clamp(80.0, 210.0) as u8;
    Color32::from_rgb(avg_g, avg_g, avg_g)
}

async fn fetch_and_decode(http: &reqwest::Client, url: &str) -> Option<ColorImage> {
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

    tokio::task::spawn_blocking(move || decode_square_128(&bytes))
        .await
        .ok()
        .flatten()
}

fn decode_square_128(bytes: &[u8]) -> Option<ColorImage> {
    let img = image::load_from_memory(bytes).ok()?;
    let resized = img
        .resize_to_fill(
            ARTWORK_DIM,
            ARTWORK_DIM,
            image::imageops::FilterType::Triangle,
        )
        .to_rgba8();
    Some(ColorImage::from_rgba_unmultiplied(
        [ARTWORK_DIM as usize, ARTWORK_DIM as usize],
        resized.as_raw(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preferred_artwork_url_rewrites_large_jpg_and_preserves_others() {
        assert_eq!(
            preferred_artwork_url("https://i1.sndcdn.com/artworks-000123-abc-large.jpg"),
            "https://i1.sndcdn.com/artworks-000123-abc-t200x200.jpg"
        );
        assert_eq!(
            preferred_artwork_url("https://i1.sndcdn.com/artworks-000123-abc-t500x500.jpg"),
            "https://i1.sndcdn.com/artworks-000123-abc-t500x500.jpg"
        );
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
        let g_acc = extract_vivid_accent(&grey);
        assert_eq!(g_acc.r(), g_acc.g());
        assert_eq!(g_acc.g(), g_acc.b());
        assert!(!is_vivid_color(g_acc));

        // 90% dark JPEG compression noise + 10% neutral grey must stay neutral, not muddy purple/brown.
        let mut dark_noise = ColorImage::new([64, 64], Color32::from_rgb(14, 6, 18));
        for px in dark_noise.pixels.iter_mut().take(400) {
            *px = Color32::from_rgb(42, 42, 42);
        }
        let d_acc = extract_vivid_accent(&dark_noise);
        assert_eq!(d_acc.r(), d_acc.g());
        assert_eq!(d_acc.g(), d_acc.b());

        // 70% dark backdrop + 30% vivid cyan must select vivid cyan accent.
        let mut vivid = ColorImage::new([64, 64], Color32::from_rgb(16, 14, 20));
        for px in vivid.pixels.iter_mut().take(64 * 20) {
            *px = Color32::from_rgb(24, 212, 238);
        }
        let v_acc = extract_vivid_accent(&vivid);
        assert!(is_vivid_color(v_acc), "expected vivid accent, got {v_acc:?}");
        assert!(v_acc.b() > 160 && v_acc.g() > 140 && v_acc.r() < 90);
    }
}
