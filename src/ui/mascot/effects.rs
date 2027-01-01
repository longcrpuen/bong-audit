//! Real code effects applicable to all 9 Bông Pet base cloud sprites:
//! - 3-Zone Controlled Melt (`20x16` `egui::Mesh`)
//! - `PartialDecay` / `ShatterSwap` (UV horizontal glitch slicing + textured UV shard sub-quads)
//! - `FullMatrix` (3D luminance-sampled `14x10` perched / `20x15` hero/intro grid)

use std::f32::consts::PI;

use egui::epaint::{Mesh, Vertex};
use egui::{Align2, Color32, CornerRadius, FontId, Painter, Pos2, Rect, Shape, TextureId, Vec2, pos2, vec2};

use crate::ui::color::{mix_rgb, unorm_tint};
use crate::ui::m3e::motion::eval_cubic_bezier;

use super::sprites::{MascotSpriteId, luminance_grid};

/// Horizontal subdivisions for the 3-Zone Controlled Melt mesh.
pub const MELT_COLS: usize = 20;
/// Vertical subdivisions for the 3-Zone Controlled Melt mesh.
pub const MELT_ROWS: usize = 16;

/// Top-zone crown slump fraction (`12%..15%` of cloud height).
const MELT_TOP_SLUMP_FRAC: f32 = 0.135;
/// Top-zone horizontal volume-preserving expansion (`+8%..10%`).
const MELT_TOP_EXPAND_FRAC: f32 = 0.09;
/// Hard ceiling for bottom drip extension (`<= 20%` of cloud height so drips never collide with Playbar text).
pub const MELT_BOTTOM_DRIP_MAX_FRAC: f32 = 0.195;

/// 6 phase-staggered uneven graffiti drip columns `(center_u, half_width_u, max_height_frac, onset_t)`.
const DRIP_COLUMNS: [(f32, f32, f32, f32); 6] = [
    (0.20, 0.055, 0.155, 0.08),
    (0.32, 0.062, 0.190, 0.00),
    (0.45, 0.058, 0.168, 0.14),
    (0.57, 0.066, 0.195, 0.04),
    (0.70, 0.056, 0.172, 0.18),
    (0.81, 0.050, 0.150, 0.24),
];

/// Computes the 3-Zone Controlled Melt displacement `(dx, dy)` in logical pixels for UV `(u, v)`.
///
/// - **Top Zone (`v` in `0.0..0.40`):** Soft gravity slump (`~13.5%` vertical compression,
///   `+9%` horizontal volume-preserving expansion, subtle asymmetric lean).
/// - **Mid / Face Zone (`v` in `0.40..0.70`):** Smooth displacement transition matching eye droop.
/// - **Bottom Zone (`v` in `0.70..1.00`):** 6 phase-staggered uneven graffiti drip columns
///   capped strictly `<= 19.5%` (`< 20%`) of `cloud_h`.
pub fn compute_melt_vertex_offset(
    u: f32,
    v: f32,
    melt_t: f32,
    cloud_w: f32,
    cloud_h: f32,
) -> Vec2 {
    let t = if melt_t.is_finite() {
        melt_t.clamp(0.0, 1.0)
    } else {
        0.0
    };
    if t <= 0.0001 || cloud_w <= 0.0 || cloud_h <= 0.0 {
        return Vec2::ZERO;
    }

    let u = u.clamp(0.0, 1.0);
    let v = v.clamp(0.0, 1.0);
    let smooth_t = t * t * (3.0 - 2.0 * t);

    // Subtle low-frequency asymmetric lean strongest in the upper crown, zero near grounded base.
    let lean_env = (1.0 - v).powf(1.3);
    let lean_x = 0.024 * cloud_w * smooth_t * lean_env * (u * PI).sin();

    if v < 0.40 {
        // Top Zone (0.0..0.40): soft downward gravity slump + volume-preserving outward expansion.
        let s = v / 0.40; // 0 at crown, 1 at zone boundary
        let crown_weight = 1.0 - smoothstep(0.0, 1.0, s);
        let dy = cloud_h * smooth_t * (0.082 + (MELT_TOP_SLUMP_FRAC - 0.082) * crown_weight);
        let expand = (u - 0.5) * cloud_w * MELT_TOP_EXPAND_FRAC * smooth_t * (0.72 + 0.28 * crown_weight);
        vec2(expand + lean_x, dy)
    } else if v < 0.70 {
        // Mid / Face Zone (0.40..0.70): smooth C1 displacement transition.
        let s = (v - 0.40) / 0.30;
        let blend = smoothstep(0.0, 1.0, s);
        let dy = cloud_h * smooth_t * (0.082 * (1.0 - blend) + 0.032 * blend);
        let expand_frac = MELT_TOP_EXPAND_FRAC * (0.72 * (1.0 - blend) + 0.55 * blend);
        let expand = (u - 0.5) * cloud_w * expand_frac * smooth_t;
        vec2(expand + lean_x, dy)
    } else {
        // Bottom Zone (0.70..1.00): 6 phase-staggered uneven graffiti drip columns, clamped <= 19.5%.
        let s = (v - 0.70) / 0.30;
        let vertical_ramp = smoothstep(0.0, 1.0, s).powf(1.35);

        let mut drip_frac = 0.0_f32;
        for &(col_u, half_w, max_h, onset) in &DRIP_COLUMNS {
            let local_t = ((t - onset) / (1.0 - onset)).clamp(0.0, 1.0);
            let eased_local = local_t * local_t * (3.0 - 2.0 * local_t);
            let dist = ((u - col_u) / half_w).abs();
            if dist < 1.0 {
                // Raised cosine drip tongue profile for smooth, rounded liquid columns.
                let profile = 0.5 * (1.0 + (dist * PI).cos());
                drip_frac = drip_frac.max(max_h * profile * eased_local);
            }
        }

        // Taper outer UV edges to zero so the outer border stays tidy.
        let edge_guard = smoothstep(0.08, 0.16, u) * (1.0 - smoothstep(0.84, 0.92, u));
        let base_settle = 0.032 * (1.0 - vertical_ramp) * smooth_t;
        let raw_dy_frac = base_settle + drip_frac * vertical_ramp * edge_guard;
        let clamped_dy = (raw_dy_frac.min(MELT_BOTTOM_DRIP_MAX_FRAC)) * cloud_h;

        let expand = (u - 0.5) * cloud_w * (MELT_TOP_EXPAND_FRAC * 0.55 * (1.0 - 0.45 * vertical_ramp)) * smooth_t;
        vec2(expand + lean_x * 0.35, clamped_dy)
    }
}

/// Vertical eye droop in logical pixels matching the Mid/Face Zone (`v ≈ 0.585`) of [`compute_melt_vertex_offset`].
#[inline]
pub fn melt_eye_droop_px(melt_t: f32, cloud_h: f32) -> f32 {
    if !melt_t.is_finite() || !cloud_h.is_finite() || cloud_h <= 0.0 {
        return 0.0;
    }
    let t = melt_t.clamp(0.0, 1.0);
    let smooth_t = t * t * (3.0 - 2.0 * t);
    cloud_h * 0.068 * smooth_t
}

/// Builds a `20x16` textured `egui::Mesh` deformed by the 3-Zone Controlled Melt.
pub fn build_melt_mesh(tex_id: TextureId, rect: Rect, melt_t: f32, tint: Color32) -> Mesh {
    let cols = MELT_COLS;
    let rows = MELT_ROWS;
    let mut mesh = Mesh::with_texture(tex_id);
    mesh.vertices.reserve((cols + 1) * (rows + 1));
    mesh.indices.reserve(cols * rows * 6);

    let w = rect.width();
    let h = rect.height();

    for iy in 0..=rows {
        let v = iy as f32 / rows as f32;
        let base_y = rect.top() + v * h;
        for ix in 0..=cols {
            let u = ix as f32 / cols as f32;
            let base_x = rect.left() + u * w;
            let off = compute_melt_vertex_offset(u, v, melt_t, w, h);
            mesh.vertices.push(Vertex {
                pos: pos2(base_x + off.x, base_y + off.y),
                uv: pos2(u, v),
                color: tint,
            });
        }
    }

    let stride = (cols + 1) as u32;
    for iy in 0..rows as u32 {
        for ix in 0..cols as u32 {
            let tl = iy * stride + ix;
            let tr = tl + 1;
            let bl = tl + stride;
            let br = bl + 1;
            mesh.add_triangle(tl, tr, br);
            mesh.add_triangle(tl, br, bl);
        }
    }

    mesh
}

/// Renders a simple textured sprite quad via `Mesh::with_texture`.
pub fn paint_sprite_quad(painter: &Painter, tex_id: TextureId, rect: Rect, tint: Color32) {
    let mut mesh = Mesh::with_texture(tex_id);
    mesh.add_rect_with_uv(rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), tint);
    painter.add(Shape::mesh(mesh));
}

/// Renders `PartialDecay` onto any cloud sprite: horizontal UV glitch slices + chromatic
/// echo bands + detached textured UV shard sub-quads drifting off to the right.
pub fn paint_partial_decay_sprite(
    painter: &Painter,
    tex_id: TextureId,
    rect: Rect,
    decay_progress: f32,
    phase: f32,
    accent: Color32,
) {
    let decay = if decay_progress.is_finite() {
        decay_progress.clamp(0.0, 1.0)
    } else {
        0.35
    };
    let w = rect.width();
    let h = rect.height();
    if w <= 1.0 || h <= 1.0 {
        return;
    }

    let bands = 11usize;
    let cyan = Color32::from_rgb(76, 224, 255);
    let magenta = Color32::from_rgb(255, 92, 186);

    // 1) Subtle horizontal chromatic echo slices behind the glitched sprite bands.
    let mut echo_mesh = Mesh::with_texture(tex_id);
    for b in 0..bands {
        let h1 = hash01(b as u32 * 43 + 17);
        if h1 > 0.35 + decay * 0.45 {
            continue;
        }
        let v0 = b as f32 / bands as f32;
        let v1 = (b + 1) as f32 / bands as f32;
        let dir = if b % 2 == 0 { 1.0 } else { -1.0 };
        let shift = dir * w * (0.03 + 0.085 * decay) * (0.5 + 0.5 * (phase * 4.5 + b as f32).sin());
        let echo_col = unorm_tint(if b % 2 == 0 { cyan } else { magenta }, 0.34 * (0.35 + 0.65 * decay));
        let strip = Rect::from_min_max(
            pos2(rect.left() + shift, rect.top() + v0 * h),
            pos2(rect.right() + shift, rect.top() + v1 * h),
        );
        echo_mesh.add_rect_with_uv(strip, Rect::from_min_max(pos2(0.0, v0), pos2(1.0, v1)), echo_col);
    }
    if !echo_mesh.indices.is_empty() {
        painter.add(Shape::mesh(echo_mesh));
    }

    // 2) Main sprite sliced into horizontal UV glitch bands, eroding the right margin as `decay` rises.
    let mut body_mesh = Mesh::with_texture(tex_id);
    for b in 0..bands {
        let v0 = b as f32 / bands as f32;
        let v1 = (b + 1) as f32 / bands as f32;
        let h1 = hash01(b as u32 * 71 + 11);
        let h2 = hash01(b as u32 * 107 + 29);

        let jitter = if h1 < 0.45 + decay * 0.40 {
            let sign = if b % 2 == 0 { 1.0 } else { -1.0 };
            sign * w * (0.015 + 0.06 * decay) * h2
        } else {
            0.0
        };
        // Carve stepped horizontal bites off the upper-right edge.
        let right_cut = if v0 < 0.72 && h2 < 0.30 + decay * 0.60 {
            (0.05 + 0.24 * decay * h1).min(0.32)
        } else {
            0.0
        };
        let u1 = (1.0 - right_cut).clamp(0.45, 1.0);
        let strip = Rect::from_min_max(
            pos2(rect.left() + jitter, rect.top() + v0 * h),
            pos2(rect.left() + u1 * w + jitter, rect.top() + v1 * h),
        );
        body_mesh.add_rect_with_uv(
            strip,
            Rect::from_min_max(pos2(0.0, v0), pos2(u1, v1)),
            Color32::WHITE,
        );
    }
    painter.add(Shape::mesh(body_mesh));

    // 3) Detached textured UV shard fragments drifting off to the right.
    let shard_count = 8 + (decay * 6.0).round() as usize;
    let mut shard_mesh = Mesh::with_texture(tex_id);
    for i in 0..shard_count {
        let h1 = hash01(i as u32 * 59 + 7);
        let h2 = hash01(i as u32 * 97 + 31);
        let h3 = hash01(i as u32 * 131 + 53);

        // Sample UV patches from the right cloud shoulder & belly (v in 0.28..0.80, u in 0.56..0.88).
        let u0 = 0.56 + h1 * 0.22;
        let v0 = 0.28 + h2 * 0.44;
        let du = 0.08 + h3 * 0.08;
        let dv = 0.07 + h1 * 0.07;
        let u1 = (u0 + du).min(0.95);
        let v1 = (v0 + dv).min(0.86);

        let drift_x = w * (0.06 + 0.24 * decay) * (0.45 + 0.75 * h3);
        let drift_y = -h * (0.02 + 0.10 * decay) * (h2 - 0.35);
        let shard_rect = Rect::from_min_max(
            pos2(rect.left() + u0 * w + drift_x, rect.top() + v0 * h + drift_y),
            pos2(rect.left() + u1 * w + drift_x, rect.top() + v1 * h + drift_y),
        );
        let tint_base = match i % 4 {
            0 => mix_rgb(Color32::WHITE, cyan, 0.32),
            1 => mix_rgb(Color32::WHITE, magenta, 0.28),
            2 => mix_rgb(Color32::WHITE, accent, 0.26),
            _ => Color32::WHITE,
        };
        let alpha = (0.55 + 0.40 * (1.0 - h3 * 0.5)).clamp(0.0, 1.0);
        shard_mesh.add_rect_with_uv(
            shard_rect,
            Rect::from_min_max(pos2(u0, v0), pos2(u1, v1)),
            unorm_tint(tint_base, alpha),
        );
    }
    painter.add(Shape::mesh(shard_mesh));
}

/// Renders directional `ShatterSwap` between two cloud sprites:
/// outgoing sprite fractures into horizontal UV glitch slices + textured UV shard fragments
/// drifting along `+dir` while the incoming sprite glides in from `-dir`.
#[allow(clippy::too_many_arguments)]
pub fn paint_shatter_swap_sprites(
    painter: &Painter,
    out_tex: TextureId,
    in_tex: TextureId,
    center: Pos2,
    size: f32,
    sx: f32,
    sy: f32,
    progress: f32,
    dir: f32,
    accent: Color32,
) {
    let t = if progress.is_finite() {
        progress.clamp(0.0, 1.0)
    } else {
        1.0
    };
    let sign = if dir.is_finite() && dir < 0.0 { -1.0 } else { 1.0 };
    let w = size * sx;
    let h = size * sy;

    // 1) Incoming sprite eases smoothly into place from `-dir`.
    let eased_in = eval_cubic_bezier(0.22, 1.0, 0.36, 1.0, t);
    let in_scale = 0.68 + 0.32 * eased_in;
    let in_shift = vec2(-sign * size * 0.72 * (1.0 - eased_in), -(1.0 - eased_in) * size * 0.08);
    let in_rect = Rect::from_center_size(
        center + in_shift,
        vec2(w * in_scale * (0.94 + 0.06 * eased_in), h * in_scale * (1.06 - 0.06 * eased_in)),
    );
    let in_alpha = eval_cubic_bezier(0.15, 0.8, 0.35, 1.0, t).clamp(0.0, 1.0);
    paint_sprite_quad(painter, in_tex, in_rect, unorm_tint(Color32::WHITE, in_alpha));

    // 2) Outgoing sprite UV glitch slices fade out quickly over t in 0.0..0.38.
    if t < 0.38 {
        let gt = t / 0.38;
        let out_alpha = (1.0 - gt).powf(1.2);
        let base_rect = Rect::from_center_size(center, vec2(w, h));
        let bands = 8usize;
        let mut slice_mesh = Mesh::with_texture(out_tex);
        for b in 0..bands {
            let v0 = b as f32 / bands as f32;
            let v1 = (b + 1) as f32 / bands as f32;
            let h1 = hash01(b as u32 * 53 + 19);
            let shift = sign * size * gt * (0.14 + 0.28 * h1);
            let strip = Rect::from_min_max(
                pos2(base_rect.left() + shift, base_rect.top() + v0 * h),
                pos2(base_rect.right() + shift, base_rect.top() + v1 * h),
            );
            slice_mesh.add_rect_with_uv(
                strip,
                Rect::from_min_max(pos2(0.0, v0), pos2(1.0, v1)),
                unorm_tint(Color32::WHITE, out_alpha),
            );
        }
        painter.add(Shape::mesh(slice_mesh));
    }

    // 3) 20 textured UV shard sub-quads from `out_tex` blasting outward along `+dir`.
    let shard_fade = (1.0 - t).clamp(0.0, 1.0).powf(1.1);
    if shard_fade > 0.02 {
        let cyan = Color32::from_rgb(76, 224, 255);
        let magenta = Color32::from_rgb(255, 92, 186);
        let mut shard_mesh = Mesh::with_texture(out_tex);
        for i in 0..20usize {
            let h1 = hash01(i as u32 * 37 + 11);
            let h2 = hash01(i as u32 * 73 + 29);
            let h3 = hash01(i as u32 * 109 + 53);

            // Sample inside the visible cloud body UV region (u: 0.12..0.82, v: 0.28..0.78).
            let u0 = 0.12 + h1 * 0.64;
            let v0 = 0.28 + h2 * 0.44;
            let du = 0.09 + h3 * 0.09;
            let dv = 0.08 + h1 * 0.08;
            let u1 = (u0 + du).min(0.92);
            let v1 = (v0 + dv).min(0.84);

            let origin = pos2(
                center.x + (u0 + du * 0.5 - 0.5) * w,
                center.y + (v0 + dv * 0.5 - 0.5) * h,
            );
            let travel = t * size * (0.48 + 0.72 * h3);
            let vy = ((h2 - 0.5) * 0.45 - 0.12 + 0.36 * t) * size * t;
            let shard_sz = vec2(du * w * (1.0 - 0.35 * t), dv * h * (1.0 - 0.35 * t));
            let shard_rect = Rect::from_center_size(origin + vec2(sign * travel, vy), shard_sz);

            let tint_base = match i % 4 {
                0 => mix_rgb(Color32::WHITE, accent, 0.30),
                1 => mix_rgb(Color32::WHITE, cyan, 0.35),
                2 => mix_rgb(Color32::WHITE, magenta, 0.30),
                _ => Color32::WHITE,
            };
            shard_mesh.add_rect_with_uv(
                shard_rect,
                Rect::from_min_max(pos2(u0, v0), pos2(u1, v1)),
                unorm_tint(tint_base, shard_fade * (0.70 + 0.30 * h3)),
            );
        }
        painter.add(Shape::mesh(shard_mesh));
    }
}

/// Renders `FullMatrix` directly from the cached precomputed luminance grid
/// (`14x10` perched or `20x15` hero/intro/preview) with zero per-frame allocations.
#[allow(clippy::too_many_arguments)]
pub fn paint_full_matrix_sprite(
    painter: &Painter,
    sprite_id: MascotSpriteId,
    rect: Rect,
    high_res: bool,
    accent: Color32,
    is_light: bool,
    ppp: f32,
    eye_center: Pos2,
    eye_cutout_half: Vec2,
) {
    let cells = luminance_grid(sprite_id, high_res);
    if cells.is_empty() || rect.width() <= 1.0 || rect.height() <= 1.0 {
        return;
    }

    let (cols, rows) = if high_res { (20usize, 15usize) } else { (14usize, 10usize) };
    // Map cell UVs into `rect` with crisp physical pixel gutters.
    let cloud_w = rect.width() * 0.84;
    let cloud_h = rect.height() * 0.58;
    let cell_w = (cloud_w / cols as f32).max(1.5);
    let cell_h = (cloud_h / rows as f32).max(1.5);
    let ppp = ppp.max(1.0);
    let snap = |v: f32| (v * ppp).round() / ppp;
    let gutter = 1.0 / ppp;

    let in_eye_zone = |pos: Pos2| -> bool {
        (pos.x - eye_center.x).abs() <= eye_cutout_half.x
            && (pos.y - eye_center.y).abs() <= eye_cutout_half.y
    };

    if high_res {
        let font = FontId::monospace((cell_h * 0.94).max(6.0));
        for cell in cells {
            let pos = pos2(
                rect.left() + cell.uv.x * rect.width(),
                rect.top() + cell.uv.y * rect.height(),
            );
            if in_eye_zone(pos) {
                continue;
            }
            let base = mix_rgb(cell.color, accent, 0.24);
            let tile_col = if is_light {
                mix_rgb(base, Color32::from_rgb(24, 42, 74), (1.0 - cell.luma) * 0.48)
            } else {
                mix_rgb(base, Color32::from_rgb(186, 238, 255), cell.luma * 0.32)
            };
            let tile_rect = Rect::from_center_size(
                pos,
                vec2((cell_w - 1.0).max(1.5), (cell_h - 1.0).max(1.5)),
            );
            painter.rect_filled(
                tile_rect,
                CornerRadius::same(1),
                unorm_tint(tile_col, (0.22 + 0.42 * cell.alpha).clamp(0.0, 1.0)),
            );

            let glyph = if cell.luma >= 0.82 {
                "@"
            } else if cell.luma >= 0.66 {
                "#"
            } else if cell.luma >= 0.50 {
                "%"
            } else if cell.luma >= 0.34 {
                "+"
            } else if cell.luma >= 0.18 {
                ":"
            } else {
                "."
            };
            let txt_col = if is_light {
                mix_rgb(Color32::from_rgb(18, 34, 62), accent, 0.22)
            } else {
                mix_rgb(tile_col, Color32::from_rgb(240, 250, 255), 0.55)
            };
            painter.text(
                pos,
                Align2::CENTER_CENTER,
                glyph,
                font.clone(),
                unorm_tint(txt_col, (0.62 + 0.38 * cell.alpha).clamp(0.0, 1.0)),
            );
        }
    } else {
        for cell in cells {
            let pos = pos2(
                rect.left() + cell.uv.x * rect.width(),
                rect.top() + cell.uv.y * rect.height(),
            );
            if in_eye_zone(pos) {
                continue;
            }
            let x0 = snap(pos.x - cell_w * 0.5);
            let y0 = snap(pos.y - cell_h * 0.5);
            let x1 = snap(pos.x + cell_w * 0.5) - gutter;
            let y1 = snap(pos.y + cell_h * 0.5) - gutter;
            let tile_rect = Rect::from_min_max(
                pos2(x0, y0),
                pos2(x1.max(x0 + gutter), y1.max(y0 + gutter)),
            );
            let base = mix_rgb(cell.color, accent, 0.22);
            let shaded = if is_light {
                mix_rgb(base, Color32::from_rgb(20, 44, 82), (1.0 - cell.luma) * 0.52)
            } else {
                mix_rgb(base, Color32::from_rgb(220, 246, 255), cell.luma * 0.38)
            };
            painter.rect_filled(
                tile_rect,
                CornerRadius::ZERO,
                unorm_tint(shaded, (0.48 + 0.52 * cell.alpha).clamp(0.0, 1.0)),
            );
        }
    }
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn hash01(seed: u32) -> f32 {
    let mut x = seed.wrapping_mul(0x9E37_79B1);
    x ^= x >> 16;
    x = x.wrapping_mul(0x85EB_CA6B);
    x ^= x >> 13;
    (x & 0x00FF_FFFF) as f32 / 16_777_215.0
}
