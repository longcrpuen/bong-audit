//! Offscreen static texture cache for the procedural M3E backdrop.
//!
//! Rasterizes the 100%-opaque HCT backdrop once per `(quantized_size, preset, dash_mode, seed,
//! is_dark, palette_hash)` key into an `egui::TextureHandle`, so normal scroll/hover/queue frames
//! blit a single textured quad instead of re-tessellating thousands of polygon vertices.

use bong::config::{M3eBackdropDashMode, M3eBackdropPreset};
use egui::{Color32, ColorImage, Context, Painter, Pos2, Rect, TextureHandle, TextureId, TextureOptions, Vec2, pos2, vec2};

use crate::ui::m3e::color::M3ePalette;
use crate::ui::m3e::shapes;

const QUANT_STEP_PX: f32 = 32.0;
const MIN_TEX_DIM: usize = 64;
const MAX_TEX_DIM: usize = 960;
const SUB_SCANLINES: usize = 4;

/// Cache key uniquely identifying the rasterized static M3E backdrop texture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BackdropTextureKey {
    pub tex_w: usize,
    pub tex_h: usize,
    pub preset: M3eBackdropPreset,
    pub dash_mode: M3eBackdropDashMode,
    pub seed: u64,
    pub is_dark: bool,
    pub palette_hash: u64,
}

/// Quantizes viewport dimensions to `32 px` buckets and caps the longest side at `960 px`
/// while preserving aspect ratio so window resize never churns textures on every single pixel.
pub fn quantize_backdrop_texture_size(viewport: Vec2) -> (usize, usize) {
    let vw = viewport.x.max(1.0);
    let vh = viewport.y.max(1.0);
    let qw = (vw / QUANT_STEP_PX).ceil() * QUANT_STEP_PX;
    let qh = (vh / QUANT_STEP_PX).ceil() * QUANT_STEP_PX;
    let max_q = qw.max(qh);
    let scale = if max_q > MAX_TEX_DIM as f32 {
        MAX_TEX_DIM as f32 / max_q
    } else {
        1.0
    };
    let tw = (qw * scale).round().clamp(MIN_TEX_DIM as f32, MAX_TEX_DIM as f32) as usize;
    let th = (qh * scale).round().clamp(MIN_TEX_DIM as f32, MAX_TEX_DIM as f32) as usize;
    (tw, th)
}

#[inline]
fn blend_over_opaque(dst: Color32, src: Color32, coverage: f32) -> Color32 {
    if coverage >= 0.999 {
        return Color32::from_rgb(src.r(), src.g(), src.b());
    }
    if coverage <= 0.001 {
        return dst;
    }
    let inv = 1.0 - coverage;
    let ch = |d: u8, s: u8| -> u8 {
        (f32::from(d) * inv + f32::from(s) * coverage)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Color32::from_rgb(ch(dst.r(), src.r()), ch(dst.g(), src.g()), ch(dst.b(), src.b()))
}

fn fill_polygon_aa(
    pixels: &mut [Color32],
    width: usize,
    height: usize,
    points: &[Pos2],
    color: Color32,
) {
    if points.len() < 3 || width == 0 || height == 0 {
        return;
    }
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for p in points {
        if p.y < min_y {
            min_y = p.y;
        }
        if p.y > max_y {
            max_y = p.y;
        }
    }
    let y_start = min_y.floor().max(0.0) as usize;
    let y_end = max_y.ceil().min(height as f32) as usize;
    if y_start >= y_end {
        return;
    }

    let n = points.len();
    let mut xs: Vec<f32> = Vec::with_capacity(16);
    let mut row_cov: Vec<u8> = vec![0; width];
    let inv_sub = 1.0 / SUB_SCANLINES as f32;
    let sub_offsets: [f32; SUB_SCANLINES] = [0.125, 0.375, 0.625, 0.875];
    let full_mask = SUB_SCANLINES as u8;
    let wf = width as f32;

    for y in y_start..y_end {
        let row_base = y * width;
        let mut touched_min = width;
        let mut touched_max = 0usize;

        for &off in &sub_offsets {
            let sy = y as f32 + off;
            xs.clear();
            let mut prev = points[n - 1];
            for &curr in points {
                if (prev.y <= sy && curr.y > sy) || (curr.y <= sy && prev.y > sy) {
                    let t = (sy - prev.y) / (curr.y - prev.y);
                    xs.push(prev.x + t * (curr.x - prev.x));
                }
                prev = curr;
            }
            if xs.len() < 2 {
                continue;
            }
            xs.sort_unstable_by(|a, b| a.total_cmp(b));
            let mut pair = 0;
            while pair + 1 < xs.len() {
                let x0 = xs[pair].clamp(0.0, wf);
                let x1 = xs[pair + 1].clamp(0.0, wf);
                let i0 = x0.floor() as usize;
                let i1 = x1.ceil() as usize;
                if i0 < i1 {
                    let i1_clamped = i1.min(width);
                    if i0 < touched_min {
                        touched_min = i0;
                    }
                    if i1_clamped > touched_max {
                        touched_max = i1_clamped;
                    }
                    for cov in &mut row_cov[i0..i1_clamped] {
                        *cov += 1;
                    }
                }
                pair += 2;
            }
        }

        if touched_min < touched_max {
            let opaque_src = Color32::from_rgb(color.r(), color.g(), color.b());
            for x in touched_min..touched_max {
                let c = row_cov[x];
                if c > 0 {
                    row_cov[x] = 0;
                    if c == full_mask {
                        pixels[row_base + x] = opaque_src;
                    } else {
                        let dst = pixels[row_base + x];
                        pixels[row_base + x] = blend_over_opaque(dst, opaque_src, c as f32 * inv_sub);
                    }
                }
            }
        }
    }
}

/// Rasterizes the static opaque HCT backdrop into an anti-aliased `ColorImage`.
pub fn rasterize_opaque_backdrop(
    tex_w: usize,
    tex_h: usize,
    palette: &M3ePalette,
    seed: u64,
) -> ColorImage {
    let rect = Rect::from_min_size(Pos2::ZERO, vec2(tex_w as f32, tex_h as f32));
    let (base_col, layers) = shapes::build_opaque_backdrop_layers(rect, palette, seed);
    let mut pixels = vec![Color32::from_rgb(base_col.r(), base_col.g(), base_col.b()); tex_w * tex_h];
    for layer in &layers {
        fill_polygon_aa(&mut pixels, tex_w, tex_h, &layer.points, layer.color);
    }
    ColorImage {
        size: [tex_w, tex_h],
        pixels,
    }
}

/// Single-slot GPU texture cache for the static procedural M3E backdrop.
#[derive(Default)]
pub struct M3eBackdropCache {
    key: Option<BackdropTextureKey>,
    texture: Option<TextureHandle>,
    hits: u64,
    misses: u64,
}

impl M3eBackdropCache {
    pub fn ensure_texture(
        &mut self,
        ctx: &Context,
        viewport_size: Vec2,
        palette: &M3ePalette,
        preset: M3eBackdropPreset,
        dash_mode: M3eBackdropDashMode,
        seed: u64,
    ) -> Option<TextureId> {
        if viewport_size.x <= 1.0 || viewport_size.y <= 1.0 {
            return None;
        }
        let (tex_w, tex_h) = quantize_backdrop_texture_size(viewport_size);
        let (is_dark, palette_hash) = shapes::hash_backdrop_palette(palette);
        let next_key = BackdropTextureKey {
            tex_w,
            tex_h,
            preset,
            dash_mode,
            seed,
            is_dark,
            palette_hash,
        };
        if self.key == Some(next_key) {
            if let Some(ref tex) = self.texture {
                self.hits += 1;
                return Some(tex.id());
            }
        }
        let image = rasterize_opaque_backdrop(tex_w, tex_h, palette, seed);
        let handle = ctx.load_texture("m3e_static_backdrop", image, TextureOptions::LINEAR);
        let id = handle.id();
        self.key = Some(next_key);
        self.texture = Some(handle);
        self.misses += 1;
        Some(id)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn paint(
        &mut self,
        ctx: &Context,
        painter: &Painter,
        rect: Rect,
        palette: &M3ePalette,
        preset: M3eBackdropPreset,
        dash_mode: M3eBackdropDashMode,
        seed: u64,
    ) {
        if let Some(tex_id) =
            self.ensure_texture(ctx, rect.size(), palette, preset, dash_mode, seed)
        {
            painter.image(
                tex_id,
                rect,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
    }

    #[cfg(test)]
    pub fn cache_stats(&self) -> (u64, u64) {
        (self.hits, self.misses)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::m3e::color::{DEFAULT_M3E_SEED, M3eColorScheme, M3eContrast, generate_palette};

    #[test]
    fn backdrop_cache_hits_on_identical_key_and_invalidates_on_changes() {
        let ctx = Context::default();
        let mut cache = M3eBackdropCache::default();
        let pal_a = generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let pal_b = generate_palette(
            [210, 120, 90],
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let preset = M3eBackdropPreset::default();
        let dash = M3eBackdropDashMode::default();

        let id1 = cache.ensure_texture(&ctx, vec2(1280.0, 720.0), &pal_a, preset, dash, 0).unwrap();
        assert_eq!(cache.cache_stats(), (0, 1));

        // Repeated frame with same logical key hits cache.
        let id2 = cache.ensure_texture(&ctx, vec2(1280.0, 720.0), &pal_a, preset, dash, 0).unwrap();
        assert_eq!(id1, id2);
        assert_eq!(cache.cache_stats(), (1, 1));

        // Palette change invalidates cache.
        let _ = cache.ensure_texture(&ctx, vec2(1280.0, 720.0), &pal_b, preset, dash, 0).unwrap();
        assert_eq!(cache.cache_stats(), (1, 2));

        // Seed change invalidates cache.
        let _ = cache.ensure_texture(&ctx, vec2(1280.0, 720.0), &pal_b, preset, dash, 42).unwrap();
        assert_eq!(cache.cache_stats(), (1, 3));

        // Quantized viewport size change invalidates cache.
        let _ = cache.ensure_texture(&ctx, vec2(1024.0, 640.0), &pal_b, preset, dash, 42).unwrap();
        assert_eq!(cache.cache_stats(), (1, 4));
    }
}
