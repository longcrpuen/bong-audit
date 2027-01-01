//! Embedded 128x128 RGBA sprite atlas, lazy texture uploader, and precomputed
//! luminance-grid cache for Bông Pet's 3-layer sprite renderer.
//!
//! All 13 PNG assets are embedded via `include_bytes!` so `bong.exe` remains a
//! single portable binary. Each PNG is decoded at most once per process into a
//! static `OnceLock<DecodedSprite>` along with its precomputed `14x10` and `20x15`
//! luminance grids so `FullMatrix` performs zero per-frame image reads or allocations.

use std::sync::OnceLock;

use egui::{Color32, ColorImage, Context, Id, TextureHandle, TextureId, TextureOptions, TextureWrapMode, Vec2, vec2};

/// All 13 embedded mascot sprites (9 eyeless cloud bodies + 4 celestial orbs).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(usize)]
pub enum MascotSpriteId {
    BasicMorning = 0,
    BasicNoon = 1,
    BasicEvening = 2,
    BasicNight = 3,
    CelestialMorning = 4,
    CelestialNoon = 5,
    CelestialEvening = 6,
    CelestialNight = 7,
    SpiritCore = 8,
    Fluffy = 9,
    QuicksandGlow = 10,
    Frosted = 11,
    Titanium = 12,
}

impl MascotSpriteId {
    pub const COUNT: usize = 13;

    pub const ALL: [Self; Self::COUNT] = [
        Self::BasicMorning,
        Self::BasicNoon,
        Self::BasicEvening,
        Self::BasicNight,
        Self::CelestialMorning,
        Self::CelestialNoon,
        Self::CelestialEvening,
        Self::CelestialNight,
        Self::SpiritCore,
        Self::Fluffy,
        Self::QuicksandGlow,
        Self::Frosted,
        Self::Titanium,
    ];

    pub const CLOUD_BODIES: [Self; 9] = [
        Self::BasicMorning,
        Self::BasicNoon,
        Self::BasicEvening,
        Self::BasicNight,
        Self::SpiritCore,
        Self::Fluffy,
        Self::QuicksandGlow,
        Self::Frosted,
        Self::Titanium,
    ];

    #[inline]
    pub const fn index(self) -> usize {
        self as usize
    }

    #[inline]
    pub const fn is_cloud_body(self) -> bool {
        !matches!(
            self,
            Self::CelestialMorning
                | Self::CelestialNoon
                | Self::CelestialEvening
                | Self::CelestialNight
        )
    }

    #[inline]
    pub const fn tex_name(self) -> &'static str {
        match self {
            Self::BasicMorning => "bong_mascot_basic_morning",
            Self::BasicNoon => "bong_mascot_basic_noon",
            Self::BasicEvening => "bong_mascot_basic_evening",
            Self::BasicNight => "bong_mascot_basic_night",
            Self::CelestialMorning => "bong_mascot_celestial_morning",
            Self::CelestialNoon => "bong_mascot_celestial_noon",
            Self::CelestialEvening => "bong_mascot_celestial_evening",
            Self::CelestialNight => "bong_mascot_celestial_night",
            Self::SpiritCore => "bong_mascot_spirit_core",
            Self::Fluffy => "bong_mascot_fluffy",
            Self::QuicksandGlow => "bong_mascot_quicksand_glow",
            Self::Frosted => "bong_mascot_frosted",
            Self::Titanium => "bong_mascot_titanium",
        }
    }

    #[inline]
    const fn png_bytes(self) -> &'static [u8] {
        match self {
            Self::BasicMorning => include_bytes!("../../../assets/mascot/basic_morning.png"),
            Self::BasicNoon => include_bytes!("../../../assets/mascot/basic_noon.png"),
            Self::BasicEvening => include_bytes!("../../../assets/mascot/basic_evening.png"),
            Self::BasicNight => include_bytes!("../../../assets/mascot/basic_night.png"),
            Self::CelestialMorning => include_bytes!("../../../assets/mascot/celestial_morning.png"),
            Self::CelestialNoon => include_bytes!("../../../assets/mascot/celestial_noon.png"),
            Self::CelestialEvening => include_bytes!("../../../assets/mascot/celestial_evening.png"),
            Self::CelestialNight => include_bytes!("../../../assets/mascot/celestial_night.png"),
            Self::SpiritCore => include_bytes!("../../../assets/mascot/spirit_core.png"),
            Self::Fluffy => include_bytes!("../../../assets/mascot/fluffy.png"),
            Self::QuicksandGlow => include_bytes!("../../../assets/mascot/quicksand_glow.png"),
            Self::Frosted => include_bytes!("../../../assets/mascot/frosted.png"),
            Self::Titanium => include_bytes!("../../../assets/mascot/titanium.png"),
        }
    }
}

/// Precomputed active cell in a sprite's downsampled luminance matrix.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LuminanceCell {
    pub col: usize,
    pub row: usize,
    /// Normalized UV center in `[0.0, 1.0] x [0.0, 1.0]`.
    pub uv: Vec2,
    /// Relative luminance in `[0.0, 1.0]`.
    pub luma: f32,
    /// Average alpha coverage in `[0.0, 1.0]`.
    pub alpha: f32,
    /// Average unpremultiplied RGB sample of the sprite cell.
    pub color: Color32,
}

/// Lazily decoded sprite pixel data + precomputed luminance grids.
pub struct DecodedSprite {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
    pub grid_14x10: Vec<LuminanceCell>,
    pub grid_20x15: Vec<LuminanceCell>,
}

impl DecodedSprite {
    /// Builds an `egui::ColorImage` suitable for one-time GPU upload.
    pub fn to_color_image(&self) -> ColorImage {
        ColorImage::from_rgba_unmultiplied([self.width, self.height], &self.rgba)
    }

    /// Returns true if at least one pixel has visible alpha (`> 0`).
    #[cfg(test)]
    pub fn has_visible_alpha(&self) -> bool {
        self.rgba.as_chunks::<4>().0.iter().any(|px| px[3] > 0)
    }
}

static SPRITE_CACHE: [OnceLock<DecodedSprite>; MascotSpriteId::COUNT] = [
    OnceLock::new(),
    OnceLock::new(),
    OnceLock::new(),
    OnceLock::new(),
    OnceLock::new(),
    OnceLock::new(),
    OnceLock::new(),
    OnceLock::new(),
    OnceLock::new(),
    OnceLock::new(),
    OnceLock::new(),
    OnceLock::new(),
    OnceLock::new(),
];

fn decode_sprite(id: MascotSpriteId) -> DecodedSprite {
    match image::load_from_memory(id.png_bytes()) {
        Ok(img) => {
            let rgba_img = img.to_rgba8();
            let width = rgba_img.width() as usize;
            let height = rgba_img.height() as usize;
            let rgba = rgba_img.into_raw();
            let (grid_14x10, grid_20x15) = if id.is_cloud_body() {
                (
                    compute_luminance_grid(&rgba, width, height, 14, 10),
                    compute_luminance_grid(&rgba, width, height, 20, 15),
                )
            } else {
                (Vec::new(), Vec::new())
            };
            DecodedSprite {
                width,
                height,
                rgba,
                grid_14x10,
                grid_20x15,
            }
        }
        Err(_) => {
            // Safe 1x1 transparent fallback so corrupted assets never panic.
            DecodedSprite {
                width: 1,
                height: 1,
                rgba: vec![0, 0, 0, 0],
                grid_14x10: Vec::new(),
                grid_20x15: Vec::new(),
            }
        }
    }
}

/// Downsamples the opaque cloud region of an RGBA sprite into a `(cols, rows)` luminance grid.
fn compute_luminance_grid(
    rgba: &[u8],
    width: usize,
    height: usize,
    cols: usize,
    rows: usize,
) -> Vec<LuminanceCell> {
    if width == 0 || height == 0 || cols == 0 || rows == 0 {
        return Vec::new();
    }

    // Focus the matrix grid tightly around the cloud silhouette bounds so every cell counts.
    let mut min_x = width;
    let mut max_x = 0usize;
    let mut min_y = height;
    let mut max_y = 0usize;
    for y in 0..height {
        for x in 0..width {
            let a = rgba[(y * width + x) * 4 + 3];
            if a >= 36 {
                min_x = min_x.min(x);
                max_x = max_x.max(x);
                min_y = min_y.min(y);
                max_y = max_y.max(y);
            }
        }
    }
    if min_x >= max_x || min_y >= max_y {
        return Vec::new();
    }

    let span_x = (max_x - min_x + 1) as f32;
    let span_y = (max_y - min_y + 1) as f32;
    let mut cells = Vec::with_capacity(cols * rows);

    for row in 0..rows {
        let y0 = min_y + ((row as f32 / rows as f32) * span_y).floor() as usize;
        let y1 = (min_y + (((row + 1) as f32 / rows as f32) * span_y).ceil() as usize)
            .clamp(y0 + 1, height);
        for col in 0..cols {
            let x0 = min_x + ((col as f32 / cols as f32) * span_x).floor() as usize;
            let x1 = (min_x + (((col + 1) as f32 / cols as f32) * span_x).ceil() as usize)
                .clamp(x0 + 1, width);

            let mut sum_r = 0.0_f32;
            let mut sum_g = 0.0_f32;
            let mut sum_b = 0.0_f32;
            let mut sum_a = 0.0_f32;
            let mut count = 0.0_f32;

            for y in y0..y1 {
                for x in x0..x1 {
                    let idx = (y * width + x) * 4;
                    let a = rgba[idx + 3] as f32 / 255.0;
                    sum_r += (rgba[idx] as f32 / 255.0) * a;
                    sum_g += (rgba[idx + 1] as f32 / 255.0) * a;
                    sum_b += (rgba[idx + 2] as f32 / 255.0) * a;
                    sum_a += a;
                    count += 1.0;
                }
            }

            if count <= 0.0 {
                continue;
            }
            let avg_a = (sum_a / count).clamp(0.0, 1.0);
            if avg_a < 0.16 {
                continue;
            }

            let inv_a = if sum_a > 1e-4 { 1.0 / sum_a } else { 0.0 };
            let r = (sum_r * inv_a).clamp(0.0, 1.0);
            let g = (sum_g * inv_a).clamp(0.0, 1.0);
            let b = (sum_b * inv_a).clamp(0.0, 1.0);
            let luma = (0.2126 * r + 0.7152 * g + 0.0722 * b).clamp(0.0, 1.0);
            let u = ((x0 + x1) as f32 * 0.5) / (width as f32);
            let v = ((y0 + y1) as f32 * 0.5) / (height as f32);

            cells.push(LuminanceCell {
                col,
                row,
                uv: vec2(u.clamp(0.0, 1.0), v.clamp(0.0, 1.0)),
                luma,
                alpha: avg_a,
                color: Color32::from_rgb(
                    (r * 255.0).round() as u8,
                    (g * 255.0).round() as u8,
                    (b * 255.0).round() as u8,
                ),
            });
        }
    }

    cells
}

/// Returns the lazily decoded CPU sprite data (decoded at most once per process).
#[inline]
pub fn decoded_sprite(id: MascotSpriteId) -> &'static DecodedSprite {
    SPRITE_CACHE[id.index()].get_or_init(|| decode_sprite(id))
}

/// Returns the precomputed luminance grid (`14x10` perched or `20x15` hero/intro) with zero allocation.
#[inline]
pub fn luminance_grid(id: MascotSpriteId, high_res: bool) -> &'static [LuminanceCell] {
    let sprite = decoded_sprite(id);
    if high_res {
        &sprite.grid_20x15
    } else {
        &sprite.grid_14x10
    }
}

#[derive(Clone, Default)]
struct ContextSpriteAtlas {
    handles: [Option<TextureHandle>; MascotSpriteId::COUNT],
}

/// Uploads (lazily once per `egui::Context`) and returns the GPU `TextureId` for `id`.
pub fn sprite_texture_id(ctx: &Context, id: MascotSpriteId) -> TextureId {
    let cache_id = Id::new("bong_mascot_sprite_atlas_v2");
    if let Some(tex_id) = ctx.data(|d| {
        d.get_temp::<ContextSpriteAtlas>(cache_id)
            .and_then(|atlas| atlas.handles[id.index()].as_ref().map(TextureHandle::id))
    }) {
        return tex_id;
    }

    let decoded = decoded_sprite(id);
    let opts = TextureOptions {
        wrap_mode: TextureWrapMode::ClampToEdge,
        ..TextureOptions::LINEAR
    };
    let handle = ctx.load_texture(id.tex_name(), decoded.to_color_image(), opts);
    let tex_id = handle.id();
    ctx.data_mut(|d| {
        let atlas = d.get_temp_mut_or_default::<ContextSpriteAtlas>(cache_id);
        atlas.handles[id.index()] = Some(handle);
    });
    tex_id
}
