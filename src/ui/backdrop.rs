//! Ultra-light cover backdrop: a `32x32` blurred + saturated texture, built once per
//! (cover, saturation) and bilinearly upscaled by the GPU (`~4 KB` VRAM, no per-frame work).

use egui::{Color32, ColorImage, Pos2, Rect, TextureHandle, TextureOptions, TextureWrapMode, pos2};

pub const BACKDROP_DIM: usize = 32;
const BLUR_RADIUS: usize = 3;
/// Backdrop zoom while Mesh Drift is active (leaves room to pan without leaving the image).
const DRIFT_ZOOM: f32 = 1.18;
/// Max UV pan: `±0.07`, never beyond the `(1 - 1/zoom) / 2` margin.
const DRIFT_UV: f32 = 0.07;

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

/// 2-pass separable box blur (edge-clamped) + saturation boost on a `32x32` image. Deterministic.
pub fn blur_saturate_32(small: &ColorImage, saturation: f32) -> ColorImage {
    const N: usize = BACKDROP_DIM;
    let mut a = [[0.0_f32; 3]; N * N];
    for (dst, p) in a.iter_mut().zip(&small.pixels) {
        *dst = [f32::from(p.r()), f32::from(p.g()), f32::from(p.b())];
    }
    let win = (2 * BLUR_RADIUS + 1) as f32;
    let mut b = a;
    for y in 0..N {
        for x in 0..N {
            let mut s = [0.0_f32; 3];
            for k in 0..=2 * BLUR_RADIUS {
                let xx = (x + k).saturating_sub(BLUR_RADIUS).min(N - 1);
                for (c, v) in s.iter_mut().enumerate() {
                    *v += a[y * N + xx][c];
                }
            }
            b[y * N + x] = s.map(|v| v / win);
        }
    }
    let mut out = ColorImage::new([N, N], Color32::BLACK);
    let sat = saturation.clamp(0.0, 4.0);
    for y in 0..N {
        for x in 0..N {
            let mut s = [0.0_f32; 3];
            for k in 0..=2 * BLUR_RADIUS {
                let yy = (y + k).saturating_sub(BLUR_RADIUS).min(N - 1);
                for (c, v) in s.iter_mut().enumerate() {
                    *v += b[yy * N + x][c];
                }
            }
            let [r, g, bl] = s.map(|v| v / win);
            let luma = 0.2126 * r + 0.7152 * g + 0.0722 * bl;
            let f = |v: f32| (luma + (v - luma) * sat).clamp(0.0, 255.0).round() as u8;
            out.pixels[y * N + x] = Color32::from_rgb(f(r), f(g), f(bl));
        }
    }
    out
}

/// Cached backdrop texture. Rebuilt only when the `(cover url, saturation bucket)` key changes;
/// while a new cover is still loading the previous texture stays up (no flash).
#[derive(Default)]
pub struct CoverBackdrop {
    key: Option<(String, u32)>,
    tex: Option<TextureHandle>,
    /// Number of `32x32` builds so far (test/diagnostic counter).
    pub builds: u32,
}

impl CoverBackdrop {
    pub fn id(&self) -> Option<egui::TextureId> {
        self.tex.as_ref().map(TextureHandle::id)
    }

    /// `small` is the cover's cached `32x32` downscale (`None` while not loaded).
    pub fn update(
        &mut self,
        ctx: &egui::Context,
        url: Option<&str>,
        small: Option<&ColorImage>,
        saturation: f32,
    ) -> Option<egui::TextureId> {
        let (Some(url), Some(small)) = (url, small) else {
            return self.id();
        };
        let key = (url.to_owned(), (saturation * 10.0).round() as u32);
        if self.key.as_ref() != Some(&key) {
            let img = blur_saturate_32(small, saturation);
            let opts = TextureOptions {
                wrap_mode: TextureWrapMode::ClampToEdge,
                ..TextureOptions::LINEAR
            };
            match self.tex.as_mut() {
                Some(t) => t.set(img, opts),
                None => self.tex = Some(ctx.load_texture("bong:cover-backdrop", img, opts)),
            }
            self.key = Some(key);
            self.builds += 1;
        }
        self.id()
    }
}

/// Readability scrim alpha (`page_dim` / `np_dim`) modulated by `bg_brightness`.
pub fn scrim_alpha(dim: f32, bg_brightness: f32) -> f32 {
    (dim - (bg_brightness - 1.0) * 0.5).clamp(0.25, 0.95)
}

/// UV rect for the backdrop: full image when still, `1.18x` zoom + Lissajous pan when drifting.
pub fn drift_uv(phase: f32, speed: f32, drifting: bool) -> Rect {
    if !drifting {
        return Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    }
    let half = 0.5 / DRIFT_ZOOM;
    let amp = (DRIFT_UV * speed).min(0.5 - half);
    let c = pos2(
        0.5 + amp * phase.sin(),
        0.5 + amp * (phase * 0.8 + 1.0).cos(),
    );
    Rect::from_min_max(
        Pos2::new(c.x - half, c.y - half),
        Pos2::new(c.x + half, c.y + half),
    )
}

/// Paints the backdrop image plus its readability scrim over `rect`.
pub fn paint_cover_backdrop(
    painter: &egui::Painter,
    rect: Rect,
    tex: egui::TextureId,
    uv: Rect,
    scrim: Color32,
) {
    painter.image(tex, rect, uv, Color32::WHITE);
    painter.rect_filled(rect, egui::CornerRadius::ZERO, scrim);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cover() -> ColorImage {
        let mut img = ColorImage::new([128, 128], Color32::BLACK);
        for (i, p) in img.pixels.iter_mut().enumerate() {
            *p = Color32::from_rgb((i % 128) as u8 * 2, (i / 128) as u8, 90);
        }
        img
    }

    #[test]
    fn blur_is_32x32_deterministic_and_saturation_aware() {
        let small = downscale_32(&cover());
        assert_eq!(small.size, [32, 32]);
        let a = blur_saturate_32(&small, 1.5);
        assert_eq!(a.size, [32, 32]);
        assert_eq!(a.pixels, blur_saturate_32(&small, 1.5).pixels);
        let spread = |i: &ColorImage| {
            let p = i.pixels[16 * 32 + 16];
            i32::from(p.r().max(p.g()).max(p.b())) - i32::from(p.r().min(p.g()).min(p.b()))
        };
        assert!(spread(&blur_saturate_32(&small, 2.6)) > spread(&blur_saturate_32(&small, 1.0)));
    }

    #[test]
    fn backdrop_rebuilds_only_when_key_changes() {
        let ctx = egui::Context::default();
        let small = downscale_32(&cover());
        let mut bd = CoverBackdrop::default();
        assert!(bd.update(&ctx, None, None, 1.5).is_none());
        let id = bd.update(&ctx, Some("a"), Some(&small), 1.5);
        assert!(id.is_some());
        bd.update(&ctx, Some("a"), Some(&small), 1.5);
        assert_eq!(bd.builds, 1);
        bd.update(&ctx, Some("a"), Some(&small), 2.6);
        assert_eq!(bd.builds, 2);
        bd.update(&ctx, Some("b"), Some(&small), 2.6);
        assert_eq!(bd.builds, 3);
        // Cover not loaded yet: keep the previous texture, no rebuild.
        assert_eq!(bd.update(&ctx, Some("c"), None, 2.6), bd.id());
        assert_eq!(bd.builds, 3);
    }

    #[test]
    fn drift_uv_stays_inside_image_and_moves() {
        let a = drift_uv(0.0, 1.0, true);
        let b = drift_uv(1.5, 1.0, true);
        assert_ne!(a, b);
        for p in [0.0, 1.0, 2.0, 3.0, 4.0, 5.0] {
            let r = drift_uv(p, 2.0, true);
            assert!(r.min.x >= 0.0 && r.min.y >= 0.0 && r.max.x <= 1.0 && r.max.y <= 1.0);
        }
        assert_eq!(drift_uv(1.0, 1.0, false).size(), egui::vec2(1.0, 1.0));
    }
}
