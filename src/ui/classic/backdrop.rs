//! Dual-texture `64x64` ping-pong cover backdrop (~32 KB VRAM total) with smooth ease-out-cubic
//! crossfading across first track start, track switches, and preset switches — 0% idle CPU.

use egui::{Color32, ColorImage, Pos2, Rect, TextureHandle, TextureOptions, TextureWrapMode, pos2};

use crate::ui::artwork::{BACKDROP_DIM, BACKDROP_TINT, BACKDROP_TINT_LUMA, is_vivid_color};
use crate::ui::classic::preset::PresetId;
use crate::ui::color::{ease_in_out_cubic, unorm_tint, unorm_white};

const BLUR_RADIUS: usize = 6;
const BLUR_PASSES: usize = 3;
const DRIFT_ZOOM: f32 = 1.18;
const DRIFT_UV: f32 = 0.07;
/// Minimum luma lifted into a `Static` page backdrop so dark covers stay tinted, not pure black.
pub const STATIC_LUMA_FLOOR: f32 = 56.0;

/// Kawarp tint pass (`ytm-rs` `art.rs`): pulls near-black pixels toward `tint` by `BACKDROP_TINT * strength`.
pub fn kawarp_tint(px: &mut [[f32; 3]], tint: [f32; 3], strength: f32) {
    for p in px {
        let luma = (0.299 * p[0] + 0.587 * p[1] + 0.114 * p[2]) / 255.0;
        let t = (luma / 0.5).clamp(0.0, 1.0);
        let dark = 1.0 - t * t * (3.0 - 2.0 * t);
        let pull = dark * BACKDROP_TINT * strength;
        for c in 0..3 {
            p[c] += (tint[c] - p[c]) * pull;
        }
    }
}

/// Accent dimmed to at most `BACKDROP_TINT_LUMA` so the tint never glows brighter than the sleeve.
pub fn kawarp_tint_target(acc: Color32) -> [f32; 3] {
    let mut t = [f32::from(acc.r()), f32::from(acc.g()), f32::from(acc.b())];
    let luma = 0.299 * t[0] + 0.587 * t[1] + 0.114 * t[2];
    if luma > BACKDROP_TINT_LUMA {
        t = t.map(|v| v * BACKDROP_TINT_LUMA / luma);
    }
    t
}

/// One separable, edge-clamped box blur pass over an `n x n` image.
fn box_blur(src: &[[f32; 3]], n: usize, radius: usize) -> Vec<[f32; 3]> {
    let win = (2 * radius + 1) as f32;
    let pass = |inp: &[[f32; 3]], horizontal: bool| -> Vec<[f32; 3]> {
        let mut out = vec![[0.0_f32; 3]; n * n];
        for y in 0..n {
            for x in 0..n {
                let mut s = [0.0_f32; 3];
                for k in 0..=2 * radius {
                    let (xx, yy) = if horizontal {
                        ((x + k).saturating_sub(radius).min(n - 1), y)
                    } else {
                        (x, (y + k).saturating_sub(radius).min(n - 1))
                    };
                    let q = inp[yy * n + xx];
                    s = [s[0] + q[0], s[1] + q[1], s[2] + q[2]];
                }
                out[y * n + x] = s.map(|v| v / win);
            }
        }
        out
    };
    pass(&pass(src, true), false)
}

/// Kawarp backdrop: tint dark pixels toward the accent, 3 wide box-blur passes, then saturation,
/// contrast, luma floor and the optional legacy bright-luma cap, on a `64x64` image.
pub fn blur_saturate_backdrop_tinted(
    small: &ColorImage,
    saturation: f32,
    contrast: f32,
    luma_floor: f32,
    dim_bright: bool,
    tint_accent: Option<Color32>,
) -> ColorImage {
    const N: usize = BACKDROP_DIM;
    let mut px: Vec<[f32; 3]> = small
        .pixels
        .iter()
        .map(|p| [f32::from(p.r()), f32::from(p.g()), f32::from(p.b())])
        .collect();
    px.resize(N * N, [0.0; 3]);
    if let Some(acc) = tint_accent.filter(|c| is_vivid_color(*c)) {
        kawarp_tint(&mut px, kawarp_tint_target(acc), 1.0);
    }
    for _ in 0..BLUR_PASSES {
        px = box_blur(&px, N, BLUR_RADIUS);
    }
    let sat = saturation.clamp(0.0, 4.0);
    let mut out = ColorImage::new([N, N], Color32::BLACK);
    for (dst, [mut r, mut g, mut bl]) in out.pixels.iter_mut().zip(px) {
        let luma = 0.2126 * r + 0.7152 * g + 0.0722 * bl;
        if dim_bright && luma > 128.0 {
            let cap = (128.0 / luma).clamp(0.45, 1.0);
            r *= cap;
            g *= cap;
            bl *= cap;
        }
        let luma2 = 0.2126 * r + 0.7152 * g + 0.0722 * bl;
        let k = |v: f32| ((luma2 + (v - luma2) * sat) - 128.0) * contrast + 128.0;
        let (sr, sg, sb) = (k(r), k(g), k(bl));
        let lift = (luma_floor - (0.2126 * sr + 0.7152 * sg + 0.0722 * sb)).max(0.0);
        let f = |v: f32| (v + lift).clamp(0.0, 255.0).round() as u8;
        *dst = Color32::from_rgb(f(sr), f(sg), f(sb));
    }
    out
}

/// Mean luma (`0..1`) of a cover.
pub fn mean_luma(img: &ColorImage) -> f32 {
    let n = img.pixels.len().max(1) as f32;
    img.pixels
        .iter()
        .map(|p| (0.299 * f32::from(p.r()) + 0.587 * f32::from(p.g()) + 0.114 * f32::from(p.b())) / 255.0)
        .sum::<f32>()
        / n
}

const READABLE_KNEE: f32 = 0.2;
const READABLE_CAP: f32 = 0.3;

/// Soft-knee dim factor (`ytm-rs` `readable_dim`): `1.0` up to the knee, then eases the shown
/// brightness toward `READABLE_CAP` so bright covers keep white text readable without crushing colour.
pub fn readable_dim(shown: f32) -> f32 {
    if !shown.is_finite() || shown <= READABLE_KNEE {
        return 1.0;
    }
    let room = READABLE_CAP - READABLE_KNEE;
    (READABLE_KNEE + room * (1.0 - (-(shown - READABLE_KNEE) / room).exp())) / shown
}

/// Now Playing scrim alpha: `np_dim` is a brightness multiplier (`ytm-rs`), optionally eased by
/// [`readable_dim`] for bright covers; `bg_brightness` shifts it like the page scrim.
pub fn np_scrim_alpha(np_dim: f32, cover_luma: f32, readable: bool, bg_brightness: f32) -> f32 {
    let mut keep = np_dim.clamp(0.0, 1.0);
    if readable {
        keep *= readable_dim(cover_luma * keep);
    }
    (1.0 - keep * bg_brightness.clamp(0.2, 1.5)).clamp(0.0, 0.95)
}

/// Test helper: plain blur + saturation, no tint/contrast/floor.
#[cfg_attr(not(test), allow(dead_code))]
pub fn blur_saturate_backdrop(small: &ColorImage, saturation: f32, dim_bright: bool) -> ColorImage {
    blur_saturate_backdrop_tinted(small, saturation, 1.0, 0.0, dim_bright, None)
}

#[derive(Debug, Clone, PartialEq)]
struct BackdropVisualKey {
    preset: PresetId,
    surface: Color32,
    scrim: Color32,
    cover_alpha: f32,
    cover_url: Option<String>,
    sat_bucket: u32,
    dim_bright: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct BackdropLayer {
    pub tex: Option<egui::TextureId>,
    pub surface: Color32,
    pub scrim: Color32,
    pub cover_alpha: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct BackdropFrame {
    pub prev: Option<BackdropLayer>,
    pub cur: BackdropLayer,
    pub blend: f32,
    pub animating: bool,
}

/// Dual-texture ping-pong `64x64` backdrop crossfader.
/// Stops requesting repaints as soon as `blend >= 1.0`.
pub struct CoverBackdrop {
    name: &'static str,
    tex_slots: [Option<TextureHandle>; 2],
    active_slot: usize,
    tex_key: Option<(String, u32, bool, Option<Color32>)>,
    has_cur_cover: bool,
    cur_visual: Option<BackdropVisualKey>,
    prev_layer: Option<BackdropLayer>,
    started_at: Option<f64>,
    duration_secs: f32,
    contrast: f32,
    luma_floor: f32,
    last_light: Option<bool>,
    pending_light: Option<bool>,
    pub builds: u32,
}

impl CoverBackdrop {
    pub fn new(name: &'static str) -> Self {
        Self {
            name,
            tex_slots: [None, None],
            active_slot: 0,
            tex_key: None,
            has_cur_cover: false,
            cur_visual: None,
            prev_layer: None,
            started_at: None,
            duration_secs: 0.95,
            contrast: 1.0,
            luma_floor: 0.0,
            last_light: None,
            pending_light: None,
            builds: 0,
        }
    }

    /// Synchronizes Light/Dark mode; flipping mode snaps immediately without crossfade.
    pub fn set_light(&mut self, is_light: bool) {
        self.pending_light = Some(is_light);
    }

    /// Page contrast baked into the next texture (`1.0` = neutral); part of the texture cache key.
    pub fn set_contrast(&mut self, contrast: f32) {
        self.contrast = contrast.clamp(0.5, 2.0);
    }

    /// Minimum luma baked into the next texture (`0.0` = off); part of the texture cache key.
    pub fn set_luma_floor(&mut self, floor: f32) {
        self.luma_floor = floor.clamp(0.0, 128.0);
    }

    pub fn active_id(&self) -> Option<egui::TextureId> {
        if self.has_cur_cover {
            self.tex_slots[self.active_slot].as_ref().map(TextureHandle::id)
        } else {
            None
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn step(
        &mut self,
        ctx: &egui::Context,
        preset: PresetId,
        wants_cover: bool,
        cover_url: Option<&str>,
        small: Option<&ColorImage>,
        tint_accent: Option<Color32>,
        saturation: f32,
        dim_bright: bool,
        surface: Color32,
        scrim: Color32,
        cover_alpha: f32,
        now_secs: f64,
        crossfade_secs: f32,
    ) -> BackdropFrame {
        let cur_light = self.pending_light.unwrap_or(false);
        let light_changed = self.last_light.is_some_and(|prev| prev != cur_light);
        self.last_light = Some(cur_light);
        if light_changed {
            self.prev_layer = None;
            self.started_at = None;
            self.cur_visual = None;
        }

        let trimmed_url = if wants_cover {
            cover_url.map(str::trim).filter(|u| !u.is_empty())
        } else {
            None
        };
        let sat_bucket = (saturation * 10.0).round() as u32 + (self.contrast * 10.0).round() as u32 * 1000
            + self.luma_floor.round() as u32 * 100_000;
        let tint_key = (saturation >= 1.2)
            .then_some(tint_accent)
            .flatten()
            .filter(|c| is_vivid_color(*c));

        // While a new cover is still loading over an already-loaded cover, keep the previous
        // cover texture key alive so switching tracks never flashes solid -> cover.
        let (next_tex_key, next_has_cover) = if !wants_cover || trimmed_url.is_none() {
            (None, false)
        } else if let (Some(u), Some(_)) = (trimmed_url, small) {
            (Some((u.to_owned(), sat_bucket, dim_bright, tint_key)), true)
        } else if self.has_cur_cover {
            (self.tex_key.clone(), true)
        } else {
            (None, false)
        };

        // AMR's outer page_cover_alpha (0.45) already encodes `1.0 - page_dim`; skip scrim so it isn't double-dimmed.
        let effective_scrim = if preset == PresetId::AppleMusicRefine && cover_alpha < 0.999 {
            Color32::TRANSPARENT
        } else {
            scrim
        };

        let next_visual = BackdropVisualKey {
            preset,
            surface,
            scrim: effective_scrim,
            cover_alpha: cover_alpha.clamp(0.0, 1.0),
            cover_url: next_tex_key.as_ref().map(|(u, _, _, _)| u.clone()),
            sat_bucket,
            dim_bright,
        };

        let visual_changed = self
            .cur_visual
            .as_ref()
            .is_some_and(|prev| prev != &next_visual);

        if visual_changed {
            let prev_v = self.cur_visual.as_ref().expect("checked");
            self.prev_layer = Some(BackdropLayer {
                tex: if self.has_cur_cover {
                    self.tex_slots[self.active_slot].as_ref().map(TextureHandle::id)
                } else {
                    None
                },
                surface: prev_v.surface,
                scrim: prev_v.scrim,
                cover_alpha: prev_v.cover_alpha,
            });
            if crossfade_secs > 0.001 {
                self.started_at = Some(now_secs);
                self.duration_secs = crossfade_secs;
            } else {
                self.started_at = None;
                self.prev_layer = None;
            }
        }

        if next_tex_key != self.tex_key {
            if let (Some((u, _, _, tint)), Some(img_small)) = (&next_tex_key, small) {
                if self.has_cur_cover {
                    self.active_slot = 1 - self.active_slot;
                }
                let img = blur_saturate_backdrop_tinted(img_small, saturation, self.contrast, self.luma_floor, dim_bright, *tint);
                let opts = TextureOptions {
                    wrap_mode: TextureWrapMode::ClampToEdge,
                    ..TextureOptions::LINEAR
                };
                let slot = &mut self.tex_slots[self.active_slot];
                match slot.as_mut() {
                    Some(t) => t.set(img, opts),
                    None => {
                        let slot_name = format!("bong:{}:{}", self.name, self.active_slot);
                        *slot = Some(ctx.load_texture(slot_name, img, opts));
                    }
                }
                self.builds += 1;
                let _ = u;
            }
            self.tex_key = next_tex_key;
        }
        self.has_cur_cover = next_has_cover;
        self.cur_visual = Some(next_visual);

        let (blend, animating) = if let Some(started_at) = self.started_at {
            if self.duration_secs <= 0.001 {
                self.started_at = None;
                self.prev_layer = None;
                (1.0, false)
            } else {
                let raw_t = ((now_secs - started_at) as f32 / self.duration_secs).clamp(0.0, 1.0);
                if raw_t >= 1.0 {
                    self.started_at = None;
                    self.prev_layer = None;
                    (1.0, false)
                } else {
                    (ease_in_out_cubic(raw_t), true)
                }
            }
        } else {
            (1.0, false)
        };

        BackdropFrame {
            prev: if blend < 1.0 { self.prev_layer } else { None },
            cur: BackdropLayer {
                tex: self.active_id(),
                surface,
                scrim: effective_scrim,
                cover_alpha: cover_alpha.clamp(0.0, 1.0),
            },
            blend,
            animating,
        }
    }
}

/// Readability scrim alpha (`page_dim` / `np_dim`) modulated by `bg_brightness`.
pub fn scrim_alpha(dim: f32, bg_brightness: f32) -> f32 {
    (dim - (bg_brightness - 1.0) * 0.5).clamp(0.25, 0.95)
}

/// Advances monotonic `bg_time` in seconds without modulo/phase-wrap discontinuities.
pub fn advance_bg_time(bg_time: &mut f64, dt_secs: f64, bg_speed: f32, active: bool) -> f64 {
    if active && dt_secs.is_finite() && bg_speed.is_finite() {
        *bg_time += dt_secs.clamp(0.0, 0.1) * f64::from(bg_speed.max(0.0));
    }
    *bg_time
}

/// Crops `uv` to its centre `1/scale` (a `scale > 1` zoom-in; `1.0` is a no-op).
pub fn zoom_uv(uv: Rect, scale: f32) -> Rect {
    Rect::from_center_size(uv.center(), uv.size() / scale.max(1.0))
}

/// UV rect for the backdrop: full image when still, `1.18x` zoom + Lissajous pan when drifting.
pub fn drift_uv(bg_time: f64, speed: f32, drifting: bool) -> Rect {
    if !drifting {
        return Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    }
    let phase = bg_time * 0.45;
    let half = 0.5 / DRIFT_ZOOM;
    let amp = (DRIFT_UV * speed).min(0.5 - half);
    let c = pos2(
        0.5 + amp * (phase.sin() as f32),
        0.5 + amp * ((phase * 0.8 + 1.0).cos() as f32),
    );
    Rect::from_min_max(
        Pos2::new(c.x - half, c.y - half),
        Pos2::new(c.x + half, c.y + half),
    )
}

fn paint_layer(painter: &egui::Painter, rect: Rect, layer: BackdropLayer, uv: Rect, alpha: f32) {
    let a = alpha.clamp(0.0, 1.0);
    if a <= 0.001 {
        return;
    }
    let surf = unorm_tint(layer.surface, a);
    painter.rect_filled(rect, egui::CornerRadius::ZERO, surf);
    if let Some(tex) = layer.tex {
        let img_alpha = (layer.cover_alpha * a).clamp(0.0, 1.0);
        if img_alpha > 0.001 {
            painter.image(tex, rect, uv, unorm_white(img_alpha));
        }
        if layer.scrim.a() > 0 {
            let scrim = unorm_tint(layer.scrim, (f32::from(layer.scrim.a()) / 255.0) * a);
            painter.rect_filled(rect, egui::CornerRadius::ZERO, scrim);
        }
    }
}

/// Paints the dual-texture crossfading backdrop + readability scrims over `rect`.
pub fn paint_backdrop_frame(painter: &egui::Painter, rect: Rect, frame: BackdropFrame, uv: Rect) {
    if let Some(prev) = frame.prev {
        paint_layer(painter, rect, prev, uv, 1.0);
        paint_layer(painter, rect, frame.cur, uv, frame.blend);
    } else {
        paint_layer(painter, rect, frame.cur, uv, 1.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::artwork::downscale_backdrop;

    fn cover(rgb: [u8; 3]) -> ColorImage {
        let mut img = ColorImage::new([128, 128], Color32::BLACK);
        for (i, p) in img.pixels.iter_mut().enumerate() {
            *p = Color32::from_rgb(
                rgb[0].saturating_sub((i % 32) as u8),
                rgb[1],
                rgb[2],
            );
        }
        img
    }

    #[test]
    fn kawarp_tints_dark_pixels_toward_dimmed_accent_and_blurs_64x64() {
        let tint = kawarp_tint_target(Color32::from_rgb(250, 240, 40));
        let luma = 0.299 * tint[0] + 0.587 * tint[1] + 0.114 * tint[2];
        assert!((luma - BACKDROP_TINT_LUMA).abs() < 0.5, "tint luma clamped to 110, got {luma}");
        let mut px = vec![[0.0_f32; 3], [255.0; 3]];
        kawarp_tint(&mut px, tint, 1.0);
        assert!((px[0][0] - tint[0] * BACKDROP_TINT).abs() < 0.01, "black pulled by exactly TINT");
        assert_eq!(px[1], [255.0; 3], "bright pixels untouched");
        let out = blur_saturate_backdrop_tinted(
            &ColorImage::new([BACKDROP_DIM; 2], Color32::BLACK),
            1.0,
            1.0,
            0.0,
            false,
            Some(Color32::from_rgb(220, 30, 40)),
        );
        assert_eq!(out.size, [64, 64]);
        assert!(out.pixels[0].r() > 40 && out.pixels[0].r() > out.pixels[0].b(), "black cover gains accent tint");
    }

    #[test]
    fn backdrop_crossfade_is_1_5s_ease_in_out_and_completes() {
        use crate::ui::classic::preset::BACKDROP_CROSSFADE_SECS;
        use crate::ui::color::ease_in_out_cubic;
        assert_eq!(BACKDROP_CROSSFADE_SECS, 1.5);
        assert_eq!(ease_in_out_cubic(0.0), 0.0);
        assert_eq!(ease_in_out_cubic(1.0), 1.0);
        assert!((ease_in_out_cubic(0.5) - 0.5).abs() < 1e-6);
        assert!(ease_in_out_cubic(0.25) < 0.25 && ease_in_out_cubic(0.75) > 0.75);
        let ctx = egui::Context::default();
        let mut bd = CoverBackdrop::new("t");
        let step = |bd: &mut CoverBackdrop, c: Color32, now: f64| {
            bd.step(&ctx, PresetId::AppleMusicRefine, false, None, None, None, 1.0, false, c, Color32::TRANSPARENT, 1.0, now, BACKDROP_CROSSFADE_SECS)
        };
        step(&mut bd, Color32::WHITE, 0.0);
        assert!(step(&mut bd, Color32::BLACK, 1.0).animating);
        let mid = step(&mut bd, Color32::BLACK, 1.75);
        assert!(mid.animating && mid.blend > 0.4 && mid.blend < 0.6, "{}", mid.blend);
        let done = step(&mut bd, Color32::BLACK, 2.5);
        assert!(!done.animating && done.blend == 1.0, "halts repaints at 1.0");
    }

    #[test]
    fn readable_dim_soft_knee_and_np_scrim() {
        assert_eq!(readable_dim(0.0), 1.0);
        assert_eq!(readable_dim(0.2), 1.0);
        assert_eq!(readable_dim(f32::NAN), 1.0);
        for shown in [0.25_f32, 0.5, 0.8, 1.0] {
            let eased = readable_dim(shown) * shown;
            assert!(eased > 0.2 && eased < 0.3, "{shown} eased to {eased}");
        }
        assert_eq!(np_scrim_alpha(1.0, 0.1, true, 1.0), 0.0, "Better-YTM dark cover: no scrim");
        let a = np_scrim_alpha(0.57, 0.1, true, 1.0);
        assert!((a - 0.43).abs() < 1e-4);
        assert!(np_scrim_alpha(1.0, 0.9, true, 1.0) > 0.6, "bright cover eased down");
    }
    #[test]
    fn blur_is_64x64_deterministic_and_dims_overly_bright_covers() {
        let small = downscale_backdrop(&cover([250, 250, 250]));
        assert_eq!(small.size, [64, 64]);
        let dimmed = blur_saturate_backdrop(&small, 1.0, true);
        let raw = blur_saturate_backdrop(&small, 1.0, false);
        assert!(dimmed.pixels[0].r() < raw.pixels[0].r());
        assert_eq!(dimmed.pixels, blur_saturate_backdrop(&small, 1.0, true).pixels);
    }

    #[test]
    fn dual_texture_backdrop_crossfades_on_first_track_track_switch_and_preset_switch_and_stops_idle() {
        let ctx = egui::Context::default();
        let small_a = downscale_backdrop(&cover([220, 60, 80]));
        let small_b = downscale_backdrop(&cover([40, 140, 240]));
        let mut bd = CoverBackdrop::new("test");
        let scrim = Color32::from_black_alpha(180);

        // Idle start (no cover yet): not animating.
        let f0 = bd.step(
            &ctx,
            PresetId::Clarity,
            true,
            None,
            None,
            None,
            1.5,
            true,
            Color32::BLACK,
            scrim,
            1.0,
            0.0,
            1.0,
        );
        assert!(!f0.animating);
        assert_eq!(f0.blend, 1.0);

        // First track loads: starts 0.0 -> 1.0 fade!
        let f1 = bd.step(
            &ctx,
            PresetId::Clarity,
            true,
            Some("a"),
            Some(&small_a),
            None,
            1.5,
            true,
            Color32::BLACK,
            scrim,
            1.0,
            1.0,
            1.0,
        );
        assert!(f1.animating);
        assert!(f1.prev.is_some());
        assert_eq!(f1.blend, 0.0);

        // Settles at t >= 1.0 -> stops animating (0% idle CPU).
        let f2 = bd.step(
            &ctx,
            PresetId::Clarity,
            true,
            Some("a"),
            Some(&small_a),
            None,
            1.5,
            true,
            Color32::BLACK,
            scrim,
            1.0,
            2.05,
            1.0,
        );
        assert!(!f2.animating);
        assert_eq!(f2.blend, 1.0);
        assert!(f2.prev.is_none());

        // Track switch: ping-pongs to second texture so prev_tex != cur_tex during fade.
        let f3 = bd.step(
            &ctx,
            PresetId::Clarity,
            true,
            Some("b"),
            Some(&small_b),
            None,
            1.5,
            true,
            Color32::BLACK,
            scrim,
            1.0,
            3.0,
            1.0,
        );
        assert!(f3.animating);
        let prev_tex = f3.prev.expect("prev layer").tex.expect("prev tex");
        let cur_tex = f3.cur.tex.expect("cur tex");
        assert_ne!(prev_tex, cur_tex, "dual ping-pong textures must stay distinct during crossfade");

        // Preset switch while track is settled: triggers crossfade too.
        let _ = bd.step(
            &ctx,
            PresetId::Clarity,
            true,
            Some("b"),
            Some(&small_b),
            None,
            1.5,
            true,
            Color32::BLACK,
            scrim,
            1.0,
            4.5,
            1.0,
        );
        let f4 = bd.step(
            &ctx,
            PresetId::AppleMusicRefine,
            true,
            Some("b"),
            Some(&small_b),
            None,
            0.5,
            true,
            Color32::BLACK,
            scrim,
            0.45,
            5.0,
            1.0,
        );
        assert!(f4.animating);
        let f5 = bd.step(
            &ctx,
            PresetId::AppleMusicRefine,
            true,
            Some("b"),
            Some(&small_b),
            None,
            0.5,
            true,
            Color32::BLACK,
            scrim,
            0.45,
            6.1,
            1.0,
        );
        assert!(!f5.animating);
    }

    #[test]
    fn apple_music_refine_outer_backdrop_paints_cover_without_double_dimming() {
        let ctx = egui::Context::default();
        let small = crate::ui::artwork::downscale_backdrop(&cover([220, 90, 90]));
        let mut bd = CoverBackdrop::new("amr_page");
        let page_scrim = unorm_tint(Color32::BLACK, 0.55);

        let frame = bd.step(
            &ctx,
            PresetId::AppleMusicRefine,
            true,
            Some("amr_cover"),
            Some(&small),
            None,
            0.5,
            true,
            Color32::BLACK,
            page_scrim,
            0.45,
            0.0,
            0.0,
        );
        assert_eq!(frame.cur.cover_alpha, 0.45);
        assert_eq!(frame.cur.scrim, Color32::TRANSPARENT);
        assert!(frame.cur.tex.is_some());

        let screen = Rect::from_min_size(Pos2::ZERO, egui::vec2(1280.0, 720.0));
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                let painter = ctx.layer_painter(egui::LayerId::background());
                paint_backdrop_frame(&painter, screen, frame, drift_uv(0.0, 0.0, false));
            },
        );
        let rect_fills: Vec<Color32> = out
            .shapes
            .iter()
            .filter_map(|cs| match &cs.shape {
                egui::Shape::Rect(r) if r.rect == screen => Some(r.fill),
                _ => None,
            })
            .collect();
        assert_eq!(rect_fills, vec![Color32::BLACK], "only base surface, no double-dim scrim");
        assert!(out.shapes.iter().any(|cs| match &cs.shape {
            egui::Shape::Mesh(m) => {
                m.texture_id == frame.cur.tex.unwrap()
                    && m.vertices.iter().all(|v| v.color == unorm_white(0.45))
            }
            _ => false,
        }));

        // Now Playing (cover_alpha == 1.0) still keeps its np_dim scrim.
        let np_frame = bd.step(
            &ctx,
            PresetId::AppleMusicRefine,
            true,
            Some("amr_cover"),
            Some(&small),
            None,
            1.6,
            true,
            Color32::BLACK,
            unorm_tint(Color32::BLACK, 0.57),
            1.0,
            1.0,
            0.0,
        );
        assert_ne!(np_frame.cur.scrim, Color32::TRANSPARENT);
    }

    #[test]
    fn spicy_tinted_backdrop_lifts_dark_pixels_with_vivid_accent() {
        let dark = downscale_backdrop(&cover([20, 20, 24]));
        let untinted = blur_saturate_backdrop_tinted(&dark, 3.0, 1.0, 0.0, true, None);
        let tinted = blur_saturate_backdrop_tinted(&dark, 3.0, 1.0, 0.0, true, Some(Color32::from_rgb(20, 210, 245)));
        let p_u = untinted.pixels[0];
        let p_t = tinted.pixels[0];
        assert!(p_t.b() > p_u.b() + 20, "expected vivid cyan lift, got {p_t:?} vs {p_u:?}");
        assert!(is_vivid_color(p_t));
    }

    #[test]
    fn luma_floor_lifts_black_covers_only_when_set() {
        let small = downscale_backdrop(&cover([0, 0, 0]));
        let off = blur_saturate_backdrop_tinted(&small, 1.0, 1.0, 0.0, false, None).pixels[0];
        let on = blur_saturate_backdrop_tinted(&small, 1.0, 1.0, STATIC_LUMA_FLOOR, false, None).pixels[0];
        assert_eq!(off, Color32::BLACK);
        assert!(on.r() >= 55 && on.g() >= 55 && on.b() >= 55, "{on:?}");
    }

    #[test]
    fn zoom_and_contrast_bake() {
        assert_eq!(zoom_uv(Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), 1.6).size(), egui::vec2(0.625, 0.625));
        let small = downscale_backdrop(&cover([200, 60, 60]));
        let flat = blur_saturate_backdrop_tinted(&small, 1.0, 1.0, 0.0, false, None).pixels[0];
        let hard = blur_saturate_backdrop_tinted(&small, 1.0, 1.3, 0.0, false, None).pixels[0];
        assert!(hard.r() > flat.r() && hard.g() < flat.g());
    }

    #[test]
    fn drift_uv_stays_inside_image_and_moves() {
        let a = drift_uv(0.0, 1.0, true);
        let b = drift_uv(3.0, 1.0, true);
        assert_ne!(a, b);
        for p in [0.0, 1.0, 2.0, 3.0, 4.0, 5.0] {
            let r = drift_uv(p, 2.0, true);
            assert!(r.min.x >= 0.0 && r.min.y >= 0.0 && r.max.x <= 1.0 && r.max.y <= 1.0);
        }
        assert_eq!(drift_uv(1.0, 1.0, false).size(), egui::vec2(1.0, 1.0));
    }

    #[test]
    fn bg_time_advances_monotonically_without_wrap_jump() {
        let mut t = 0.0_f64;
        let dt = 1.0 / 60.0;
        let mut prev_uv = drift_uv(t, 1.5, true);
        for _ in 0..3000 {
            let next = advance_bg_time(&mut t, dt, 1.5, true);
            assert!(next > 0.0);
            let cur_uv = drift_uv(t, 1.5, true);
            let step_dx = (cur_uv.min.x - prev_uv.min.x).abs();
            let step_dy = (cur_uv.min.y - prev_uv.min.y).abs();
            assert!(
                step_dx < 0.005 && step_dy < 0.005,
                "unexpected UV jump at t={t}: dx={step_dx}, dy={step_dy}"
            );
            prev_uv = cur_uv;
        }
        assert!((t - 50.0 * 1.5).abs() < 1e-6);

        let frozen = advance_bg_time(&mut t, 0.1, 1.5, false);
        assert_eq!(frozen, t);

        let far_a = drift_uv(10_000.0, 1.0, true);
        let far_b = drift_uv(10_000.0 + dt, 1.0, true);
        assert!((far_b.min.x - far_a.min.x).abs() < 0.002);
        assert!((far_b.min.y - far_a.min.y).abs() < 0.002);
    }

    #[test]
    fn set_light_snaps_instantly_even_mid_crossfade_while_track_change_fades() {
        use crate::ui::classic::preset::BACKDROP_CROSSFADE_SECS;
        use crate::ui::color::unorm_black;

        let ctx = egui::Context::default();
        let small_a = downscale_backdrop(&cover([220, 60, 80]));
        let small_b = downscale_backdrop(&cover([40, 140, 240]));
        let mut bd = CoverBackdrop::new("light_snap");
        let scrim = unorm_black(0.65);

        bd.set_light(false);
        let f0 = bd.step(
            &ctx,
            PresetId::AppleMusicRefine,
            true,
            Some("a"),
            Some(&small_a),
            None,
            0.5,
            true,
            Color32::from_rgb(0x0C, 0x0A, 0x0E),
            scrim,
            0.45,
            0.0,
            BACKDROP_CROSSFADE_SECS,
        );
        assert_eq!(f0.blend, 1.0);
        assert!(!f0.animating);

        // Track change within the same mode starts a 1.5s crossfade.
        bd.set_light(false);
        let f_mid = bd.step(
            &ctx,
            PresetId::AppleMusicRefine,
            true,
            Some("b"),
            Some(&small_b),
            None,
            0.5,
            true,
            Color32::from_rgb(0x0C, 0x0A, 0x0E),
            scrim,
            0.45,
            1.0,
            BACKDROP_CROSSFADE_SECS,
        );
        assert!(f_mid.animating);
        assert!(f_mid.prev.is_some());

        // Mid-crossfade Light flip snaps immediately with no prev layer.
        bd.set_light(true);
        let f_light = bd.step(
            &ctx,
            PresetId::AppleMusicRefine,
            false,
            Some("b"),
            Some(&small_b),
            None,
            0.5,
            true,
            Color32::from_rgb(0xF6, 0xF4, 0xF8),
            Color32::TRANSPARENT,
            1.0,
            1.2,
            BACKDROP_CROSSFADE_SECS,
        );
        assert_eq!(f_light.blend, 1.0);
        assert!(!f_light.animating);
        assert!(f_light.prev.is_none());

        // Flipping back to Dark also snaps immediately.
        bd.set_light(false);
        let f_dark = bd.step(
            &ctx,
            PresetId::AppleMusicRefine,
            true,
            Some("b"),
            Some(&small_b),
            None,
            0.5,
            true,
            Color32::from_rgb(0x0C, 0x0A, 0x0E),
            scrim,
            0.45,
            2.0,
            BACKDROP_CROSSFADE_SECS,
        );
        assert_eq!(f_dark.blend, 1.0);
        assert!(!f_dark.animating);
        assert!(f_dark.prev.is_none());
    }
}
