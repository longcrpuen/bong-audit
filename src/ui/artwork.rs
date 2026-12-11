use std::collections::{HashMap, HashSet};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use egui::{Color32, ColorImage, TextureHandle, TextureOptions};
use tokio::sync::Semaphore;

pub const MAX_ARTWORK_TEXTURES: usize = 120;
pub const ARTWORK_DIM: u32 = 128;
pub const BACKDROP_DIM: usize = 64;
pub const PALETTE_SAMPLE_SIZE: usize = 64;
pub const BACKDROP_TINT: f32 = 0.45;
pub const BACKDROP_TINT_LUMA: f32 = 110.0;
const MAX_CONCURRENT_FETCHES: usize = 4;
const MAX_IMAGE_BYTES: usize = 8 * 1024 * 1024;
const MAX_FAILED_CACHE: usize = 256;

/// Rewrites SoundCloud `-large.jpg` (100x100) artwork URLs to `-t500x500.jpg` (500x500).
pub fn preferred_artwork_url(url: &str) -> String {
    url.replace("-large.jpg", "-t500x500.jpg")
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
    /// `64x64` box downscale (4 KB) feeding blurred page/Now Playing backdrops.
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

    /// Returns the cached `64x64` box-averaged image for `url` if already decoded.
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
        let small = downscale_backdrop(&image);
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
            "https://i1.sndcdn.com/artworks-000123-abc-t500x500.jpg"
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
}
