use std::collections::{HashMap, HashSet};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use egui::{Color32, ColorImage, CornerRadius, Sense, TextureHandle, TextureOptions, Vec2};
use tokio::sync::Semaphore;

use crate::ui::backdrop::{CoverBackdrop, downscale_32};
use crate::ui::icons;
use crate::ui::theme::{BongTheme, display_font_id};

pub const MAX_ARTWORK_TEXTURES: usize = 120;
pub const ARTWORK_DIM: u32 = 128;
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

struct CachedArtwork {
    texture: TextureHandle,
    accent: Color32,
    /// `32x32` box downscale (4 KB) feeding the blurred page/Now Playing backdrop.
    small: ColorImage,
    last_used: u64,
}

struct ArtworkLoadResult {
    url: String,
    image: Option<ColorImage>,
}

/// Bounded `128x128` RGBA8 LRU texture cache with deduplicated async HTTP fetching.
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
    backdrop: CoverBackdrop,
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
            backdrop: CoverBackdrop::default(),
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

    /// Shared `32x32` blurred cover texture for `url` (rebuilt only on cover/saturation change).
    pub fn backdrop_texture(
        &mut self,
        ctx: &egui::Context,
        url: Option<&str>,
        saturation: f32,
    ) -> Option<egui::TextureId> {
        let small = url.and_then(|u| self.entries.get(u.trim())).map(|e| &e.small);
        self.backdrop.update(ctx, url.map(str::trim), small, saturation)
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
        let accent = extract_image_accent(&image);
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

fn extract_image_accent(image: &ColorImage) -> Color32 {
    let mut best_score = -1.0_f32;
    let mut best = Color32::from_rgb(0x88, 0x6A, 0x58);
    let mut sum_r = 0u64;
    let mut sum_g = 0u64;
    let mut sum_b = 0u64;
    let mut count = 0u64;

    for px in image.pixels.iter().step_by(9) {
        if px.a() < 128 {
            continue;
        }
        let r = px.r();
        let g = px.g();
        let b = px.b();
        sum_r += u64::from(r);
        sum_g += u64::from(g);
        sum_b += u64::from(b);
        count += 1;

        let max = r.max(g).max(b) as f32;
        let min = r.min(g).min(b) as f32;
        let sat = max - min;
        let luma = 0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32;
        let mid = 1.0 - ((luma - 135.0).abs() / 150.0).clamp(0.0, 0.85);
        let score = sat * mid;
        if score > best_score {
            best_score = score;
            best = Color32::from_rgb(r, g, b);
        }
    }

    if best_score < 16.0 && count > 0 {
        Color32::from_rgb(
            (sum_r / count) as u8,
            (sum_g / count) as u8,
            (sum_b / count) as u8,
        )
    } else {
        best
    }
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

/// Renders rounded artwork (or a tonal monogram / vector music note placeholder while loading).
/// Uses `Sense::empty()` so clicks pass through cleanly to parent full-row/card targets.
pub fn paint_artwork_thumb(
    ui: &mut egui::Ui,
    cache: &mut ArtworkCache,
    url: Option<&str>,
    fallback_char: Option<char>,
    size: Vec2,
    rounding: CornerRadius,
    theme: &BongTheme,
) -> egui::Rect {
    let (rect, _) = ui.allocate_exact_size(size, Sense::empty());
    let tex_id = url.and_then(|u| cache.get_or_request(ui.ctx(), u));
    if let Some(id) = tex_id {
        egui::Image::from_texture(egui::load::SizedTexture::new(id, size))
            .corner_radius(rounding)
            .paint_at(ui, rect);
    } else {
        ui.painter()
            .rect_filled(rect, rounding, theme.surface_container_high);
        if let Some(ch) = fallback_char.filter(|c| !c.is_whitespace()) {
            let glyph: String = ch.to_uppercase().collect();
            let font_sz = (size.y * 0.40).clamp(13.0, 26.0);
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                glyph,
                display_font_id(font_sz),
                theme.on_surface_variant,
            );
        } else {
            icons::paint_music_note_icon(
                ui.painter(),
                rect.center(),
                size.y * 0.44,
                theme.on_surface_variant,
            );
        }
    }
    rect
}

/// Renders a circular artist avatar, falling back to a dark tonal circle and vector user
/// silhouette when `url` is absent or points to SoundCloud's `default_avatar` placeholder.
pub fn paint_avatar(
    ui: &mut egui::Ui,
    cache: &mut ArtworkCache,
    url: Option<&str>,
    size: f32,
    theme: &BongTheme,
) -> egui::Rect {
    let real_url = url
        .map(str::trim)
        .filter(|u| !u.is_empty() && !is_default_avatar_url(u));
    if let Some(u) = real_url {
        if let Some(id) = cache.get_or_request(ui.ctx(), u) {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), Sense::empty());
            egui::Image::from_texture(egui::load::SizedTexture::new(id, egui::vec2(size, size)))
                .corner_radius(CornerRadius::same((size * 0.5).round() as u8))
                .paint_at(ui, rect);
            return rect;
        }
    }
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), Sense::empty());
    ui.painter()
        .circle_filled(rect.center(), size * 0.5, theme.surface_container_high);
    icons::paint_user_silhouette_icon(ui.painter(), rect.center(), size, theme.on_surface_variant);
    rect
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

        // Touch item 1 so item 2 becomes the least recently used entry.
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
}
