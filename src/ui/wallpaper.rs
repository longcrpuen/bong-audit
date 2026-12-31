use egui::{Color32, ColorImage, CornerRadius, Order, Rect, TextureHandle, TextureOptions, pos2};

/// One-time pre-baked wallpaper texture + extracted seed RGB for future `Linux Rice` shell.
#[derive(Default)]
pub struct WallpaperBackdrop {
    texture: Option<TextureHandle>,
    loaded_key: Option<String>,
    seed_rgb: [u8; 3],
}

impl WallpaperBackdrop {
    pub const SCRIM_COLOR: Color32 = Color32::from_rgba_premultiplied(3, 4, 6, 108);

    pub fn has_texture(&self) -> bool {
        self.texture.is_some()
    }

    #[cfg(test)]
    pub fn texture_id(&self) -> Option<egui::TextureId> {
        self.texture.as_ref().map(TextureHandle::id)
    }

    pub fn clear(&mut self) {
        self.texture = None;
        self.loaded_key = None;
    }

    /// Pre-bakes the wallpaper ONCE on load or path change (max 1280x720 + box blur + dim).
    pub fn ensure_loaded(&mut self, ctx: &egui::Context, path: Option<&str>) -> [u8; 3] {
        let key = path
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("__default_aurora__");

        if self.texture.is_some() && self.loaded_key.as_deref() == Some(key) {
            return self.seed_rgb;
        }

        let (img, seed) = prebake_wallpaper_image(path);
        let tex = ctx.load_texture("bong_linux_rice_backdrop", img, TextureOptions::LINEAR);
        self.texture = Some(tex);
        self.loaded_key = Some(key.to_string());
        self.seed_rgb = seed;
        seed
    }

    pub fn paint(&self, ctx: &egui::Context) {
        let Some(ref tex) = self.texture else {
            return;
        };
        let screen = ctx.screen_rect();
        if screen.width() <= 1.0 || screen.height() <= 1.0 {
            return;
        }
        let tex_size = tex.size_vec2();
        let tex_aspect = (tex_size.x / tex_size.y.max(1.0)).max(0.01);
        let screen_aspect = screen.width() / screen.height().max(1.0);
        let uv = if screen_aspect > tex_aspect {
            let h = tex_aspect / screen_aspect;
            let pad = (1.0 - h) * 0.5;
            Rect::from_min_max(pos2(0.0, pad), pos2(1.0, 1.0 - pad))
        } else {
            let w = screen_aspect / tex_aspect;
            let pad = (1.0 - w) * 0.5;
            Rect::from_min_max(pos2(pad, 0.0), pos2(1.0 - pad, 1.0))
        };

        let painter = ctx.layer_painter(egui::LayerId::background());
        debug_assert_eq!(painter.layer_id().order, Order::Background);
        painter.image(tex.id(), screen, uv, Color32::WHITE);
        painter.rect_filled(screen, CornerRadius::ZERO, Self::SCRIM_COLOR);
    }
}

fn prebake_wallpaper_image(path: Option<&str>) -> (ColorImage, [u8; 3]) {
    if let Some(raw_path) = path.map(str::trim).filter(|s| !s.is_empty()) {
        if let Ok(img) = image::ImageReader::open(raw_path)
            .map_err(image::ImageError::from)
            .and_then(|reader| {
                bong::downloads::decode_image(reader, bong::downloads::WALLPAPER_DECODE_BYTES)
            })
        {
            let resized = img.resize(1280, 720, image::imageops::FilterType::Triangle);
            let mut rgba = resized.to_rgba8();
            let w = rgba.width() as usize;
            let h = rgba.height() as usize;
            let buf = rgba.as_mut();
            let seed = extract_dominant_seed_rgb(buf);
            box_blur_rgba_2pass(buf, w, h, 8);
            dim_rgba(buf, 0.56);
            return (ColorImage::from_rgba_unmultiplied([w, h], buf), seed);
        }
    }

    let w = 640usize;
    let h = 360usize;
    let mut pixels = vec![0u8; w * h * 4];
    for y in 0..h {
        let fy = y as f32 / h as f32;
        for x in 0..w {
            let fx = x as f32 / w as f32;
            let glow_a = (1.0 - ((fx - 0.24).hypot(fy - 0.26) * 1.38)).clamp(0.0, 1.0);
            let glow_b = (1.0 - ((fx - 0.78).hypot(fy - 0.72) * 1.28)).clamp(0.0, 1.0);
            let r = (14.0 + glow_a * 38.0 + glow_b * 64.0).clamp(0.0, 255.0) as u8;
            let g = (20.0 + glow_a * 82.0 + glow_b * 48.0).clamp(0.0, 255.0) as u8;
            let b = (32.0 + glow_a * 124.0 + glow_b * 96.0).clamp(0.0, 255.0) as u8;
            let idx = (y * w + x) * 4;
            pixels[idx] = r;
            pixels[idx + 1] = g;
            pixels[idx + 2] = b;
            pixels[idx + 3] = 255;
        }
    }
    (
        ColorImage::from_rgba_unmultiplied([w, h], &pixels),
        [0x5E, 0xA8, 0xD8],
    )
}

pub fn extract_dominant_seed_rgb(rgba: &[u8]) -> [u8; 3] {
    let mut best_score = -1.0_f32;
    let mut best_rgb = [0x5E_u8, 0xA8, 0xD8];
    let mut sum_r = 0u64;
    let mut sum_g = 0u64;
    let mut sum_b = 0u64;
    let mut count = 0u64;

    for px in rgba.as_chunks::<4>().0.iter().step_by(17) {
        let r = px[0];
        let g = px[1];
        let b = px[2];
        sum_r += u64::from(r);
        sum_g += u64::from(g);
        sum_b += u64::from(b);
        count += 1;

        let max = r.max(g).max(b) as f32;
        let min = r.min(g).min(b) as f32;
        let sat = max - min;
        let luma = 0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32;
        let mid_weight = 1.0 - ((luma - 135.0).abs() / 150.0).clamp(0.0, 0.85);
        let score = sat * mid_weight;
        if score > best_score {
            best_score = score;
            best_rgb = [r, g, b];
        }
    }

    if best_score < 18.0 && count > 0 {
        [
            (sum_r / count) as u8,
            (sum_g / count) as u8,
            (sum_b / count) as u8,
        ]
    } else {
        best_rgb
    }
}

fn box_blur_rgba_2pass(buf: &mut [u8], w: usize, h: usize, radius: usize) {
    if w == 0 || h == 0 || radius == 0 || buf.len() < w * h * 4 {
        return;
    }
    let mut tmp = vec![0u8; w * h * 4];
    for _ in 0..2 {
        for y in 0..h {
            let row = y * w * 4;
            for x in 0..w {
                let x0 = x.saturating_sub(radius);
                let x1 = (x + radius).min(w - 1);
                let cnt = (x1 - x0 + 1) as u32;
                let (mut sr, mut sg, mut sb) = (0u32, 0u32, 0u32);
                for xi in x0..=x1 {
                    let i = row + xi * 4;
                    sr += u32::from(buf[i]);
                    sg += u32::from(buf[i + 1]);
                    sb += u32::from(buf[i + 2]);
                }
                let out = row + x * 4;
                tmp[out] = (sr / cnt) as u8;
                tmp[out + 1] = (sg / cnt) as u8;
                tmp[out + 2] = (sb / cnt) as u8;
                tmp[out + 3] = 255;
            }
        }
        for y in 0..h {
            let y0 = y.saturating_sub(radius);
            let y1 = (y + radius).min(h - 1);
            let cnt = (y1 - y0 + 1) as u32;
            for x in 0..w {
                let (mut sr, mut sg, mut sb) = (0u32, 0u32, 0u32);
                for yi in y0..=y1 {
                    let i = (yi * w + x) * 4;
                    sr += u32::from(tmp[i]);
                    sg += u32::from(tmp[i + 1]);
                    sb += u32::from(tmp[i + 2]);
                }
                let out = (y * w + x) * 4;
                buf[out] = (sr / cnt) as u8;
                buf[out + 1] = (sg / cnt) as u8;
                buf[out + 2] = (sb / cnt) as u8;
                buf[out + 3] = 255;
            }
        }
    }
}

fn dim_rgba(buf: &mut [u8], factor: f32) {
    let f = factor.clamp(0.0, 1.0);
    for px in buf.as_chunks_mut::<4>().0 {
        px[0] = (f32::from(px[0]) * f).round() as u8;
        px[1] = (f32::from(px[1]) * f).round() as u8;
        px[2] = (f32::from(px[2]) * f).round() as u8;
        px[3] = 255;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_dominant_seed_prefers_saturated_midtones() {
        let mut rgba = Vec::new();
        for _ in 0..80 {
            rgba.extend_from_slice(&[10, 12, 14, 255]);
        }
        for _ in 0..40 {
            rgba.extend_from_slice(&[35, 190, 210, 255]);
        }
        assert_eq!(extract_dominant_seed_rgb(&rgba), [35, 190, 210]);
    }
}
