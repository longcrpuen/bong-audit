//! Offscreen static texture cache for the procedural M3E backdrop with GPU crossfade
//! and hybrid 144Hz live vector morph transitions (strict overscan `>= 1.0`).

use bong::config::{M3eBackdropPreset, PlayerSurfaceBgMode};
use egui::{
    Color32, ColorImage, Context, Painter, Pos2, Rect, TextureHandle, TextureId, TextureOptions,
    Vec2, pos2, vec2,
};

use crate::ui::color::{mix_rgb, unorm_tint};
use crate::ui::m3e::color::M3ePalette;
use crate::ui::m3e::shapes;

const QUANT_STEP_PX: f32 = 32.0;
const MIN_TEX_DIM: usize = 64;
const MAX_TEX_DIM: usize = 960;
const SUB_SCANLINES: usize = 4;
const CROSSFADE_SECS: f32 = 0.30;
const VECTOR_MORPH_SECS: f32 = 0.50;
const CROSSFADE_PREV_OVERSCAN: f32 = 0.02;
const CROSSFADE_CURR_OVERSCAN: f32 = 0.03;

/// Expands `rect` around its center with a strict overscan floor (`scale >= 1.0`) so
/// backdrop transitions never shrink inside the viewport and expose old edges.
#[inline]
pub fn overscan_rect(rect: Rect, scale: f32) -> Rect {
    let s = if scale.is_finite() { scale.max(1.0) } else { 1.0 };
    Rect::from_center_size(rect.center(), rect.size() * s)
}

/// Logical backdrop surface kind cached inside `M3eBackdropCache`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BackdropSourceMode {
    #[default]
    AppBackdrop,
    AlbumArtTonal,
    SolidSurface,
}

/// Transition animation selected when the backdrop cache key changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BackdropTransitionKind {
    #[default]
    Crossfade,
    VectorMorph,
}

/// Active live polygon morph between two backdrop seeds prior to baking into the 1-quad texture.
#[derive(Debug, Clone, Copy)]
struct VectorMorphState {
    from_seed: u64,
    to_seed: u64,
    t: f32,
    source_mode: BackdropSourceMode,
    overlay_tint_a: u8,
}

/// Cache key uniquely identifying the rasterized static M3E backdrop texture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BackdropTextureKey {
    pub tex_w: usize,
    pub tex_h: usize,
    pub preset: M3eBackdropPreset,
    pub seed: u64,
    pub is_dark: bool,
    pub palette_hash: u64,
    pub source_mode: BackdropSourceMode,
    pub overlay_tint_a: u8,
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
    let tw = (qw * scale)
        .round()
        .clamp(MIN_TEX_DIM as f32, MAX_TEX_DIM as f32) as usize;
    let th = (qh * scale)
        .round()
        .clamp(MIN_TEX_DIM as f32, MAX_TEX_DIM as f32) as usize;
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
    Color32::from_rgb(
        ch(dst.r(), src.r()),
        ch(dst.g(), src.g()),
        ch(dst.b(), src.b()),
    )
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
                        pixels[row_base + x] =
                            blend_over_opaque(dst, opaque_src, c as f32 * inv_sub);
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
    let mut pixels =
        vec![Color32::from_rgb(base_col.r(), base_col.g(), base_col.b()); tex_w * tex_h];
    for layer in &layers {
        fill_polygon_aa(&mut pixels, tex_w, tex_h, &layer.points, layer.color);
    }
    ColorImage {
        size: [tex_w, tex_h],
        pixels,
    }
}

fn rasterize_backdrop_source(
    tex_w: usize,
    tex_h: usize,
    palette: &M3ePalette,
    seed: u64,
    source_mode: BackdropSourceMode,
    overlay_tint_a: u8,
) -> ColorImage {
    match source_mode {
        BackdropSourceMode::SolidSurface => {
            let col = Color32::from_rgb(palette.surface.r(), palette.surface.g(), palette.surface.b());
            ColorImage {
                size: [tex_w.max(1), tex_h.max(1)],
                pixels: vec![col; tex_w.max(1) * tex_h.max(1)],
            }
        }
        BackdropSourceMode::AppBackdrop | BackdropSourceMode::AlbumArtTonal => {
            let mut img = rasterize_opaque_backdrop(tex_w, tex_h, palette, seed);
            if overlay_tint_a > 0 {
                let mix_t = f32::from(overlay_tint_a) / 255.0;
                let tint = palette.surface;
                for px in &mut img.pixels {
                    *px = mix_rgb(*px, tint, mix_t);
                }
            }
            img
        }
    }
}

/// GPU texture cache for the static procedural M3E backdrop with smooth `prev -> curr` transitions.
pub struct M3eBackdropCache {
    key: Option<BackdropTextureKey>,
    texture: Option<TextureHandle>,
    prev_texture: Option<TextureHandle>,
    crossfade_t: f32,
    transition_duration: f32,
    transition_kind: BackdropTransitionKind,
    vector_morph: Option<VectorMorphState>,
    tex_gen: u64,
    hits: u64,
    misses: u64,
}

impl Default for M3eBackdropCache {
    fn default() -> Self {
        Self {
            key: None,
            texture: None,
            prev_texture: None,
            crossfade_t: 1.0,
            transition_duration: CROSSFADE_SECS,
            transition_kind: BackdropTransitionKind::Crossfade,
            vector_morph: None,
            tex_gen: 0,
            hits: 0,
            misses: 0,
        }
    }
}

impl M3eBackdropCache {
    #[cfg(test)]
    pub fn ensure_texture(
        &mut self,
        ctx: &Context,
        viewport_size: Vec2,
        palette: &M3ePalette,
        preset: M3eBackdropPreset,
        seed: u64,
    ) -> Option<TextureId> {
        self.ensure_texture_ex(
            ctx,
            viewport_size,
            palette,
            preset,
            seed,
            BackdropSourceMode::AppBackdrop,
            0,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn ensure_texture_ex(
        &mut self,
        ctx: &Context,
        viewport_size: Vec2,
        palette: &M3ePalette,
        preset: M3eBackdropPreset,
        seed: u64,
        source_mode: BackdropSourceMode,
        overlay_tint_a: u8,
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
            seed,
            is_dark,
            palette_hash,
            source_mode,
            overlay_tint_a,
        };
        if self.key == Some(next_key) {
            if let Some(ref tex) = self.texture {
                self.hits += 1;
                return Some(tex.id());
            }
        }

        let prev_key = self.key;
        let size_only_change = prev_key.is_some_and(|pk| {
            pk.preset == next_key.preset
                && pk.seed == next_key.seed
                && pk.is_dark == next_key.is_dark
                && pk.palette_hash == next_key.palette_hash
                && pk.source_mode == next_key.source_mode
                && pk.overlay_tint_a == next_key.overlay_tint_a
                && (pk.tex_w != next_key.tex_w || pk.tex_h != next_key.tex_h)
        });
        let (tex_w_r, tex_h_r) = if source_mode == BackdropSourceMode::SolidSurface {
            (8, 8)
        } else {
            (tex_w, tex_h)
        };
        let image = rasterize_backdrop_source(
            tex_w_r,
            tex_h_r,
            palette,
            seed,
            source_mode,
            overlay_tint_a,
        );
        self.tex_gen = self.tex_gen.wrapping_add(1);
        let tex_name = if self.tex_gen & 1 == 0 {
            "m3e_static_backdrop_a"
        } else {
            "m3e_static_backdrop_b"
        };
        let handle = ctx.load_texture(tex_name, image, TextureOptions::LINEAR);
        let id = handle.id();

        if let Some(pk) = prev_key {
            if size_only_change {
                self.prev_texture = None;
                self.vector_morph = None;
                self.crossfade_t = 1.0;
            } else {
                self.prev_texture = self.texture.take();
                self.crossfade_t = 0.0;
                self.transition_kind = BackdropTransitionKind::Crossfade;
                self.transition_duration = CROSSFADE_SECS;
                if pk.seed != next_key.seed
                    && pk.source_mode == next_key.source_mode
                    && source_mode != BackdropSourceMode::SolidSurface
                {
                    self.vector_morph = Some(VectorMorphState {
                        from_seed: pk.seed,
                        to_seed: next_key.seed,
                        t: 0.0,
                        source_mode,
                        overlay_tint_a,
                    });
                    self.transition_kind = BackdropTransitionKind::VectorMorph;
                    self.transition_duration = VECTOR_MORPH_SECS;
                }
            }
        }
        self.key = Some(next_key);
        self.texture = Some(handle);
        self.misses += 1;
        Some(id)
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_source_with_hybrid_morph(
        &mut self,
        ctx: &Context,
        painter: &Painter,
        rect: Rect,
        clip_rect: Rect,
        palette: &M3ePalette,
        preset: M3eBackdropPreset,
        seed: u64,
        source_mode: BackdropSourceMode,
        overlay_tint_a: u8,
        zoom_scale: f32,
        dt: f32,
    ) -> bool {
        if rect.width() <= 1.0 || rect.height() <= 1.0 {
            return false;
        }
        let draw_rect = overscan_rect(rect, zoom_scale);
        let (is_dark, palette_hash) = shapes::hash_backdrop_palette(palette);
        let can_vector_morph = source_mode != BackdropSourceMode::SolidSurface;

        if can_vector_morph {
            if let Some(ref mut morph) = self.vector_morph {
                if morph.source_mode == source_mode && morph.overlay_tint_a == overlay_tint_a {
                    if morph.to_seed != seed {
                        morph.from_seed = morph.to_seed;
                        morph.to_seed = seed;
                        morph.t = 0.0;
                    }
                    morph.t = (morph.t + dt.clamp(0.0, 0.1) / VECTOR_MORPH_SECS).min(1.0);
                    let morph_t = morph.t;
                    let from_seed = morph.from_seed;
                    let to_seed = morph.to_seed;
                    if morph_t < 1.0 {
                        shapes::paint_morphed_opaque_hct_backdrop(
                            painter,
                            draw_rect,
                            clip_rect,
                            palette,
                            from_seed,
                            to_seed,
                            morph_t,
                            overlay_tint_a,
                        );
                        self.transition_kind = BackdropTransitionKind::VectorMorph;
                        self.crossfade_t = morph_t;
                        ctx.request_repaint();
                        return true;
                    }
                    // Settled: bake the single final texture and clear live morph state.
                    self.transition_kind = BackdropTransitionKind::VectorMorph;
                    let _ = self.ensure_texture_ex(
                        ctx,
                        rect.size(),
                        palette,
                        preset,
                        to_seed,
                        source_mode,
                        overlay_tint_a,
                    );
                    self.prev_texture = None;
                    self.crossfade_t = 1.0;
                    self.vector_morph = None;
                    return self.paint_current_with_transition(ctx, painter, draw_rect, clip_rect, dt);
                } else {
                    self.vector_morph = None;
                }
            } else if let Some(pk) = self.key {
                let seed_only_change = pk.seed != seed
                    && pk.source_mode == source_mode
                    && pk.overlay_tint_a == overlay_tint_a
                    && pk.is_dark == is_dark
                    && pk.palette_hash == palette_hash;
                if seed_only_change {
                    let first_t = (dt.clamp(0.0, 0.1) / VECTOR_MORPH_SECS).min(1.0);
                    self.vector_morph = Some(VectorMorphState {
                        from_seed: pk.seed,
                        to_seed: seed,
                        t: first_t,
                        source_mode,
                        overlay_tint_a,
                    });
                    self.prev_texture = None;
                    self.transition_kind = BackdropTransitionKind::VectorMorph;
                    self.transition_duration = VECTOR_MORPH_SECS;
                    self.crossfade_t = first_t;
                    if first_t < 1.0 {
                        shapes::paint_morphed_opaque_hct_backdrop(
                            painter,
                            draw_rect,
                            clip_rect,
                            palette,
                            pk.seed,
                            seed,
                            first_t,
                            overlay_tint_a,
                        );
                        ctx.request_repaint();
                        return true;
                    }
                    self.vector_morph = None;
                }
            }
        }

        if self
            .ensure_texture_ex(
                ctx,
                rect.size(),
                palette,
                preset,
                seed,
                source_mode,
                overlay_tint_a,
            )
            .is_some()
        {
            self.paint_current_with_transition(ctx, painter, draw_rect, clip_rect, dt)
        } else {
            false
        }
    }

    fn paint_current_with_transition(
        &mut self,
        ctx: &Context,
        painter: &Painter,
        rect: Rect,
        clip_rect: Rect,
        dt: f32,
    ) -> bool {
        let Some(curr_id) = self.texture.as_ref().map(TextureHandle::id) else {
            return false;
        };
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        let clipped = painter.with_clip_rect(clip_rect.intersect(painter.clip_rect()));

        if self.crossfade_t < 1.0 {
            if let Some(prev_id) = self.prev_texture.as_ref().map(TextureHandle::id) {
                let dur = self.transition_duration.max(0.05);
                self.crossfade_t = (self.crossfade_t + dt.clamp(0.0, 0.1) / dur).min(1.0);
                let inv = 1.0 - self.crossfade_t;
                let e = 1.0 - inv * inv * inv;
                let prev_rect = overscan_rect(rect, 1.0 + CROSSFADE_PREV_OVERSCAN * e);
                let curr_rect = overscan_rect(rect, 1.0 + CROSSFADE_CURR_OVERSCAN * (1.0 - e));
                clipped.image(prev_id, prev_rect, uv, Color32::WHITE);
                clipped.image(curr_id, curr_rect, uv, unorm_tint(Color32::WHITE, e));
                if self.crossfade_t >= 1.0 {
                    self.prev_texture = None;
                    return false;
                }
                ctx.request_repaint();
                return true;
            }
            self.crossfade_t = 1.0;
        }
        clipped.image(curr_id, overscan_rect(rect, 1.0), uv, Color32::WHITE);
        false
    }

    /// Paints the main procedural backdrop at steady-state `1.0`, returning `true` while animating.
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub fn paint(
        &mut self,
        ctx: &Context,
        painter: &Painter,
        rect: Rect,
        palette: &M3ePalette,
        preset: M3eBackdropPreset,
        seed: u64,
        dt: f32,
    ) -> bool {
        self.paint_scaled(ctx, painter, rect, palette, preset, seed, 1.0, dt)
    }

    /// Paints the main procedural backdrop with strict overscan (`zoom_scale.max(1.0)`).
    #[allow(clippy::too_many_arguments)]
    pub fn paint_scaled(
        &mut self,
        ctx: &Context,
        painter: &Painter,
        rect: Rect,
        palette: &M3ePalette,
        preset: M3eBackdropPreset,
        seed: u64,
        zoom_scale: f32,
        dt: f32,
    ) -> bool {
        self.paint_source_with_hybrid_morph(
            ctx,
            painter,
            rect,
            rect,
            palette,
            preset,
            seed,
            BackdropSourceMode::AppBackdrop,
            0,
            zoom_scale,
            dt,
        )
    }

    /// Paints the Focus View background surface with smooth crossfade, vector morph, and overscan.
    #[allow(clippy::too_many_arguments)]
    pub fn paint_focus_surface(
        &mut self,
        ctx: &Context,
        painter: &Painter,
        full_rect: Rect,
        clip_rect: Rect,
        palette: &M3ePalette,
        bg_mode: PlayerSurfaceBgMode,
        preset: M3eBackdropPreset,
        seed: u64,
        is_dark: bool,
        zoom_scale: f32,
        dt: f32,
    ) -> bool {
        let (source_mode, effective_seed, overlay_tint_a) = match bg_mode {
            PlayerSurfaceBgMode::Theme => (BackdropSourceMode::SolidSurface, 0, 0),
            PlayerSurfaceBgMode::AppBackdrop => (
                BackdropSourceMode::AppBackdrop,
                seed,
                ((if is_dark { 0.30_f32 } else { 0.24_f32 }) * 255.0).round() as u8,
            ),
            PlayerSurfaceBgMode::AlbumArtTonal => (
                BackdropSourceMode::AlbumArtTonal,
                super::decor_system::album_art_backdrop_seed(palette, false),
                0,
            ),
        };
        self.paint_source_with_hybrid_morph(
            ctx,
            painter,
            full_rect,
            clip_rect,
            palette,
            preset,
            effective_seed,
            source_mode,
            overlay_tint_a,
            zoom_scale,
            dt,
        )
    }

    #[cfg(test)]
    pub fn cache_stats(&self) -> (u64, u64) {
        (self.hits, self.misses)
    }

    #[cfg(test)]
    pub fn transition_state(&self) -> (f32, BackdropTransitionKind, bool) {
        (
            self.crossfade_t,
            self.transition_kind,
            self.prev_texture.is_some() || self.vector_morph.is_some(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::m3e::color::{DEFAULT_M3E_SEED, M3eColorScheme, M3eContrast, generate_palette};

    #[test]
    fn overscan_rect_never_shrinks_below_one() {
        let r = Rect::from_min_size(pos2(10.0, 20.0), vec2(400.0, 200.0));
        for scale in [-1.0, 0.0, 0.5, 0.975, 1.0, f32::NAN] {
            let out = overscan_rect(r, scale);
            assert_eq!(out, r, "scale={scale} must clamp strictly to >= 1.0");
        }
        let zoomed = overscan_rect(r, 1.06);
        assert!((zoomed.width() - r.width() * 1.06).abs() < 0.01);
        assert!((zoomed.height() - r.height() * 1.06).abs() < 0.01);
        assert!((zoomed.center() - r.center()).length() < 0.01);
    }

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

        let id1 = cache
            .ensure_texture(&ctx, vec2(1280.0, 720.0), &pal_a, preset, 0)
            .unwrap();
        assert_eq!(cache.cache_stats(), (0, 1));
        assert_eq!(cache.transition_state().0, 1.0);

        let id2 = cache
            .ensure_texture(&ctx, vec2(1280.0, 720.0), &pal_a, preset, 0)
            .unwrap();
        assert_eq!(id1, id2);
        assert_eq!(cache.cache_stats(), (1, 1));

        let _ = cache
            .ensure_texture(&ctx, vec2(1280.0, 720.0), &pal_b, preset, 0)
            .unwrap();
        assert_eq!(cache.cache_stats(), (1, 2));
        let (t, kind, has_prev) = cache.transition_state();
        assert_eq!(t, 0.0);
        assert_eq!(kind, BackdropTransitionKind::Crossfade);
        assert!(has_prev);

        let _ = cache
            .ensure_texture(&ctx, vec2(1280.0, 720.0), &pal_b, preset, 42)
            .unwrap();
        assert_eq!(cache.cache_stats(), (1, 3));
        let (t, kind, has_prev) = cache.transition_state();
        assert_eq!(t, 0.0);
        assert_eq!(kind, BackdropTransitionKind::VectorMorph);
        assert!(has_prev);

        let _ = cache
            .ensure_texture(&ctx, vec2(1024.0, 640.0), &pal_b, preset, 42)
            .unwrap();
        assert_eq!(cache.cache_stats(), (1, 4));
        let (t, _, has_prev) = cache.transition_state();
        assert_eq!(t, 1.0);
        assert!(!has_prev);
    }

    #[test]
    fn backdrop_crossfade_and_vector_morph_settle_to_one_quad_cache() {
        let ctx = Context::default();
        let mut cache = M3eBackdropCache::default();
        let pal_a = generate_palette(
            DEFAULT_M3E_SEED,
            M3eColorScheme::Expressive,
            M3eContrast::Standard,
            true,
        );
        let pal_b = generate_palette(
            [120, 180, 230],
            M3eColorScheme::TonalSpot,
            M3eContrast::Standard,
            true,
        );
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(640.0, 360.0));
        let preset = M3eBackdropPreset::Editorial;

        let step = |cache: &mut M3eBackdropCache, pal: &M3ePalette, seed: u64, dt: f32| {
            let mut needs_repaint = false;
            let out = ctx.run(egui::RawInput::default(), |ctx| {
                let painter = ctx.layer_painter(egui::LayerId::background());
                needs_repaint = cache.paint(ctx, &painter, rect, pal, preset, seed, dt);
            });
            (needs_repaint, out)
        };

        // Initial frame bakes 1-quad texture with zero repaint.
        let (rep, out0) = step(&mut cache, &pal_a, 1, 0.016);
        assert!(!rep);
        assert_eq!(cache.cache_stats(), (0, 1));
        assert!(out0.shapes.iter().any(|s| matches!(s.shape, egui::Shape::Mesh(_))));

        // Palette change runs Crossfade strictly at >= 1.0 overscan and settles cleanly.
        let (rep, out_cf) = step(&mut cache, &pal_b, 1, 0.05);
        assert!(rep);
        assert_eq!(cache.transition_state().1, BackdropTransitionKind::Crossfade);
        for cs in &out_cf.shapes {
            if let egui::Shape::Mesh(m) = &cs.shape {
                assert!(
                    cs.clip_rect.right() <= rect.right() + 0.5
                        && cs.clip_rect.bottom() <= rect.bottom() + 0.5
                        && cs.clip_rect.left() >= rect.left() - 0.5
                        && cs.clip_rect.top() >= rect.top() - 0.5,
                    "crossfade clip_rect must match rect: {:?}",
                    cs.clip_rect
                );
                let (mut min_x, mut min_y, mut max_x, mut max_y) =
                    (f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
                for v in &m.vertices {
                    min_x = min_x.min(v.pos.x);
                    min_y = min_y.min(v.pos.y);
                    max_x = max_x.max(v.pos.x);
                    max_y = max_y.max(v.pos.y);
                }
                assert!(
                    min_x <= rect.left() + 0.5
                        && min_y <= rect.top() + 0.5
                        && max_x >= rect.right() - 0.5
                        && max_y >= rect.bottom() - 0.5,
                    "crossfade quad must overscan >= 1.0 (never expose edges)"
                );
            }
        }
        for _ in 0..8 {
            let _ = step(&mut cache, &pal_b, 1, 0.05);
        }
        assert!(!step(&mut cache, &pal_b, 1, 0.05).0);
        assert_eq!(cache.transition_state().0, 1.0);
        assert!(!cache.transition_state().2);

        // Seed change runs live hybrid VectorMorph with multiple polygon meshes, then bakes 1-quad.
        let (rep, out_vm) = step(&mut cache, &pal_b, 2, 0.05);
        assert!(rep);
        assert_eq!(cache.transition_state().1, BackdropTransitionKind::VectorMorph);
        let mesh_count = out_vm
            .shapes
            .iter()
            .filter(|cs| matches!(&cs.shape, egui::Shape::Mesh(m) if !m.indices.is_empty()))
            .count();
        assert!(
            mesh_count >= 7,
            "active VectorMorph must emit live vector blob meshes, got {mesh_count}"
        );
        let (_, misses_mid) = cache.cache_stats();
        for _ in 0..12 {
            let _ = step(&mut cache, &pal_b, 2, 0.05);
        }
        let (rep_settled, _) = step(&mut cache, &pal_b, 2, 0.05);
        assert!(!rep_settled);
        assert_eq!(cache.transition_state().0, 1.0);
        assert!(!cache.transition_state().2);
        let (hits_after, misses_after) = cache.cache_stats();
        assert!(
            misses_after > misses_mid && hits_after >= 1,
            "VectorMorph must bake final texture on settle and hit cache afterwards"
        );
    }
}
