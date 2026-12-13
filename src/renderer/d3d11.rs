use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::copy_nonoverlapping;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{DXGI_STATUS_OCCLUDED, HMODULE, HWND, RECT};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_10_1,
    D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1, D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_INDEX_BUFFER, D3D11_BIND_RENDER_TARGET,
    D3D11_BIND_SHADER_RESOURCE, D3D11_BIND_VERTEX_BUFFER, D3D11_BLEND_DESC,
    D3D11_BLEND_INV_SRC_ALPHA, D3D11_BLEND_ONE, D3D11_BLEND_OP_ADD, D3D11_BOX, D3D11_BUFFER_DESC,
    D3D11_COLOR_WRITE_ENABLE_ALL, D3D11_COMPARISON_ALWAYS, D3D11_CPU_ACCESS_WRITE,
    D3D11_CREATE_DEVICE_SINGLETHREADED, D3D11_CULL_NONE, D3D11_FILL_SOLID,
    D3D11_FILTER_MIN_MAG_MIP_LINEAR, D3D11_FILTER_MIN_MAG_MIP_POINT, D3D11_INPUT_ELEMENT_DESC,
    D3D11_INPUT_PER_VERTEX_DATA, D3D11_MAP_WRITE_DISCARD, D3D11_MAPPED_SUBRESOURCE,
    D3D11_RASTERIZER_DESC, D3D11_RENDER_TARGET_BLEND_DESC, D3D11_SAMPLER_DESC, D3D11_SDK_VERSION,
    D3D11_SHADER_RESOURCE_VIEW_DESC, D3D11_SHADER_RESOURCE_VIEW_DESC_0, D3D11_SUBRESOURCE_DATA,
    D3D11_TEX2D_SRV, D3D11_TEXTURE_ADDRESS_CLAMP, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
    D3D11_USAGE_DYNAMIC, D3D11_VIEWPORT, D3D11CreateDevice, ID3D11BlendState, ID3D11Buffer,
    ID3D11Device, ID3D11DeviceContext, ID3D11InputLayout, ID3D11PixelShader,
    ID3D11RasterizerState, ID3D11RenderTargetView, ID3D11SamplerState, ID3D11ShaderResourceView,
    ID3D11Texture2D, ID3D11VertexShader,
};
use windows::Win32::Graphics::Direct3D::D3D11_SRV_DIMENSION_TEXTURE2D;
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_IGNORE, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R32_UINT,
    DXGI_FORMAT_R32G32_FLOAT, DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_GPU_PREFERENCE_UNSPECIFIED, DXGI_MWA_NO_ALT_ENTER, DXGI_PRESENT,
    DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG,
    DXGI_SWAP_EFFECT_FLIP_DISCARD, DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIAdapter, IDXGIAdapter1,
    IDXGIDevice3, IDXGIFactory2, IDXGIFactory6, IDXGISwapChain1,
};
use windows::core::{Interface, PCSTR};

use crate::ui::classic::backdrop::KawarpRequest;
use crate::ui::classic::preset::FrostedGlassRequest;

// Precompiled DXBC bytecode (`vs_4_0` / `ps_4_0`) for egui D3D11 quad rendering.
// Source HLSL: ScreenSize cbuffer(b0), VsIn(POSITION, TEXCOORD0, COLOR0) -> NDC,
// PsIn -> tex0.Sample(samp0, uv) * color.
const VS_DXBC: &[u8] = include_bytes!("shaders/vs.cso");
const PS_DXBC: &[u8] = include_bytes!("shaders/ps.cso");

// Precompiled DXBC bytecode (`vs_4_0` / `ps_4_0`) for 5-level Dual Kawase frosted glass
// ported 1:1 from `ytm-rs` (`src/renderer/shaders/glass_*.hlsl`):
// - glass_vs: fullscreen-viewport triangle via SV_VertexID (top-left UV 0..1).
// - glass_blit_ps: clamped 2x2 bilinear downsample from backbuffer sub-rect into level 0 (1/2 res).
// - glass_down_ps: 5-tap Dual Kawase downsample `(center * 4 + 4 diagonals) / 8` with `u_lim` clamp.
// - glass_up_ps: 8-tap Dual Kawase tent upsample `/ 12` with `u_lim` clamp.
// - glass_show_ps: saturate, contrast, bright, AA rounded-rect SDF, bottom fade, horizontal feather, premultiplied alpha.
const GLASS_VS_DXBC: &[u8] = include_bytes!("shaders/glass_vs.cso");
const GLASS_BLIT_PS_DXBC: &[u8] = include_bytes!("shaders/glass_blit_ps.cso");
const GLASS_DOWN_PS_DXBC: &[u8] = include_bytes!("shaders/glass_down_ps.cso");
const GLASS_UP_PS_DXBC: &[u8] = include_bytes!("shaders/glass_up_ps.cso");
const GLASS_SHOW_PS_DXBC: &[u8] = include_bytes!("shaders/glass_show_ps.cso");

// Precompiled DXBC bytecode (`vs_4_0` / `ps_4_0`) for 1-pass 64x64 procedural Kawarp backdrop.
const KAWARP_VS_DXBC: &[u8] = include_bytes!("shaders/kawarp_vs.cso");
const KAWARP_PS_DXBC: &[u8] = include_bytes!("shaders/kawarp_ps.cso");
const KAWARP_GRID: u32 = 64;
const KAWARP_VERTEX_COUNT: u32 = KAWARP_GRID * KAWARP_GRID * 6;

pub(crate) const GLASS_LEVELS: usize = 4;
/// Minimum interval between 1-pass HLSL Kawarp backdrop renders during 144 Hz `PaceMode::Scroll` (`~36 FPS`).
pub(crate) const KAWARP_SCROLL_MIN_INTERVAL: Duration = Duration::from_millis(27);
/// Minimum interval between Dual-Kawase pyramid blur passes during 144 Hz `PaceMode::Scroll` (`~36-41 FPS`).
pub(crate) const KAWASE_SCROLL_MIN_INTERVAL: Duration = Duration::from_millis(24);
const MAX_GLASS_CACHE_SLOTS: usize = 8;

#[derive(Debug, Clone, Copy)]
pub struct BackdropPaceHint {
    pub now: Instant,
    pub scroll_pacing: bool,
    pub visual_sig: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CacheDecision {
    Refresh { invalidated: bool },
    Reuse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct KawarpInvalidationKey {
    pub target_size: [u32; 2],
    pub vp: [i32; 4],
    pub visual_sig: u64,
    pub clear_rgba_bits: [u32; 4],
    pub tex_a: egui::TextureId,
    pub tex_a_rev: u64,
    pub tex_b: egui::TextureId,
    pub tex_b_rev: u64,
    pub crossfade_active: bool,
    pub saturation_bits: u32,
    pub contrast_bits: u32,
    pub dither_bits: u32,
    pub intensity_bits: u32,
    pub steady_dim_bits: u32,
    pub steady_alpha_bits: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct KawarpUniformKey {
    pub blend_bits: u32,
    pub time_bits: u32,
    pub scale_bits: u32,
    pub dim_bits: u32,
    pub alpha_bits: u32,
    pub rotate_bits: u32,
}

#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct KawarpThrottle {
    last_inv: Option<KawarpInvalidationKey>,
    last_uni: Option<KawarpUniformKey>,
    last_rendered_at: Option<Instant>,
}

impl KawarpThrottle {
    pub fn invalidate(&mut self) {
        *self = Self::default();
    }

    pub fn decide(
        &mut self,
        now: Instant,
        scroll_pacing: bool,
        inv: KawarpInvalidationKey,
        uni: KawarpUniformKey,
    ) -> CacheDecision {
        if self.last_inv != Some(inv) {
            self.last_inv = Some(inv);
            self.last_uni = Some(uni);
            self.last_rendered_at = Some(now);
            return CacheDecision::Refresh { invalidated: true };
        }
        if self.last_uni == Some(uni) {
            return CacheDecision::Reuse;
        }
        if scroll_pacing
            && self
                .last_rendered_at
                .is_some_and(|prev| now.saturating_duration_since(prev) < KAWARP_SCROLL_MIN_INTERVAL)
        {
            return CacheDecision::Reuse;
        }
        self.last_uni = Some(uni);
        self.last_rendered_at = Some(now);
        CacheDecision::Refresh { invalidated: false }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct GlassCacheKey {
    pub screen_px: [u32; 2],
    pub vp: [i32; 4],
    pub region0: [i32; 4],
    pub n: usize,
    pub offset_bits: u32,
    pub contained: bool,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct GlassCacheMeta {
    pub key: GlassCacheKey,
    pub rendered_at: Instant,
    pub used_this_frame: bool,
}

impl AsRef<GlassCacheMeta> for GlassCacheMeta {
    fn as_ref(&self) -> &GlassCacheMeta {
        self
    }
}

impl AsMut<GlassCacheMeta> for GlassCacheMeta {
    fn as_mut(&mut self) -> &mut GlassCacheMeta {
        self
    }
}

#[derive(Debug, Default)]
pub(crate) struct KawaseBlurThrottle {
    last_visual_sig: Option<u64>,
    last_clear_rgba_bits: Option<[u32; 4]>,
}

impl KawaseBlurThrottle {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn begin_frame<S: AsMut<GlassCacheMeta>>(
        &mut self,
        scroll_pacing: bool,
        visual_sig: u64,
        clear_rgba_bits: [u32; 4],
        kawarp_invalidated: bool,
        slots: &mut Vec<S>,
    ) {
        let sig_changed = self.last_visual_sig != Some(visual_sig)
            || self.last_clear_rgba_bits != Some(clear_rgba_bits);
        self.last_visual_sig = Some(visual_sig);
        self.last_clear_rgba_bits = Some(clear_rgba_bits);
        if !scroll_pacing || sig_changed || kawarp_invalidated {
            slots.clear();
            return;
        }
        for s in slots.iter_mut() {
            s.as_mut().used_this_frame = false;
        }
    }

    pub fn find_reusable_slot<S: AsRef<GlassCacheMeta> + AsMut<GlassCacheMeta>>(
        &self,
        now: Instant,
        scroll_pacing: bool,
        key: GlassCacheKey,
        slots: &mut [S],
    ) -> Option<usize> {
        if !scroll_pacing {
            return None;
        }
        for (idx, slot) in slots.iter_mut().enumerate() {
            let m = slot.as_ref();
            if !m.used_this_frame
                && m.key == key
                && now.saturating_duration_since(m.rendered_at) < KAWASE_SCROLL_MIN_INTERVAL
            {
                slot.as_mut().used_this_frame = true;
                return Some(idx);
            }
        }
        None
    }
}

pub(crate) fn clamped_level0_region(plan: &KawasePlan, sw: u32, sh: u32) -> Option<[i32; 4]> {
    let (lw, lh) = pyramid_level_dims(sw, sh, 0);
    let (a0, b0, c0, d0) = plan.level_region(0);
    let c0 = c0.min(lw as i32);
    let d0 = d0.min(lh as i32);
    (c0 > a0 && d0 > b0).then_some([a0, b0, c0, d0])
}

pub(crate) fn slot_uv_src_and_lim(
    plan: &KawasePlan,
    sw: i32,
    sh: i32,
    region0: [i32; 4],
    contained: bool,
) -> ([f32; 4], [f32; 4]) {
    let [a0, b0, c0, d0] = region0;
    let reg_w = (c0 - a0).max(1) as f32;
    let reg_h = (d0 - b0).max(1) as f32;
    let show_src = [
        (plan.vp_left as f32 * 0.5 - a0 as f32) / reg_w,
        (plan.vp_top as f32 * 0.5 - b0 as f32) / reg_h,
        ((plan.vp_left + plan.vp_w) as f32 * 0.5 - a0 as f32) / reg_w,
        ((plan.vp_top + plan.vp_h) as f32 * 0.5 - b0 as f32) / reg_h,
    ];
    let show_lim = if contained {
        let (xl, xh) = inset_texels(
            plan.vp_left.max(0) as f32 * 0.5,
            (plan.vp_left + plan.vp_w).min(sw) as f32 * 0.5,
        );
        let (yl, yh) = inset_texels(
            plan.vp_top.max(0) as f32 * 0.5,
            (plan.vp_top + plan.vp_h).min(sh) as f32 * 0.5,
        );
        [
            (xl - a0 as f32) / reg_w,
            (yl - b0 as f32) / reg_h,
            (xh - a0 as f32) / reg_w,
            (yh - b0 as f32) / reg_h,
        ]
    } else {
        let (xl, xh) = inset_texels(0.0, reg_w);
        let (yl, yh) = inset_texels(0.0, reg_h);
        [xl / reg_w, yl / reg_h, xh / reg_w, yh / reg_h]
    };
    (show_src, show_lim)
}

#[repr(C)]
#[derive(Clone, Copy)]
struct GpuVertex {
    pos: [f32; 2],
    uv: [f32; 2],
    color: [u8; 4],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ScreenConstants {
    screen_size: [f32; 2],
    _pad: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct GlassPassConstants {
    u_src: [f32; 4],
    u_lim: [f32; 4],
    u_step: [f32; 2],
    _pad: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct GlassShowConstants {
    u_src: [f32; 4],
    u_lim: [f32; 4],
    u_size: [f32; 2],
    u_radius: f32,
    u_opacity: f32,
    u_saturate: f32,
    u_contrast: f32,
    u_fade: f32,
    u_bright: f32,
    u_feather: f32,
    _pad: [f32; 3],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct KawarpConstants {
    u_blend: f32,
    u_time: f32,
    u_intensity: f32,
    u_scale: f32,
    u_saturation: f32,
    u_dim: f32,
    u_resolution: [f32; 2],
    u_contrast: f32,
    u_dither: f32,
    u_rotate: f32,
    u_alpha: f32,
}

struct GlassLevel {
    _tex: ID3D11Texture2D,
    rtv: ID3D11RenderTargetView,
    srv: ID3D11ShaderResourceView,
}

struct SceneRt {
    size: [u32; 2],
    tex: ID3D11Texture2D,
    rtv: ID3D11RenderTargetView,
    srv: ID3D11ShaderResourceView,
}

struct GlassPyramid {
    size: [u32; 2],
    levels: [GlassLevel; GLASS_LEVELS],
}

pub(crate) fn pyramid_level_dims(sw: u32, sh: u32, level: usize) -> (u32, u32) {
    ((sw >> (level + 1)).max(1), (sh >> (level + 1)).max(1))
}

fn inset_texels(lo: f32, hi: f32) -> (f32, f32) {
    let (a, b) = (lo + 0.5, hi - 0.5);
    if a <= b {
        (a, b)
    } else {
        let mid = (lo + hi) * 0.5;
        (mid, mid)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct KawaseEdges {
    pub contained: bool,
    pub fade: f32,
    pub feather: f32,
    pub bright: f32,
}

impl Default for KawaseEdges {
    fn default() -> Self {
        Self {
            contained: false,
            fade: 0.0,
            feather: 0.0,
            bright: 1.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct KawasePlan {
    pub vp_left: i32,
    pub vp_top: i32,
    pub vp_w: i32,
    pub vp_h: i32,
    pub sigma: f32,
    pub n: usize,
    pub offset: f32,
    pub snap: i32,
    pub pad: i32,
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

impl KawasePlan {
    pub fn level_region(&self, i: usize) -> (i32, i32, i32, i32) {
        let ax = self.x0 >> (i + 1);
        let ay = self.y0 >> (i + 1);
        let cx = (self.x1 >> (i + 1)).max(ax + 1);
        let cy = (self.y1 >> (i + 1)).max(ay + 1);
        (ax, ay, cx, cy)
    }

    pub fn tex_size(sw: i32, sh: i32, i: usize) -> (f32, f32) {
        (
            (sw >> (i + 1)).max(1) as f32,
            (sh >> (i + 1)).max(1) as f32,
        )
    }

    pub fn src_box(&self, sw: i32, sh: i32, i: usize) -> [f32; 4] {
        let (a, b, c, d) = self.level_region(i);
        let (w, h) = Self::tex_size(sw, sh, i);
        [a as f32 / w, b as f32 / h, c as f32 / w, d as f32 / h]
    }

    pub fn u_lim(&self, sw: i32, sh: i32, i: usize, contained: bool) -> [f32; 4] {
        let (w, h) = Self::tex_size(sw, sh, i);
        if contained {
            let s = (2u32 << i) as f32;
            let (xl, xh) = inset_texels(
                self.vp_left.max(0) as f32 / s,
                (self.vp_left + self.vp_w).min(sw) as f32 / s,
            );
            let (yl, yh) = inset_texels(
                self.vp_top.max(0) as f32 / s,
                (self.vp_top + self.vp_h).min(sh) as f32 / s,
            );
            [xl / w, yl / h, xh / w, yh / h]
        } else {
            let (a, b, c, d) = self.level_region(i);
            let (xl, xh) = inset_texels(a as f32, c as f32);
            let (yl, yh) = inset_texels(b as f32, d as f32);
            [xl / w, yl / h, xh / w, yh / h]
        }
    }

    pub fn backbuffer_src_and_lim(
        &self,
        sw: i32,
        sh: i32,
        contained: bool,
    ) -> ([f32; 4], [f32; 4]) {
        let (a0, b0, c0, d0) = self.level_region(0);
        let sw_f = sw.max(1) as f32;
        let sh_f = sh.max(1) as f32;
        let bx0 = (a0 * 2).min(sw) as f32;
        let by0 = (b0 * 2).min(sh) as f32;
        let bx1 = (c0 * 2).min(sw).max((a0 * 2 + 1).min(sw)) as f32;
        let by1 = (d0 * 2).min(sh).max((b0 * 2 + 1).min(sh)) as f32;
        let src = [bx0 / sw_f, by0 / sh_f, bx1 / sw_f, by1 / sh_f];
        let lim = if contained {
            let (xl, xh) = inset_texels(
                self.vp_left.max(0) as f32,
                (self.vp_left + self.vp_w).min(sw) as f32,
            );
            let (yl, yh) = inset_texels(
                self.vp_top.max(0) as f32,
                (self.vp_top + self.vp_h).min(sh) as f32,
            );
            [xl / sw_f, yl / sh_f, xh / sw_f, yh / sh_f]
        } else {
            let (xl, xh) = inset_texels(self.x0 as f32, self.x1 as f32);
            let (yl, yh) = inset_texels(self.y0 as f32, self.y1 as f32);
            [xl / sw_f, yl / sh_f, xh / sw_f, yh / sh_f]
        };
        (src, lim)
    }
}

pub(crate) fn compute_kawase_plan(
    rect: egui::Rect,
    scissor: RECT,
    blur_px: f32,
    opacity: f32,
    ppp: f32,
    screen_px: [u32; 2],
    contained: bool,
) -> Option<KawasePlan> {
    let sw = screen_px[0] as i32;
    let sh = screen_px[1] as i32;
    if sw <= 0 || sh <= 0 || blur_px <= 0.0 || opacity <= 0.0 || !rect.is_finite() {
        return None;
    }
    let ppp = ppp.max(0.1);
    let vp_left = (rect.min.x * ppp).round() as i32;
    let vp_top = (rect.min.y * ppp).round() as i32;
    let vp_right = (rect.max.x * ppp).round() as i32;
    let vp_bottom = (rect.max.y * ppp).round() as i32;
    let vp_w = vp_right - vp_left;
    let vp_h = vp_bottom - vp_top;
    if vp_w <= 0 || vp_h <= 0 {
        return None;
    }

    let vis_x0 = vp_left.max(scissor.left).max(0);
    let vis_y0 = vp_top.max(scissor.top).max(0);
    let vis_x1 = vp_right.min(scissor.right).min(sw);
    let vis_y1 = vp_bottom.min(scissor.bottom).min(sh);
    if vis_x1 <= vis_x0 || vis_y1 <= vis_y0 {
        return None;
    }

    let sigma = (blur_px * ppp).max(1.0);
    let n = ((sigma / 1.5).log2().ceil() as i32).clamp(1, GLASS_LEVELS as i32) as usize;
    let offset = (sigma / (1.5 * (1u32 << (n - 1)) as f32)).clamp(0.6, 2.0);
    let snap = 1_i32 << n;
    let pad = if contained {
        0
    } else {
        (sigma * 2.5) as i32 + (2 << n)
    };

    let x0 = ((vis_x0 - pad).max(0) / snap) * snap;
    let y0 = ((vis_y0 - pad).max(0) / snap) * snap;
    let x1 = (((vis_x1 + pad).min(sw) + snap - 1) / snap * snap).min(sw);
    let y1 = (((vis_y1 + pad).min(sh) + snap - 1) / snap * snap).min(sh);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }

    Some(KawasePlan {
        vp_left,
        vp_top,
        vp_w,
        vp_h,
        sigma,
        n,
        offset,
        snap,
        pad,
        x0,
        y0,
        x1,
        y1,
    })
}

struct KawarpCache {
    size: [u32; 2],
    _tex: ID3D11Texture2D,
    rtv: ID3D11RenderTargetView,
    srv: ID3D11ShaderResourceView,
}

struct GlassCacheSlot {
    meta: GlassCacheMeta,
    size: [u32; 2],
    tex: ID3D11Texture2D,
    srv: ID3D11ShaderResourceView,
}

impl AsRef<GlassCacheMeta> for GlassCacheSlot {
    fn as_ref(&self) -> &GlassCacheMeta {
        &self.meta
    }
}

impl AsMut<GlassCacheMeta> for GlassCacheSlot {
    fn as_mut(&mut self) -> &mut GlassCacheMeta {
        &mut self.meta
    }
}

struct D3d11Texture {
    texture: ID3D11Texture2D,
    srv: ID3D11ShaderResourceView,
    width: u32,
    height: u32,
    nearest: bool,
    rev: u64,
}

struct DrawCall {
    base_vertex: i32,
    index_start: u32,
    index_count: u32,
    texture_id: egui::TextureId,
    scissor: RECT,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum KawarpMode {
    Direct,
    Cached { refresh: bool },
}

enum RenderOp {
    Draw(DrawCall),
    Kawarp {
        req: KawarpRequest,
        scissor: RECT,
        mode: KawarpMode,
    },
    Glass {
        req: FrostedGlassRequest,
        plan: KawasePlan,
        scissor: RECT,
        cached_slot: Option<usize>,
        cache_key: Option<GlassCacheKey>,
    },
}

#[derive(Debug, thiserror::Error)]
pub enum D3d11Error {
    #[error("Win32/D3D11 error: {0}")]
    Win32(#[from] windows::core::Error),
    #[error("Window size must be positive")]
    EmptySwapChain,
}

pub struct D3d11Renderer {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    swap_chain: IDXGISwapChain1,
    back_buffer: Option<ID3D11Texture2D>,
    rtv: Option<ID3D11RenderTargetView>,
    scene_rt: Option<SceneRt>,
    width: u32,
    height: u32,
    hidden: bool,
    adapter_name: String,
    adapter_vendor_id: u32,
    adapter_device_id: u32,

    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    glass_vs: ID3D11VertexShader,
    glass_blit_ps: ID3D11PixelShader,
    glass_down_ps: ID3D11PixelShader,
    glass_up_ps: ID3D11PixelShader,
    glass_show_ps: ID3D11PixelShader,
    kawarp_vs: ID3D11VertexShader,
    kawarp_ps: ID3D11PixelShader,
    input_layout: ID3D11InputLayout,
    constant_buffer: ID3D11Buffer,
    pass_cb: ID3D11Buffer,
    show_cb: ID3D11Buffer,
    kawarp_cb: ID3D11Buffer,
    blend_state: ID3D11BlendState,
    opaque_blend_state: ID3D11BlendState,
    rasterizer_state: ID3D11RasterizerState,
    no_scissor_rast: ID3D11RasterizerState,
    linear_sampler: ID3D11SamplerState,
    nearest_sampler: ID3D11SamplerState,
    glass_pyramid: Option<GlassPyramid>,
    kawarp_cache: Option<KawarpCache>,
    kawarp_throttle: KawarpThrottle,
    glass_cache: Vec<GlassCacheSlot>,
    kawase_throttle: KawaseBlurThrottle,

    vertex_buffer: Option<ID3D11Buffer>,
    vertex_capacity: usize,
    index_buffer: Option<ID3D11Buffer>,
    index_capacity: usize,

    next_tex_rev: u64,
    textures: HashMap<egui::TextureId, D3d11Texture>,
    scratch_vertices: Vec<GpuVertex>,
    scratch_indices: Vec<u32>,
    scratch_ops: Vec<RenderOp>,
    scratch_rgba: Vec<u8>,
}

impl D3d11Renderer {
    pub fn new(hwnd_raw: isize, width: u32, height: u32) -> Result<Self, D3d11Error> {
        let hwnd = HWND(hwnd_raw as *mut c_void);
        let init_w = width.max(1);
        let init_h = height.max(1);

        // SAFETY: Win32 DXGI/D3D11 calls are invoked with valid descriptors and non-null pointers.
        unsafe {
            let factory2: IDXGIFactory2 = CreateDXGIFactory1()?;

            // Select the system default adapter (`DXGI_GPU_PREFERENCE_UNSPECIFIED`).
            let adapter: IDXGIAdapter1 = match factory2.cast::<IDXGIFactory6>() {
                Ok(factory6) => {
                    factory6.EnumAdapterByGpuPreference(0, DXGI_GPU_PREFERENCE_UNSPECIFIED)?
                }
                Err(_) => factory2.EnumAdapters1(0)?,
            };

            let desc = adapter.GetDesc1()?;
            let name_len = desc
                .Description
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(desc.Description.len());
            let adapter_name = String::from_utf16_lossy(&desc.Description[..name_len]);

            let adapter_base: IDXGIAdapter = adapter.cast()?;
            let feature_levels = [
                D3D_FEATURE_LEVEL_11_1,
                D3D_FEATURE_LEVEL_11_0,
                D3D_FEATURE_LEVEL_10_1,
                D3D_FEATURE_LEVEL_10_0,
            ];
            let mut device: Option<ID3D11Device> = None;
            let mut context: Option<ID3D11DeviceContext> = None;
            D3D11CreateDevice(
                &adapter_base,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_SINGLETHREADED,
                Some(&feature_levels),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;

            let device = device.ok_or(D3d11Error::EmptySwapChain)?;
            let context = context.ok_or(D3d11Error::EmptySwapChain)?;

            let _ = factory2.MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER);

            let sc_desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: init_w,
                Height: init_h,
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                Stereo: false.into(),
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                // Omit DXGI_USAGE_SHADER_INPUT so Windows DWM/hardware lossless framebuffer compression (DCC/CCS) stays active.
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                AlphaMode: DXGI_ALPHA_MODE_IGNORE,
                Flags: 0,
            };

            let swap_chain = factory2.CreateSwapChainForHwnd(
                &device, hwnd, &sc_desc, None, None,
            )?;
            let (back_buffer, rtv) = create_rtv(&device, &swap_chain)?;

            let mut vs: Option<ID3D11VertexShader> = None;
            device.CreateVertexShader(VS_DXBC, None, Some(&mut vs))?;
            let vs = vs.ok_or(D3d11Error::EmptySwapChain)?;

            let mut ps: Option<ID3D11PixelShader> = None;
            device.CreatePixelShader(PS_DXBC, None, Some(&mut ps))?;
            let ps = ps.ok_or(D3d11Error::EmptySwapChain)?;

            let mut glass_vs: Option<ID3D11VertexShader> = None;
            device.CreateVertexShader(GLASS_VS_DXBC, None, Some(&mut glass_vs))?;
            let glass_vs = glass_vs.ok_or(D3d11Error::EmptySwapChain)?;

            let mut kawarp_vs: Option<ID3D11VertexShader> = None;
            device.CreateVertexShader(KAWARP_VS_DXBC, None, Some(&mut kawarp_vs))?;
            let kawarp_vs = kawarp_vs.ok_or(D3d11Error::EmptySwapChain)?;

            let load_ps = |dxbc: &[u8]| -> Result<ID3D11PixelShader, D3d11Error> {
                let mut shader: Option<ID3D11PixelShader> = None;
                device.CreatePixelShader(dxbc, None, Some(&mut shader))?;
                shader.ok_or(D3d11Error::EmptySwapChain)
            };
            let glass_blit_ps = load_ps(GLASS_BLIT_PS_DXBC)?;
            let glass_down_ps = load_ps(GLASS_DOWN_PS_DXBC)?;
            let glass_up_ps = load_ps(GLASS_UP_PS_DXBC)?;
            let glass_show_ps = load_ps(GLASS_SHOW_PS_DXBC)?;
            let kawarp_ps = load_ps(KAWARP_PS_DXBC)?;

            let layout_desc = [
                D3D11_INPUT_ELEMENT_DESC {
                    SemanticName: PCSTR(c"POSITION".as_ptr().cast()),
                    SemanticIndex: 0,
                    Format: DXGI_FORMAT_R32G32_FLOAT,
                    InputSlot: 0,
                    AlignedByteOffset: 0,
                    InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA,
                    InstanceDataStepRate: 0,
                },
                D3D11_INPUT_ELEMENT_DESC {
                    SemanticName: PCSTR(c"TEXCOORD".as_ptr().cast()),
                    SemanticIndex: 0,
                    Format: DXGI_FORMAT_R32G32_FLOAT,
                    InputSlot: 0,
                    AlignedByteOffset: 8,
                    InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA,
                    InstanceDataStepRate: 0,
                },
                D3D11_INPUT_ELEMENT_DESC {
                    SemanticName: PCSTR(c"COLOR".as_ptr().cast()),
                    SemanticIndex: 0,
                    Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                    InputSlot: 0,
                    AlignedByteOffset: 16,
                    InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA,
                    InstanceDataStepRate: 0,
                },
            ];
            let mut input_layout: Option<ID3D11InputLayout> = None;
            device.CreateInputLayout(&layout_desc, VS_DXBC, Some(&mut input_layout))?;
            let input_layout = input_layout.ok_or(D3d11Error::EmptySwapChain)?;

            let constant_buffer = create_dynamic_cb(&device, size_of::<ScreenConstants>() as u32)?;
            let pass_cb = create_dynamic_cb(&device, size_of::<GlassPassConstants>() as u32)?;
            let show_cb = create_dynamic_cb(&device, size_of::<GlassShowConstants>() as u32)?;
            let kawarp_cb = create_dynamic_cb(&device, size_of::<KawarpConstants>() as u32)?;

            let mut blend_desc = D3D11_BLEND_DESC::default();
            blend_desc.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
                BlendEnable: true.into(),
                SrcBlend: D3D11_BLEND_ONE,
                DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOp: D3D11_BLEND_OP_ADD,
                SrcBlendAlpha: D3D11_BLEND_ONE,
                DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOpAlpha: D3D11_BLEND_OP_ADD,
                RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
            };
            let mut blend_state: Option<ID3D11BlendState> = None;
            device.CreateBlendState(&blend_desc, Some(&mut blend_state))?;
            let blend_state = blend_state.ok_or(D3d11Error::EmptySwapChain)?;

            let mut opaque_blend_desc = D3D11_BLEND_DESC::default();
            opaque_blend_desc.RenderTarget[0].RenderTargetWriteMask =
                D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8;
            let mut opaque_blend_state: Option<ID3D11BlendState> = None;
            device.CreateBlendState(&opaque_blend_desc, Some(&mut opaque_blend_state))?;
            let opaque_blend_state = opaque_blend_state.ok_or(D3d11Error::EmptySwapChain)?;

            let rast_desc = D3D11_RASTERIZER_DESC {
                FillMode: D3D11_FILL_SOLID,
                CullMode: D3D11_CULL_NONE,
                FrontCounterClockwise: false.into(),
                DepthBias: 0,
                DepthBiasClamp: 0.0,
                SlopeScaledDepthBias: 0.0,
                DepthClipEnable: true.into(),
                ScissorEnable: true.into(),
                MultisampleEnable: false.into(),
                AntialiasedLineEnable: false.into(),
            };
            let mut rasterizer_state: Option<ID3D11RasterizerState> = None;
            device.CreateRasterizerState(&rast_desc, Some(&mut rasterizer_state))?;
            let rasterizer_state = rasterizer_state.ok_or(D3d11Error::EmptySwapChain)?;

            let mut no_scissor_desc = rast_desc;
            no_scissor_desc.ScissorEnable = false.into();
            let mut no_scissor_rast: Option<ID3D11RasterizerState> = None;
            device.CreateRasterizerState(&no_scissor_desc, Some(&mut no_scissor_rast))?;
            let no_scissor_rast = no_scissor_rast.ok_or(D3d11Error::EmptySwapChain)?;

            let linear_sampler = create_sampler(&device, D3D11_FILTER_MIN_MAG_MIP_LINEAR)?;
            let nearest_sampler = create_sampler(&device, D3D11_FILTER_MIN_MAG_MIP_POINT)?;

            Ok(Self {
                device,
                context,
                swap_chain,
                back_buffer: Some(back_buffer),
                rtv: Some(rtv),
                scene_rt: None,
                width: init_w,
                height: init_h,
                hidden: false,
                adapter_name,
                adapter_vendor_id: desc.VendorId,
                adapter_device_id: desc.DeviceId,
                vs,
                ps,
                glass_vs,
                glass_blit_ps,
                glass_down_ps,
                glass_up_ps,
                glass_show_ps,
                kawarp_vs,
                kawarp_ps,
                input_layout,
                constant_buffer,
                pass_cb,
                show_cb,
                kawarp_cb,
                blend_state,
                opaque_blend_state,
                rasterizer_state,
                no_scissor_rast,
                linear_sampler,
                nearest_sampler,
                glass_pyramid: None,
                kawarp_cache: None,
                kawarp_throttle: KawarpThrottle::default(),
                glass_cache: Vec::new(),
                kawase_throttle: KawaseBlurThrottle::default(),
                vertex_buffer: None,
                vertex_capacity: 0,
                index_buffer: None,
                index_capacity: 0,
                next_tex_rev: 1,
                textures: HashMap::new(),
                scratch_vertices: Vec::with_capacity(4096),
                scratch_indices: Vec::with_capacity(8192),
                scratch_ops: Vec::with_capacity(128),
                scratch_rgba: Vec::new(),
            })
        }
    }

    pub fn adapter_name(&self) -> &str {
        &self.adapter_name
    }

    pub fn adapter_ids(&self) -> (u32, u32) {
        (self.adapter_vendor_id, self.adapter_device_id)
    }

    /// Halts all D3D11 draw/blur passes and swapchain `Present()` while occluded or minimized.
    pub fn set_hidden(&mut self, hidden: bool) {
        if self.hidden == hidden {
            return;
        }
        self.hidden = hidden;
        if hidden {
            // SAFETY: Single-threaded D3D11 context unbinds targets and drops transient offscreen RTs before DXGI trim.
            unsafe {
                self.context.PSSetShaderResources(0, Some(&[None, None]));
                self.context.OMSetRenderTargets(None, None);
            }
            self.scene_rt = None;
            self.glass_pyramid = None;
            self.kawarp_cache = None;
            self.glass_cache.clear();
            self.kawarp_throttle.invalidate();
            self.kawase_throttle.reset();
            self.trim();
        }
    }

    /// Releases transient DXGI/driver scratch memory when entering 0 Hz idle.
    pub fn trim(&self) {
        // SAFETY: `self.device` is live; `IDXGIDevice3::Trim` is safe on an idle single-threaded device.
        unsafe {
            if let Ok(dxgi_dev) = self.device.cast::<IDXGIDevice3>() {
                dxgi_dev.Trim();
            }
        }
    }

    pub fn resize(&mut self, width: u32, height: u32) -> Result<(), D3d11Error> {
        self.width = width;
        self.height = height;
        if width == 0 || height == 0 {
            return Ok(());
        }

        // SAFETY: SRV, RTV, and back_buffer are all unbound and dropped before SwapChain ResizeBuffers.
        unsafe {
            self.context.PSSetShaderResources(0, Some(&[None, None]));
            self.context.OMSetRenderTargets(None, None);
            self.rtv = None;
            self.back_buffer = None;
            self.scene_rt = None;
            self.glass_pyramid = None;
            self.kawarp_cache = None;
            self.glass_cache.clear();
            self.kawarp_throttle.invalidate();
            self.kawase_throttle.reset();
            self.context.Flush();
            self.swap_chain.ResizeBuffers(
                0,
                width,
                height,
                DXGI_FORMAT_UNKNOWN,
                DXGI_SWAP_CHAIN_FLAG(0),
            )?;
            let (bb, rtv) = create_rtv(&self.device, &self.swap_chain)?;
            self.back_buffer = Some(bb);
            self.rtv = Some(rtv);
        }
        Ok(())
    }

    pub fn apply_textures_delta(
        &mut self,
        textures_delta: &egui::TexturesDelta,
    ) -> Result<(), D3d11Error> {
        if !textures_delta.set.is_empty() {
            for (id, delta) in &textures_delta.set {
                self.upload_texture(*id, delta)?;
            }
            self.scratch_rgba.clear();
            self.scratch_rgba.shrink_to(64 * 1024);
        }
        for id in &textures_delta.free {
            self.textures.remove(id);
        }
        Ok(())
    }

    pub fn render(
        &mut self,
        clear_rgba: [f32; 4],
        pixels_per_point: f32,
        primitives: &[egui::ClippedPrimitive],
        textures_delta: &egui::TexturesDelta,
        pace: BackdropPaceHint,
    ) -> Result<(), D3d11Error> {
        if self.hidden {
            return Ok(());
        }
        if !textures_delta.set.is_empty() {
            for (id, delta) in &textures_delta.set {
                self.upload_texture(*id, delta)?;
            }
            self.scratch_rgba.clear();
            self.scratch_rgba.shrink_to(64 * 1024);
        }

        if self.width == 0 || self.height == 0 {
            for id in &textures_delta.free {
                self.textures.remove(id);
            }
            return Ok(());
        }

        if self.rtv.is_none() || self.back_buffer.is_none() {
            // SAFETY: Device and swap chain are live; recreates RTV if previously cleared.
            unsafe {
                let (bb, rtv) = create_rtv(&self.device, &self.swap_chain)?;
                self.back_buffer = Some(bb);
                self.rtv = Some(rtv);
            }
        }

        let (Some(back_buffer), Some(bb_rtv)) = (self.back_buffer.clone(), self.rtv.clone()) else {
            return Ok(());
        };

        let ppp = pixels_per_point.max(0.1);
        self.scratch_vertices.clear();
        self.scratch_indices.clear();
        self.scratch_ops.clear();

        let w_i32 = self.width as i32;
        let h_i32 = self.height as i32;

        for egui::ClippedPrimitive {
            clip_rect,
            primitive,
        } in primitives
        {
            let left = ((clip_rect.min.x * ppp).floor() as i32).clamp(0, w_i32);
            let top = ((clip_rect.min.y * ppp).floor() as i32).clamp(0, h_i32);
            let right = ((clip_rect.max.x * ppp).ceil() as i32).clamp(0, w_i32);
            let bottom = ((clip_rect.max.y * ppp).ceil() as i32).clamp(0, h_i32);
            if right <= left || bottom <= top {
                continue;
            }
            let scissor = RECT {
                left,
                top,
                right,
                bottom,
            };

            match primitive {
                egui::epaint::Primitive::Mesh(mesh) => {
                    if mesh.vertices.is_empty() || mesh.indices.is_empty() {
                        continue;
                    }
                    let base_vertex = self.scratch_vertices.len() as i32;
                    let index_start = self.scratch_indices.len() as u32;
                    let index_count = mesh.indices.len() as u32;

                    self.scratch_vertices
                        .extend(mesh.vertices.iter().map(|v| GpuVertex {
                            pos: [v.pos.x, v.pos.y],
                            uv: [v.uv.x, v.uv.y],
                            color: v.color.to_array(),
                        }));
                    self.scratch_indices.extend_from_slice(&mesh.indices);
                    self.scratch_ops.push(RenderOp::Draw(DrawCall {
                        base_vertex,
                        index_start,
                        index_count,
                        texture_id: mesh.texture_id,
                        scissor,
                    }));
                }
                egui::epaint::Primitive::Callback(cb) => {
                    if let Some(req) = cb.callback.downcast_ref::<KawarpRequest>() {
                        self.scratch_ops.push(RenderOp::Kawarp {
                            req: *req,
                            scissor,
                            mode: KawarpMode::Direct,
                        });
                    } else if let Some(req) = cb.callback.downcast_ref::<FrostedGlassRequest>() {
                        if let Some(plan) = compute_kawase_plan(
                            req.rect,
                            scissor,
                            req.blur_px,
                            req.opacity,
                            ppp,
                            [self.width, self.height],
                            req.contained,
                        ) {
                            self.scratch_ops.push(RenderOp::Glass {
                                req: *req,
                                plan,
                                scissor,
                                cached_slot: None,
                                cache_key: None,
                            });
                        }
                    }
                }
            }
        }

        let clear_rgba_bits = clear_rgba.map(f32::to_bits);
        let kawarp_count = self
            .scratch_ops
            .iter()
            .filter(|op| matches!(op, RenderOp::Kawarp { .. }))
            .count();
        let mut kawarp_invalidated = false;
        if kawarp_count == 0 {
            self.kawarp_cache = None;
            self.kawarp_throttle.invalidate();
        } else if kawarp_count > 1 {
            // Multiple Kawarp layers only coexist during ~250ms Now Playing slide; draw directly.
            self.kawarp_throttle.invalidate();
            kawarp_invalidated = true;
        } else {
            for op in &mut self.scratch_ops {
                if let RenderOp::Kawarp { req, mode, .. } = op {
                    if let (Some(ta), Some(tb)) =
                        (self.textures.get(&req.tex_a), self.textures.get(&req.tex_b))
                    {
                        let vp_x = (req.rect.min.x * ppp).round() as i32;
                        let vp_y = (req.rect.min.y * ppp).round() as i32;
                        let vp_w = (req.rect.width() * ppp).round().max(1.0) as i32;
                        let vp_h = (req.rect.height() * ppp).round().max(1.0) as i32;
                        let crossfade_active = req.blend > 0.001 && req.blend < 0.999;
                        let inv = KawarpInvalidationKey {
                            target_size: [self.width, self.height],
                            vp: [vp_x, vp_y, vp_w, vp_h],
                            visual_sig: pace.visual_sig,
                            clear_rgba_bits,
                            tex_a: req.tex_a,
                            tex_a_rev: ta.rev,
                            tex_b: req.tex_b,
                            tex_b_rev: tb.rev,
                            crossfade_active,
                            saturation_bits: req.saturation.to_bits(),
                            contrast_bits: req.contrast.to_bits(),
                            dither_bits: req.dither.to_bits(),
                            intensity_bits: req.intensity.to_bits(),
                            steady_dim_bits: if crossfade_active { 0 } else { req.dim.to_bits() },
                            steady_alpha_bits: if crossfade_active {
                                0
                            } else {
                                req.alpha.to_bits()
                            },
                        };
                        let uni = KawarpUniformKey {
                            blend_bits: req.blend.to_bits(),
                            time_bits: req.time.to_bits(),
                            scale_bits: req.scale.to_bits(),
                            dim_bits: req.dim.to_bits(),
                            alpha_bits: req.alpha.to_bits(),
                            rotate_bits: req.rotate.to_bits(),
                        };
                        let cache_missing = self
                            .kawarp_cache
                            .as_ref()
                            .is_none_or(|c| c.size != [vp_w as u32, vp_h as u32]);
                        let decision =
                            self.kawarp_throttle
                                .decide(pace.now, pace.scroll_pacing, inv, uni);
                        kawarp_invalidated =
                            matches!(decision, CacheDecision::Refresh { invalidated: true });
                        let refresh =
                            cache_missing || matches!(decision, CacheDecision::Refresh { .. });
                        *mode = KawarpMode::Cached { refresh };
                    }
                    break;
                }
            }
        }

        self.kawase_throttle.begin_frame(
            pace.scroll_pacing,
            pace.visual_sig,
            clear_rgba_bits,
            kawarp_invalidated,
            &mut self.glass_cache,
        );
        if pace.scroll_pacing {
            for op in &mut self.scratch_ops {
                if let RenderOp::Glass {
                    req,
                    plan,
                    cached_slot,
                    cache_key,
                    ..
                } = op
                {
                    if let Some(region0) = clamped_level0_region(plan, self.width, self.height) {
                        let key = GlassCacheKey {
                            screen_px: [self.width, self.height],
                            vp: [plan.vp_left, plan.vp_top, plan.vp_w, plan.vp_h],
                            region0,
                            n: plan.n,
                            offset_bits: plan.offset.to_bits(),
                            contained: req.contained,
                        };
                        *cache_key = Some(key);
                        *cached_slot = self.kawase_throttle.find_reusable_slot(
                            pace.now,
                            true,
                            key,
                            &mut self.glass_cache,
                        );
                    }
                }
            }
        }

        let needs_scene_rt = self
            .scratch_ops
            .iter()
            .any(|op| matches!(op, RenderOp::Glass { cached_slot: None, .. }));
        let (target_tex, target_rtv, scene_srv) = if needs_scene_rt {
            self.ensure_scene_rt()?;
            let scene = self.scene_rt.as_ref().ok_or(D3d11Error::EmptySwapChain)?;
            (scene.tex.clone(), scene.rtv.clone(), Some(scene.srv.clone()))
        } else {
            (back_buffer.clone(), bb_rtv, None)
        };

        // SAFETY: All D3D11 resources belong to `self.device` on this single UI thread.
        unsafe {
            let rtv_slice = [Some(target_rtv.clone())];
            self.context.OMSetRenderTargets(Some(&rtv_slice), None);
            self.context.ClearRenderTargetView(&target_rtv, &clear_rgba);

            let full_viewport = D3D11_VIEWPORT {
                TopLeftX: 0.0,
                TopLeftY: 0.0,
                Width: self.width as f32,
                Height: self.height as f32,
                MinDepth: 0.0,
                MaxDepth: 1.0,
            };
            self.context.RSSetViewports(Some(&[full_viewport]));

            let has_mesh_draws = self
                .scratch_ops
                .iter()
                .any(|op| matches!(op, RenderOp::Draw(_)));

            if !self.scratch_ops.is_empty() {
                if has_mesh_draws {
                    self.ensure_vertex_buffer(self.scratch_vertices.len())?;
                    self.ensure_index_buffer(self.scratch_indices.len())?;

                    if let Some(ref vb) = self.vertex_buffer {
                        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                        self.context.Map(
                            vb,
                            0,
                            D3D11_MAP_WRITE_DISCARD,
                            0,
                            Some(&mut mapped),
                        )?;
                        copy_nonoverlapping(
                            self.scratch_vertices.as_ptr(),
                            mapped.pData.cast::<GpuVertex>(),
                            self.scratch_vertices.len(),
                        );
                        self.context.Unmap(vb, 0);
                    }

                    if let Some(ref ib) = self.index_buffer {
                        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                        self.context.Map(
                            ib,
                            0,
                            D3D11_MAP_WRITE_DISCARD,
                            0,
                            Some(&mut mapped),
                        )?;
                        copy_nonoverlapping(
                            self.scratch_indices.as_ptr(),
                            mapped.pData.cast::<u32>(),
                            self.scratch_indices.len(),
                        );
                        self.context.Unmap(ib, 0);
                    }

                    let mut mapped_cb = D3D11_MAPPED_SUBRESOURCE::default();
                    self.context.Map(
                        &self.constant_buffer,
                        0,
                        D3D11_MAP_WRITE_DISCARD,
                        0,
                        Some(&mut mapped_cb),
                    )?;
                    let constants = ScreenConstants {
                        screen_size: [self.width as f32 / ppp, self.height as f32 / ppp],
                        _pad: [0.0, 0.0],
                    };
                    copy_nonoverlapping(&constants, mapped_cb.pData.cast::<ScreenConstants>(), 1);
                    self.context.Unmap(&self.constant_buffer, 0);
                }

                let mut egui_bound = false;
                let mut last_scissor: Option<RECT> = None;
                let mut last_tex_id: Option<egui::TextureId> = None;
                let mut last_nearest: Option<bool> = None;

                for idx in 0..self.scratch_ops.len() {
                    match self.scratch_ops[idx] {
                        RenderOp::Draw(ref draw) => {
                            let Some(tex) = self.textures.get(&draw.texture_id) else {
                                continue;
                            };
                            if !egui_bound {
                                self.bind_egui_pipeline(&target_rtv, &full_viewport);
                                egui_bound = true;
                                last_scissor = None;
                                last_tex_id = None;
                                last_nearest = None;
                            }
                            if last_scissor != Some(draw.scissor) {
                                self.context.RSSetScissorRects(Some(&[draw.scissor]));
                                last_scissor = Some(draw.scissor);
                            }
                            if last_tex_id != Some(draw.texture_id) {
                                let srv_opt = [Some(tex.srv.clone())];
                                self.context.PSSetShaderResources(0, Some(&srv_opt));
                                last_tex_id = Some(draw.texture_id);
                            }
                            if last_nearest != Some(tex.nearest) {
                                let samp = if tex.nearest {
                                    self.nearest_sampler.clone()
                                } else {
                                    self.linear_sampler.clone()
                                };
                                self.context.PSSetSamplers(0, Some(&[Some(samp)]));
                                last_nearest = Some(tex.nearest);
                            }
                            self.context
                                .DrawIndexed(draw.index_count, draw.index_start, draw.base_vertex);
                        }
                        RenderOp::Kawarp { req, scissor, mode } => {
                            match mode {
                                KawarpMode::Direct => {
                                    self.render_kawarp_direct(&target_rtv, req, scissor, ppp)?;
                                }
                                KawarpMode::Cached { refresh } => {
                                    self.render_kawarp_cached(
                                        &target_rtv,
                                        req,
                                        scissor,
                                        ppp,
                                        refresh,
                                    )?;
                                }
                            }
                            egui_bound = false;
                            last_scissor = None;
                            last_tex_id = None;
                            last_nearest = None;
                        }
                        RenderOp::Glass {
                            req,
                            plan,
                            scissor,
                            cached_slot,
                            cache_key,
                        } => {
                            let edges = KawaseEdges {
                                contained: req.contained,
                                fade: req.fade,
                                feather: req.feather,
                                bright: 1.0,
                            };
                            if let Some(slot_idx) = cached_slot {
                                self.render_cached_frosted_glass(
                                    &target_rtv,
                                    slot_idx,
                                    req,
                                    plan,
                                    scissor,
                                    ppp,
                                    edges,
                                )?;
                            } else if let Some(ref s_srv) = scene_srv {
                                self.render_frosted_glass(
                                    &target_rtv,
                                    s_srv,
                                    req,
                                    plan,
                                    scissor,
                                    ppp,
                                    edges,
                                    cache_key.map(|k| (k, pace.now)),
                                )?;
                            }
                            egui_bound = false;
                            last_scissor = None;
                            last_tex_id = None;
                            last_nearest = None;
                        }
                    }
                }
            }

            if needs_scene_rt {
                self.context.PSSetShaderResources(0, Some(&[None, None]));
                self.context.OMSetRenderTargets(None, None);
                self.context.CopyResource(&back_buffer, &target_tex);
            }

            let present_hr = self.swap_chain.Present(1, DXGI_PRESENT(0));
            if present_hr.is_err() && present_hr != DXGI_STATUS_OCCLUDED {
                present_hr.ok()?;
            }
        }

        self.glass_cache.retain(|s| s.meta.used_this_frame);

        for id in &textures_delta.free {
            self.textures.remove(id);
        }

        Ok(())
    }

    unsafe fn bind_egui_pipeline(
        &self,
        rtv: &ID3D11RenderTargetView,
        viewport: &D3D11_VIEWPORT,
    ) {
        unsafe {
            let rtv_slice = [Some(rtv.clone())];
            self.context.OMSetRenderTargets(Some(&rtv_slice), None);
            self.context.RSSetViewports(Some(&[*viewport]));
            self.context
                .IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            self.context.IASetInputLayout(&self.input_layout);

            let vb_opt = [self.vertex_buffer.clone()];
            let stride = size_of::<GpuVertex>() as u32;
            let offset = 0u32;
            self.context.IASetVertexBuffers(
                0,
                1,
                Some(vb_opt.as_ptr()),
                Some(&stride),
                Some(&offset),
            );
            if let Some(ref ib) = self.index_buffer {
                self.context
                    .IASetIndexBuffer(ib, DXGI_FORMAT_R32_UINT, 0);
            }
            self.context.VSSetShader(&self.vs, None);
            let cb_opt = [Some(self.constant_buffer.clone())];
            self.context.VSSetConstantBuffers(0, Some(&cb_opt));
            self.context.PSSetShader(&self.ps, None);
            self.context
                .OMSetBlendState(&self.blend_state, None, u32::MAX);
            self.context.RSSetState(&self.rasterizer_state);
        }
    }

    fn ensure_scene_rt(&mut self) -> Result<(), D3d11Error> {
        let target_size = [self.width, self.height];
        if self
            .scene_rt
            .as_ref()
            .is_some_and(|s| s.size == target_size)
        {
            return Ok(());
        }
        // SAFETY: Allocates cached R8G8B8A8_UNORM offscreen scene RT only for frames with frosted glass.
        let (tex, rtv, srv) = unsafe { create_glass_tex(&self.device, self.width, self.height, true)? };
        self.scene_rt = Some(SceneRt {
            size: target_size,
            tex,
            rtv: rtv.ok_or(D3d11Error::EmptySwapChain)?,
            srv,
        });
        Ok(())
    }

    fn ensure_glass_pyramid(&mut self) -> Result<(), D3d11Error> {
        let target_size = [self.width, self.height];
        if self
            .glass_pyramid
            .as_ref()
            .is_some_and(|p| p.size == target_size)
        {
            return Ok(());
        }
        // SAFETY: Allocates 4-level half..1/16 R8G8B8A8_UNORM pyramid on `self.device`.
        unsafe {
            let mut vec_levels = Vec::with_capacity(GLASS_LEVELS);
            for i in 0..GLASS_LEVELS {
                let (lw, lh) = pyramid_level_dims(self.width, self.height, i);
                let (tex, rtv, srv) = create_glass_tex(&self.device, lw, lh, true)?;
                vec_levels.push(GlassLevel {
                    _tex: tex,
                    rtv: rtv.ok_or(D3d11Error::EmptySwapChain)?,
                    srv,
                });
            }
            let levels: [GlassLevel; GLASS_LEVELS] = vec_levels
                .try_into()
                .map_err(|_| D3d11Error::EmptySwapChain)?;
            self.glass_pyramid = Some(GlassPyramid {
                size: target_size,
                levels,
            });
        }
        Ok(())
    }

    fn ensure_kawarp_cache(&mut self, w: u32, h: u32) -> Result<(), D3d11Error> {
        let target_size = [w.max(1), h.max(1)];
        if self
            .kawarp_cache
            .as_ref()
            .is_some_and(|c| c.size == target_size)
        {
            return Ok(());
        }
        // SAFETY: Allocates cached R8G8B8A8_UNORM offscreen Kawarp texture on `self.device`.
        let (tex, rtv, srv) =
            unsafe { create_glass_tex(&self.device, target_size[0], target_size[1], true)? };
        self.kawarp_cache = Some(KawarpCache {
            size: target_size,
            _tex: tex,
            rtv: rtv.ok_or(D3d11Error::EmptySwapChain)?,
            srv,
        });
        Ok(())
    }

    unsafe fn draw_kawarp_into(
        &self,
        dst_rtv: &ID3D11RenderTargetView,
        tex_srvs: (&ID3D11ShaderResourceView, &ID3D11ShaderResourceView),
        req: KawarpRequest,
        vp: D3D11_VIEWPORT,
        scissor: Option<RECT>,
        opaque: bool,
    ) -> Result<(), D3d11Error> {
        let cb = KawarpConstants {
            u_blend: req.blend,
            u_time: req.time,
            u_intensity: req.intensity,
            u_scale: req.scale,
            u_saturation: req.saturation,
            u_dim: req.dim,
            u_resolution: [vp.Width, vp.Height],
            u_contrast: req.contrast,
            u_dither: req.dither,
            u_rotate: req.rotate,
            u_alpha: req.alpha,
        };
        unsafe {
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            self.context.Map(
                &self.kawarp_cb,
                0,
                D3D11_MAP_WRITE_DISCARD,
                0,
                Some(&mut mapped),
            )?;
            copy_nonoverlapping(&cb, mapped.pData.cast::<KawarpConstants>(), 1);
            self.context.Unmap(&self.kawarp_cb, 0);

            self.context.PSSetShaderResources(0, Some(&[None, None]));
            let rtv_slice = [Some(dst_rtv.clone())];
            self.context.OMSetRenderTargets(Some(&rtv_slice), None);
            self.context.RSSetViewports(Some(&[vp]));
            if let Some(sc) = scissor {
                self.context.RSSetState(&self.rasterizer_state);
                self.context.RSSetScissorRects(Some(&[sc]));
            } else {
                self.context.RSSetState(&self.no_scissor_rast);
            }
            let blend = if opaque {
                &self.opaque_blend_state
            } else {
                &self.blend_state
            };
            self.context.OMSetBlendState(blend, None, u32::MAX);
            self.context.IASetInputLayout(None);
            self.context
                .IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            self.context.VSSetShader(&self.kawarp_vs, None);
            let cb_opt = [Some(self.kawarp_cb.clone())];
            self.context.VSSetConstantBuffers(0, Some(&cb_opt));
            self.context.PSSetShader(&self.kawarp_ps, None);
            self.context.PSSetConstantBuffers(0, Some(&cb_opt));
            self.context
                .PSSetSamplers(0, Some(&[Some(self.linear_sampler.clone())]));
            self.context.PSSetShaderResources(
                0,
                Some(&[Some(tex_srvs.0.clone()), Some(tex_srvs.1.clone())]),
            );
            self.context.Draw(KAWARP_VERTEX_COUNT, 0);
            self.context.PSSetShaderResources(0, Some(&[None, None]));
        }
        Ok(())
    }

    unsafe fn render_kawarp_direct(
        &self,
        main_rtv: &ID3D11RenderTargetView,
        req: KawarpRequest,
        scissor: RECT,
        ppp: f32,
    ) -> Result<(), D3d11Error> {
        let (Some(tex_a), Some(tex_b)) =
            (self.textures.get(&req.tex_a), self.textures.get(&req.tex_b))
        else {
            return Ok(());
        };
        let ppp = ppp.max(0.1);
        let vp = D3D11_VIEWPORT {
            TopLeftX: (req.rect.min.x * ppp).round(),
            TopLeftY: (req.rect.min.y * ppp).round(),
            Width: (req.rect.width() * ppp).round().max(1.0),
            Height: (req.rect.height() * ppp).round().max(1.0),
            MinDepth: 0.0,
            MaxDepth: 1.0,
        };
        unsafe {
            self.draw_kawarp_into(
                main_rtv,
                (&tex_a.srv, &tex_b.srv),
                req,
                vp,
                Some(scissor),
                false,
            )
        }
    }

    unsafe fn render_kawarp_cached(
        &mut self,
        main_rtv: &ID3D11RenderTargetView,
        req: KawarpRequest,
        scissor: RECT,
        ppp: f32,
        refresh: bool,
    ) -> Result<(), D3d11Error> {
        let (Some(tex_a_srv), Some(tex_b_srv)) = (
            self.textures.get(&req.tex_a).map(|t| t.srv.clone()),
            self.textures.get(&req.tex_b).map(|t| t.srv.clone()),
        ) else {
            return Ok(());
        };
        let ppp = ppp.max(0.1);
        let vp_x = (req.rect.min.x * ppp).round();
        let vp_y = (req.rect.min.y * ppp).round();
        let vp_w = (req.rect.width() * ppp).round().max(1.0) as u32;
        let vp_h = (req.rect.height() * ppp).round().max(1.0) as u32;
        self.ensure_kawarp_cache(vp_w, vp_h)?;
        let (cache_rtv, cache_srv) = {
            let Some(ref cache) = self.kawarp_cache else {
                return Ok(());
            };
            (cache.rtv.clone(), cache.srv.clone())
        };

        unsafe {
            if refresh {
                let cache_vp = D3D11_VIEWPORT {
                    TopLeftX: 0.0,
                    TopLeftY: 0.0,
                    Width: vp_w as f32,
                    Height: vp_h as f32,
                    MinDepth: 0.0,
                    MaxDepth: 1.0,
                };
                self.draw_kawarp_into(
                    &cache_rtv,
                    (&tex_a_srv, &tex_b_srv),
                    req,
                    cache_vp,
                    None,
                    true,
                )?;
            }

            let blit_cb = GlassPassConstants {
                u_src: [0.0, 0.0, 1.0, 1.0],
                u_lim: [0.0, 0.0, 1.0, 1.0],
                u_step: [0.0, 0.0],
                _pad: [0.0, 0.0],
            };
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            self.context.Map(
                &self.pass_cb,
                0,
                D3D11_MAP_WRITE_DISCARD,
                0,
                Some(&mut mapped),
            )?;
            copy_nonoverlapping(&blit_cb, mapped.pData.cast::<GlassPassConstants>(), 1);
            self.context.Unmap(&self.pass_cb, 0);

            self.context.PSSetShaderResources(0, Some(&[None, None]));
            let rtv_slice = [Some(main_rtv.clone())];
            self.context.OMSetRenderTargets(Some(&rtv_slice), None);
            let dst_vp = D3D11_VIEWPORT {
                TopLeftX: vp_x,
                TopLeftY: vp_y,
                Width: vp_w as f32,
                Height: vp_h as f32,
                MinDepth: 0.0,
                MaxDepth: 1.0,
            };
            self.context.RSSetViewports(Some(&[dst_vp]));
            self.context.RSSetState(&self.rasterizer_state);
            self.context.RSSetScissorRects(Some(&[scissor]));
            self.context
                .OMSetBlendState(&self.blend_state, None, u32::MAX);
            self.context.IASetInputLayout(None);
            self.context
                .IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            self.context.VSSetShader(&self.glass_vs, None);
            self.context.PSSetShader(&self.glass_blit_ps, None);
            let cb_opt = [Some(self.pass_cb.clone())];
            self.context.PSSetConstantBuffers(0, Some(&cb_opt));
            self.context
                .PSSetSamplers(0, Some(&[Some(self.nearest_sampler.clone())]));
            self.context
                .PSSetShaderResources(0, Some(&[Some(cache_srv)]));
            self.context.Draw(3, 0);
            self.context.PSSetShaderResources(0, Some(&[None]));
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn run_glass_pass(
        &self,
        ps: &ID3D11PixelShader,
        src_srv: &ID3D11ShaderResourceView,
        dst_rtv: &ID3D11RenderTargetView,
        vp_x: i32,
        vp_y: i32,
        vp_w: i32,
        vp_h: i32,
        cb: &GlassPassConstants,
    ) -> Result<(), D3d11Error> {
        unsafe {
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            self.context.Map(
                &self.pass_cb,
                0,
                D3D11_MAP_WRITE_DISCARD,
                0,
                Some(&mut mapped),
            )?;
            copy_nonoverlapping(cb, mapped.pData.cast::<GlassPassConstants>(), 1);
            self.context.Unmap(&self.pass_cb, 0);

            self.context.PSSetShaderResources(0, Some(&[None]));
            let rtv_slice = [Some(dst_rtv.clone())];
            self.context.OMSetRenderTargets(Some(&rtv_slice), None);
            let vp = D3D11_VIEWPORT {
                TopLeftX: vp_x as f32,
                TopLeftY: vp_y as f32,
                Width: vp_w as f32,
                Height: vp_h as f32,
                MinDepth: 0.0,
                MaxDepth: 1.0,
            };
            self.context.RSSetViewports(Some(&[vp]));
            self.context.PSSetShader(ps, None);
            let cb_opt = [Some(self.pass_cb.clone())];
            self.context.PSSetConstantBuffers(0, Some(&cb_opt));
            let srv_opt = [Some(src_srv.clone())];
            self.context.PSSetShaderResources(0, Some(&srv_opt));
            self.context.Draw(3, 0);
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn draw_glass_show(
        &self,
        main_rtv: &ID3D11RenderTargetView,
        blur_srv: &ID3D11ShaderResourceView,
        u_src: [f32; 4],
        u_lim: [f32; 4],
        req: FrostedGlassRequest,
        plan: KawasePlan,
        scissor: RECT,
        ppp: f32,
        edges: KawaseEdges,
    ) -> Result<(), D3d11Error> {
        let show = GlassShowConstants {
            u_src,
            u_lim,
            u_size: [plan.vp_w as f32, plan.vp_h as f32],
            u_radius: req.corner_radius * ppp,
            u_opacity: req.opacity,
            u_saturate: req.saturate,
            u_contrast: req.contrast,
            u_fade: edges.fade * ppp,
            u_bright: edges.bright,
            u_feather: edges.feather * ppp,
            _pad: [0.0; 3],
        };
        unsafe {
            let mut mapped_show = D3D11_MAPPED_SUBRESOURCE::default();
            self.context.Map(
                &self.show_cb,
                0,
                D3D11_MAP_WRITE_DISCARD,
                0,
                Some(&mut mapped_show),
            )?;
            copy_nonoverlapping(&show, mapped_show.pData.cast::<GlassShowConstants>(), 1);
            self.context.Unmap(&self.show_cb, 0);

            self.context.IASetInputLayout(None);
            self.context
                .IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            self.context.VSSetShader(&self.glass_vs, None);
            self.context
                .PSSetSamplers(0, Some(&[Some(self.linear_sampler.clone())]));
            self.context.PSSetShaderResources(0, Some(&[None]));
            let rtv_slice = [Some(main_rtv.clone())];
            self.context.OMSetRenderTargets(Some(&rtv_slice), None);
            let glass_vp = D3D11_VIEWPORT {
                TopLeftX: plan.vp_left as f32,
                TopLeftY: plan.vp_top as f32,
                Width: plan.vp_w as f32,
                Height: plan.vp_h as f32,
                MinDepth: 0.0,
                MaxDepth: 1.0,
            };
            self.context.RSSetViewports(Some(&[glass_vp]));
            self.context.RSSetState(&self.rasterizer_state);
            self.context.RSSetScissorRects(Some(&[scissor]));
            self.context
                .OMSetBlendState(&self.blend_state, None, u32::MAX);
            self.context.PSSetShader(&self.glass_show_ps, None);
            let cb_opt = [Some(self.show_cb.clone())];
            self.context.PSSetConstantBuffers(0, Some(&cb_opt));
            let srv_opt = [Some(blur_srv.clone())];
            self.context.PSSetShaderResources(0, Some(&srv_opt));
            self.context.Draw(3, 0);
            self.context.PSSetShaderResources(0, Some(&[None]));
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn render_cached_frosted_glass(
        &self,
        main_rtv: &ID3D11RenderTargetView,
        slot_idx: usize,
        req: FrostedGlassRequest,
        plan: KawasePlan,
        scissor: RECT,
        ppp: f32,
        edges: KawaseEdges,
    ) -> Result<(), D3d11Error> {
        let Some(slot) = self.glass_cache.get(slot_idx) else {
            return Ok(());
        };
        let (u_src, u_lim) = slot_uv_src_and_lim(
            &plan,
            self.width as i32,
            self.height as i32,
            slot.meta.key.region0,
            edges.contained,
        );
        unsafe {
            self.draw_glass_show(
                main_rtv,
                &slot.srv,
                u_src,
                u_lim,
                req,
                plan,
                scissor,
                ppp,
                edges,
            )
        }
    }

    unsafe fn store_glass_cache_slot(
        &mut self,
        src_level0_tex: &ID3D11Texture2D,
        key: GlassCacheKey,
        now: Instant,
    ) -> Result<(), D3d11Error> {
        let [a0, b0, c0, d0] = key.region0;
        let reg_w = (c0 - a0) as u32;
        let reg_h = (d0 - b0) as u32;
        if reg_w == 0 || reg_h == 0 {
            return Ok(());
        }
        let target_sz = [reg_w, reg_h];
        let slot_idx = if let Some(idx) = self
            .glass_cache
            .iter()
            .position(|s| !s.meta.used_this_frame && s.meta.key == key && s.size == target_sz)
        {
            self.glass_cache[idx].meta.rendered_at = now;
            self.glass_cache[idx].meta.used_this_frame = true;
            idx
        } else if let Some(idx) = self
            .glass_cache
            .iter()
            .position(|s| !s.meta.used_this_frame && s.size == target_sz)
        {
            self.glass_cache[idx].meta = GlassCacheMeta {
                key,
                rendered_at: now,
                used_this_frame: true,
            };
            idx
        } else {
            let evict_idx = if self.glass_cache.len() >= MAX_GLASS_CACHE_SLOTS {
                let Some(evict) = self
                    .glass_cache
                    .iter()
                    .position(|s| !s.meta.used_this_frame)
                else {
                    return Ok(());
                };
                Some(evict)
            } else {
                None
            };
            let (tex, _, srv) = unsafe { create_glass_tex(&self.device, reg_w, reg_h, false)? };
            let new_slot = GlassCacheSlot {
                meta: GlassCacheMeta {
                    key,
                    rendered_at: now,
                    used_this_frame: true,
                },
                size: target_sz,
                tex,
                srv,
            };
            if let Some(evict) = evict_idx {
                // Overwrite in-place so pre-bound `cached_slot` indices later in `scratch_ops` never shift.
                self.glass_cache[evict] = new_slot;
                evict
            } else {
                self.glass_cache.push(new_slot);
                self.glass_cache.len() - 1
            }
        };

        let src_box = D3D11_BOX {
            left: a0 as u32,
            top: b0 as u32,
            front: 0,
            right: c0 as u32,
            bottom: d0 as u32,
            back: 1,
        };
        unsafe {
            self.context.PSSetShaderResources(0, Some(&[None]));
            self.context.OMSetRenderTargets(None, None);
            self.context.CopySubresourceRegion(
                &self.glass_cache[slot_idx].tex,
                0,
                0,
                0,
                0,
                src_level0_tex,
                0,
                Some(&src_box),
            );
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn render_frosted_glass(
        &mut self,
        main_rtv: &ID3D11RenderTargetView,
        scene_srv: &ID3D11ShaderResourceView,
        req: FrostedGlassRequest,
        plan: KawasePlan,
        scissor: RECT,
        ppp: f32,
        edges: KawaseEdges,
        save_cache: Option<(GlassCacheKey, Instant)>,
    ) -> Result<(), D3d11Error> {
        self.ensure_glass_pyramid()?;
        let (level0_tex, level0_srv) = {
            let Some(ref pyr) = self.glass_pyramid else {
                return Ok(());
            };
            let sw = self.width as i32;
            let sh = self.height as i32;

            unsafe {
                self.context.IASetInputLayout(None);
                self.context
                    .IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
                self.context.VSSetShader(&self.glass_vs, None);
                self.context
                    .PSSetSamplers(0, Some(&[Some(self.linear_sampler.clone())]));
                self.context
                    .OMSetBlendState(&self.opaque_blend_state, None, u32::MAX);
                self.context.RSSetState(&self.no_scissor_rast);

                // Unbind main_rtv before reading offscreen scene_srv into level 0 (1/2 res).
                self.context.PSSetShaderResources(0, Some(&[None]));
                self.context.OMSetRenderTargets(None, None);

                let (a0, b0, c0, d0) = plan.level_region(0);
                let (u_src, u_lim) = plan.backbuffer_src_and_lim(sw, sh, edges.contained);
                self.run_glass_pass(
                    &self.glass_blit_ps,
                    scene_srv,
                    &pyr.levels[0].rtv,
                    a0,
                    b0,
                    c0 - a0,
                    d0 - b0,
                    &GlassPassConstants {
                        u_src,
                        u_lim,
                        u_step: [0.0, 0.0],
                        _pad: [0.0, 0.0],
                    },
                )?;

                // 2. GLASS_DOWN for i in 1..n: 5-tap (center * 4 + 4 diagonals) / 8.
                for i in 1..plan.n {
                    let (a, b, c, d) = plan.level_region(i);
                    let (w, h) = KawasePlan::tex_size(sw, sh, i - 1);
                    self.run_glass_pass(
                        &self.glass_down_ps,
                        &pyr.levels[i - 1].srv,
                        &pyr.levels[i].rtv,
                        a,
                        b,
                        c - a,
                        d - b,
                        &GlassPassConstants {
                            u_src: plan.src_box(sw, sh, i - 1),
                            u_lim: plan.u_lim(sw, sh, i - 1, edges.contained),
                            u_step: [plan.offset / w, plan.offset / h],
                            _pad: [0.0, 0.0],
                        },
                    )?;
                }

                // 3. GLASS_UP for i in (0..n-1).rev(): 8-tap Dual Kawase tent / 12.
                for i in (0..plan.n.saturating_sub(1)).rev() {
                    let (a, b, c, d) = plan.level_region(i);
                    let (w, h) = KawasePlan::tex_size(sw, sh, i + 1);
                    self.run_glass_pass(
                        &self.glass_up_ps,
                        &pyr.levels[i + 1].srv,
                        &pyr.levels[i].rtv,
                        a,
                        b,
                        c - a,
                        d - b,
                        &GlassPassConstants {
                            u_src: plan.src_box(sw, sh, i + 1),
                            u_lim: plan.u_lim(sw, sh, i + 1, edges.contained),
                            u_step: [plan.offset * 0.5 / w, plan.offset * 0.5 / h],
                            _pad: [0.0, 0.0],
                        },
                    )?;
                }
            }
            (pyr.levels[0]._tex.clone(), pyr.levels[0].srv.clone())
        };

        if let Some((key, now)) = save_cache {
            unsafe {
                self.store_glass_cache_slot(&level0_tex, key, now)?;
            }
        }

        let sw = self.width as i32;
        let sh = self.height as i32;
        let (w0, h0) = KawasePlan::tex_size(sw, sh, 0);
        let show_src = [
            plan.vp_left as f32 * 0.5 / w0,
            plan.vp_top as f32 * 0.5 / h0,
            (plan.vp_left + plan.vp_w) as f32 * 0.5 / w0,
            (plan.vp_top + plan.vp_h) as f32 * 0.5 / h0,
        ];
        let show_lim = plan.u_lim(sw, sh, 0, edges.contained);
        unsafe {
            self.draw_glass_show(
                main_rtv,
                &level0_srv,
                show_src,
                show_lim,
                req,
                plan,
                scissor,
                ppp,
                edges,
            )
        }
    }

    fn ensure_vertex_buffer(&mut self, needed: usize) -> Result<(), D3d11Error> {
        if needed <= self.vertex_capacity && self.vertex_buffer.is_some() {
            return Ok(());
        }
        let cap = needed.max(4096).next_power_of_two();
        let desc = D3D11_BUFFER_DESC {
            ByteWidth: (cap * size_of::<GpuVertex>()) as u32,
            Usage: D3D11_USAGE_DYNAMIC,
            BindFlags: D3D11_BIND_VERTEX_BUFFER.0 as u32,
            CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
            MiscFlags: 0,
            StructureByteStride: 0,
        };
        let mut buf: Option<ID3D11Buffer> = None;
        // SAFETY: Valid dynamic vertex buffer descriptor.
        unsafe {
            self.device.CreateBuffer(&desc, None, Some(&mut buf))?;
        }
        self.vertex_buffer = buf;
        self.vertex_capacity = cap;
        Ok(())
    }

    fn ensure_index_buffer(&mut self, needed: usize) -> Result<(), D3d11Error> {
        if needed <= self.index_capacity && self.index_buffer.is_some() {
            return Ok(());
        }
        let cap = needed.max(8192).next_power_of_two();
        let desc = D3D11_BUFFER_DESC {
            ByteWidth: (cap * size_of::<u32>()) as u32,
            Usage: D3D11_USAGE_DYNAMIC,
            BindFlags: D3D11_BIND_INDEX_BUFFER.0 as u32,
            CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
            MiscFlags: 0,
            StructureByteStride: 0,
        };
        let mut buf: Option<ID3D11Buffer> = None;
        // SAFETY: Valid dynamic index buffer descriptor.
        unsafe {
            self.device.CreateBuffer(&desc, None, Some(&mut buf))?;
        }
        self.index_buffer = buf;
        self.index_capacity = cap;
        Ok(())
    }

    fn upload_texture(
        &mut self,
        id: egui::TextureId,
        delta: &egui::epaint::ImageDelta,
    ) -> Result<(), D3d11Error> {
        let [w, h] = delta.image.size();
        if w == 0 || h == 0 {
            return Ok(());
        }

        self.scratch_rgba.clear();
        self.scratch_rgba.reserve(w * h * 4);
        match &delta.image {
            egui::ImageData::Color(image) => {
                for px in &image.pixels {
                    self.scratch_rgba.extend_from_slice(&px.to_array());
                }
            }
            egui::ImageData::Font(image) => {
                for px in image.srgba_pixels(None) {
                    self.scratch_rgba.extend_from_slice(&px.to_array());
                }
            }
        }

        let nearest = matches!(delta.options.magnification, egui::TextureFilter::Nearest);
        let width_u32 = w as u32;
        let height_u32 = h as u32;
        let row_pitch = width_u32 * 4;

        let rev = self.next_tex_rev;
        self.next_tex_rev = self.next_tex_rev.wrapping_add(1);

        if let Some([x, y]) = delta.pos {
            if let Some(existing) = self.textures.get_mut(&id) {
                let x_u32 = x as u32;
                let y_u32 = y as u32;
                if x_u32 + width_u32 <= existing.width && y_u32 + height_u32 <= existing.height {
                    let dst_box = D3D11_BOX {
                        left: x_u32,
                        top: y_u32,
                        front: 0,
                        right: x_u32 + width_u32,
                        bottom: y_u32 + height_u32,
                        back: 1,
                    };
                    // SAFETY: Subresource update box stays strictly within existing texture bounds.
                    unsafe {
                        self.context.UpdateSubresource(
                            &existing.texture,
                            0,
                            Some(&dst_box),
                            self.scratch_rgba.as_ptr().cast(),
                            row_pitch,
                            0,
                        );
                    }
                    existing.nearest = nearest;
                    existing.rev = rev;
                    return Ok(());
                }
            }
        }

        let tex_desc = D3D11_TEXTURE2D_DESC {
            Width: width_u32,
            Height: height_u32,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let init_data = D3D11_SUBRESOURCE_DATA {
            pSysMem: self.scratch_rgba.as_ptr().cast(),
            SysMemPitch: row_pitch,
            SysMemSlicePitch: 0,
        };

        let mut texture: Option<ID3D11Texture2D> = None;
        let mut srv: Option<ID3D11ShaderResourceView> = None;
        // SAFETY: Initial texture data matches `Width * Height * 4` bytes with exact `SysMemPitch`.
        unsafe {
            self.device
                .CreateTexture2D(&tex_desc, Some(&init_data), Some(&mut texture))?;
            let texture_obj = texture.ok_or(D3d11Error::EmptySwapChain)?;
            let srv_desc = D3D11_SHADER_RESOURCE_VIEW_DESC {
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                ViewDimension: D3D11_SRV_DIMENSION_TEXTURE2D,
                Anonymous: D3D11_SHADER_RESOURCE_VIEW_DESC_0 {
                    Texture2D: D3D11_TEX2D_SRV {
                        MostDetailedMip: 0,
                        MipLevels: 1,
                    },
                },
            };
            self.device
                .CreateShaderResourceView(&texture_obj, Some(&srv_desc), Some(&mut srv))?;
            let srv_obj = srv.ok_or(D3d11Error::EmptySwapChain)?;
            self.textures.insert(
                id,
                D3d11Texture {
                    texture: texture_obj,
                    srv: srv_obj,
                    width: width_u32,
                    height: height_u32,
                    nearest,
                    rev,
                },
            );
        }

        Ok(())
    }
}

unsafe fn create_dynamic_cb(
    device: &ID3D11Device,
    byte_width: u32,
) -> Result<ID3D11Buffer, D3d11Error> {
    let cb_desc = D3D11_BUFFER_DESC {
        ByteWidth: byte_width,
        Usage: D3D11_USAGE_DYNAMIC,
        BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
        CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
        MiscFlags: 0,
        StructureByteStride: 0,
    };
    let mut buf: Option<ID3D11Buffer> = None;
    unsafe {
        device.CreateBuffer(&cb_desc, None, Some(&mut buf))?;
    }
    buf.ok_or(D3d11Error::EmptySwapChain)
}

unsafe fn create_glass_tex(
    device: &ID3D11Device,
    width: u32,
    height: u32,
    render_target: bool,
) -> Result<
    (
        ID3D11Texture2D,
        Option<ID3D11RenderTargetView>,
        ID3D11ShaderResourceView,
    ),
    D3d11Error,
> {
    let bind_flags = if render_target {
        (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32
    } else {
        D3D11_BIND_SHADER_RESOURCE.0 as u32
    };
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width.max(1),
        Height: height.max(1),
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_R8G8B8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: bind_flags,
        CPUAccessFlags: 0,
        MiscFlags: 0,
    };
    let mut tex: Option<ID3D11Texture2D> = None;
    unsafe {
        device.CreateTexture2D(&desc, None, Some(&mut tex))?;
    }
    let tex = tex.ok_or(D3d11Error::EmptySwapChain)?;
    let rtv = if render_target {
        let mut r: Option<ID3D11RenderTargetView> = None;
        unsafe {
            device.CreateRenderTargetView(&tex, None, Some(&mut r))?;
        }
        Some(r.ok_or(D3d11Error::EmptySwapChain)?)
    } else {
        None
    };
    let srv_desc = D3D11_SHADER_RESOURCE_VIEW_DESC {
        Format: DXGI_FORMAT_R8G8B8A8_UNORM,
        ViewDimension: D3D11_SRV_DIMENSION_TEXTURE2D,
        Anonymous: D3D11_SHADER_RESOURCE_VIEW_DESC_0 {
            Texture2D: D3D11_TEX2D_SRV {
                MostDetailedMip: 0,
                MipLevels: 1,
            },
        },
    };
    let mut srv: Option<ID3D11ShaderResourceView> = None;
    unsafe {
        device.CreateShaderResourceView(&tex, Some(&srv_desc), Some(&mut srv))?;
    }
    let srv = srv.ok_or(D3d11Error::EmptySwapChain)?;
    Ok((tex, rtv, srv))
}

unsafe fn create_rtv(
    device: &ID3D11Device,
    swap_chain: &IDXGISwapChain1,
) -> Result<(ID3D11Texture2D, ID3D11RenderTargetView), D3d11Error> {
    let back_buffer: ID3D11Texture2D = unsafe { swap_chain.GetBuffer(0)? };
    let mut rtv: Option<ID3D11RenderTargetView> = None;
    unsafe {
        device.CreateRenderTargetView(&back_buffer, None, Some(&mut rtv))?;
    }
    Ok((back_buffer, rtv.ok_or(D3d11Error::EmptySwapChain)?))
}

unsafe fn create_sampler(
    device: &ID3D11Device,
    filter: windows::Win32::Graphics::Direct3D11::D3D11_FILTER,
) -> Result<ID3D11SamplerState, D3d11Error> {
    let desc = D3D11_SAMPLER_DESC {
        Filter: filter,
        AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
        AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
        AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
        MipLODBias: 0.0,
        MaxAnisotropy: 1,
        ComparisonFunc: D3D11_COMPARISON_ALWAYS,
        BorderColor: [0.0; 4],
        MinLOD: 0.0,
        MaxLOD: f32::MAX,
    };
    let mut sampler: Option<ID3D11SamplerState> = None;
    unsafe {
        device.CreateSamplerState(&desc, Some(&mut sampler))?;
    }
    sampler.ok_or(D3d11Error::EmptySwapChain)
}

impl Drop for D3d11Renderer {
    fn drop(&mut self) {
        // SAFETY: Unbind pipeline state before releasing COM objects on teardown.
        unsafe {
            self.context.ClearState();
            self.context.Flush();
        }
        self.textures.clear();
        self.scene_rt = None;
        self.glass_pyramid = None;
        self.kawarp_cache = None;
        self.glass_cache.clear();
        self.rtv = None;
        self.back_buffer = None;
        self.vertex_buffer = None;
        self.index_buffer = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full_scissor(w: i32, h: i32) -> RECT {
        RECT {
            left: 0,
            top: 0,
            right: w,
            bottom: h,
        }
    }

    #[test]
    fn pyramid_levels_match_half_through_one_sixteenth_swapchain_dims() {
        assert_eq!(GLASS_LEVELS, 4);
        assert_eq!(size_of::<GlassPassConstants>(), 48);
        assert_eq!(size_of::<GlassShowConstants>(), 80);
        assert_eq!(size_of::<KawarpConstants>(), 48);
        let dims: Vec<(u32, u32)> = (0..GLASS_LEVELS)
            .map(|i| pyramid_level_dims(1920, 1080, i))
            .collect();
        assert_eq!(dims, vec![(960, 540), (480, 270), (240, 135), (120, 67)]);
        assert_eq!(pyramid_level_dims(3, 2, 3), (1, 1));
    }

    #[test]
    fn dual_kawase_n_offset_snap_and_u_lim_math_match_reference() {
        // Better-YTM floating player bar: blur_px = 16.0 at 1.0x DPI -> sigma = 16.0, n = 4, snap = 16.
        let plan = compute_kawase_plan(
            egui::Rect::from_min_max(egui::pos2(16.0, 982.0), egui::pos2(1904.0, 1072.0)),
            full_scissor(1920, 1080),
            16.0,
            1.0,
            1.0,
            [1920, 1080],
            false,
        )
        .expect("visible glass rect");

        assert_eq!(plan.n, 4);
        assert_eq!(plan.snap, 16);
        assert!((plan.offset - (16.0 / 12.0)).abs() < 1e-5);
        assert_eq!(plan.pad, 40 + 32);
        assert_eq!(plan.x0 % plan.snap, 0);
        assert_eq!(plan.y0 % plan.snap, 0);
        assert_eq!(plan.x0, 0);
        assert_eq!(plan.x1, 1920);
        assert_eq!(plan.y0, ((982 - 72) / 16) * 16);
        assert_eq!(plan.y1, 1080);
        assert!(
            (plan.x1 - plan.x0) * (plan.y1 - plan.y0) < (1920 * 1080) / 4,
            "sub-region must stay scoped to bar + halo, never full-screen"
        );

        // Uncontained u_lim insets half a texel inside the rendered sub-region at every level.
        for lv in 0..plan.n {
            let src = plan.src_box(1920, 1080, lv);
            let lim = plan.u_lim(1920, 1080, lv, false);
            assert!(lim[0] > src[0] && lim[2] < src[2]);
            assert!(lim[1] > src[1] && lim[3] < src[3]);
            assert!(lim[0] <= lim[2] && lim[1] <= lim[3]);
        }

        // Contained frost sets pad = 0 and clamps u_lim strictly inside the panel box.
        let contained = compute_kawase_plan(
            egui::Rect::from_min_max(egui::pos2(100.0, 200.0), egui::pos2(500.0, 260.0)),
            full_scissor(1920, 1080),
            25.0,
            0.85,
            1.25,
            [1920, 1080],
            true,
        )
        .expect("contained rect");
        assert_eq!(contained.pad, 0);
        assert_eq!(contained.n, 4);
        let lim0 = contained.u_lim(1920, 1080, 0, true);
        let (w0, h0) = KawasePlan::tex_size(1920, 1080, 0);
        assert!((lim0[0] - ((125.0 * 0.5 + 0.5) / w0)).abs() < 1e-5);
        assert!((lim0[2] - ((625.0 * 0.5 - 0.5) / w0)).abs() < 1e-5);
        assert!((lim0[1] - ((250.0 * 0.5 + 0.5) / h0)).abs() < 1e-5);
        assert!((lim0[3] - ((325.0 * 0.5 - 0.5) / h0)).abs() < 1e-5);

        // Small blur (sigma = 1.2) -> n = 1, offset = 0.8; large blur (sigma = 40) -> n = 4, offset = 2.0.
        let tiny = compute_kawase_plan(
            egui::Rect::from_min_size(egui::pos2(20.0, 20.0), egui::vec2(120.0, 40.0)),
            full_scissor(1280, 720),
            1.2,
            1.0,
            1.0,
            [1280, 720],
            false,
        )
        .expect("tiny blur");
        assert_eq!(tiny.n, 1);
        assert!((tiny.offset - 0.8).abs() < 1e-5);

        let strong = compute_kawase_plan(
            egui::Rect::from_min_size(egui::pos2(20.0, 20.0), egui::vec2(120.0, 40.0)),
            full_scissor(1280, 720),
            28.0,
            1.0,
            1.5,
            [1280, 720],
            false,
        )
        .expect("strong blur");
        assert_eq!(strong.n, 4);
        assert!((strong.offset - 2.0).abs() < 1e-5);
    }

    #[test]
    fn compute_kawase_plan_skips_invisible_offscreen_or_zero_opacity_rects() {
        let sc = full_scissor(1280, 720);
        // Off-screen rect
        assert_eq!(
            compute_kawase_plan(
                egui::Rect::from_min_max(egui::pos2(1300.0, 10.0), egui::pos2(1400.0, 60.0)),
                sc,
                16.0,
                1.0,
                1.0,
                [1280, 720],
                false,
            ),
            None
        );
        // Clipped out by scissor (e.g. scrolled/hidden drawer)
        let tight_scissor = RECT {
            left: 0,
            top: 0,
            right: 200,
            bottom: 200,
        };
        assert_eq!(
            compute_kawase_plan(
                egui::Rect::from_min_max(egui::pos2(300.0, 300.0), egui::pos2(500.0, 380.0)),
                tight_scissor,
                16.0,
                1.0,
                1.0,
                [1280, 720],
                false,
            ),
            None
        );
        // Zero opacity or zero blur
        assert_eq!(
            compute_kawase_plan(
                egui::Rect::from_min_max(egui::pos2(10.0, 10.0), egui::pos2(200.0, 60.0)),
                sc,
                16.0,
                0.0,
                1.0,
                [1280, 720],
                false,
            ),
            None
        );
        assert_eq!(
            compute_kawase_plan(
                egui::Rect::from_min_max(egui::pos2(10.0, 10.0), egui::pos2(200.0, 60.0)),
                sc,
                0.0,
                1.0,
                1.0,
                [1280, 720],
                false,
            ),
            None
        );
    }

    #[test]
    fn d3d11_device_validates_all_dual_kawase_dxbc_shaders() {
        use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_WARP;
        unsafe {
            let mut device: Option<ID3D11Device> = None;
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_WARP,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_SINGLETHREADED,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                None,
            )
            .expect("WARP D3D11 device");
            let dev = device.expect("device instance");

            let mut vs: Option<ID3D11VertexShader> = None;
            dev.CreateVertexShader(GLASS_VS_DXBC, None, Some(&mut vs))
                .expect("glass_vs.cso valid");
            assert!(vs.is_some());

            let mut kawarp_vs: Option<ID3D11VertexShader> = None;
            dev.CreateVertexShader(KAWARP_VS_DXBC, None, Some(&mut kawarp_vs))
                .expect("kawarp_vs.cso valid");
            assert!(kawarp_vs.is_some());

            for (name, dxbc) in [
                ("glass_blit_ps.cso", GLASS_BLIT_PS_DXBC),
                ("glass_down_ps.cso", GLASS_DOWN_PS_DXBC),
                ("glass_up_ps.cso", GLASS_UP_PS_DXBC),
                ("glass_show_ps.cso", GLASS_SHOW_PS_DXBC),
                ("kawarp_ps.cso", KAWARP_PS_DXBC),
            ] {
                let mut ps: Option<ID3D11PixelShader> = None;
                dev.CreatePixelShader(dxbc, None, Some(&mut ps))
                    .unwrap_or_else(|e| panic!("{name} rejected by D3D11: {e}"));
                assert!(ps.is_some(), "{name} returned null shader");
            }
        }
    }

    fn sample_kawarp_keys(
        size: [u32; 2],
        visual_sig: u64,
        clear_luma: f32,
        tex_rev: u64,
        time: f32,
    ) -> (KawarpInvalidationKey, KawarpUniformKey) {
        let c = clear_luma.to_bits();
        (
            KawarpInvalidationKey {
                target_size: size,
                vp: [0, 0, size[0] as i32, size[1] as i32],
                visual_sig,
                clear_rgba_bits: [c, c, c, 1.0_f32.to_bits()],
                tex_a: egui::TextureId::Managed(1),
                tex_a_rev: tex_rev,
                tex_b: egui::TextureId::Managed(2),
                tex_b_rev: 1,
                crossfade_active: false,
                saturation_bits: 1.6_f32.to_bits(),
                contrast_bits: 1.0_f32.to_bits(),
                dither_bits: 0.006_f32.to_bits(),
                intensity_bits: 0.9_f32.to_bits(),
                steady_dim_bits: 0.65_f32.to_bits(),
                steady_alpha_bits: 1.0_f32.to_bits(),
            },
            KawarpUniformKey {
                blend_bits: 1.0_f32.to_bits(),
                time_bits: time.to_bits(),
                scale_bits: 1.2_f32.to_bits(),
                dim_bits: 0.65_f32.to_bits(),
                alpha_bits: 1.0_f32.to_bits(),
                rotate_bits: 0.0_f32.to_bits(),
            },
        )
    }

    #[test]
    fn kawarp_throttle_caps_144hz_scroll_to_36fps_and_invalidates_immediately() {
        let mut throttle = KawarpThrottle::default();
        let t0 = Instant::now();
        let tick_144hz = Duration::from_micros(6_944);

        // 1. Over 144 frames (~1.0s) of 144 Hz scrolling with advancing shader time,
        // Kawarp executes at ~36 FPS (every 4th 144 Hz VSync tick >= 27ms) instead of 144 times.
        let mut refreshes = 0_usize;
        for frame in 0..144_u32 {
            let now = t0 + tick_144hz * frame;
            let (inv, uni) = sample_kawarp_keys([1920, 1080], 100, 0.05, 1, frame as f32 * 0.007);
            let decision = throttle.decide(now, true, inv, uni);
            if frame == 0 || frame == 4 {
                assert!(
                    matches!(decision, CacheDecision::Refresh { .. }),
                    "frame {frame} should refresh Kawarp cache"
                );
            } else if (1..=3).contains(&frame) {
                assert_eq!(
                    decision,
                    CacheDecision::Reuse,
                    "intermediate 144 Hz frame {frame} (<27ms) must reuse cached Kawarp texture"
                );
            }
            if matches!(decision, CacheDecision::Refresh { .. }) {
                refreshes += 1;
            }
        }
        assert!(
            (35..=37).contains(&refreshes),
            "expected ~36 Kawarp passes across 144 scroll frames, got {refreshes}"
        );

        // 2. Immediate invalidation mid-window (+7ms after a refresh, well below 27ms):
        let base = t0 + Duration::from_secs(2);
        let (inv0, uni0) = sample_kawarp_keys([1920, 1080], 100, 0.05, 1, 2.0);
        assert!(matches!(
            throttle.decide(base, true, inv0, uni0),
            CacheDecision::Refresh { .. }
        ));

        // 2a. Viewport resize at +7ms -> immediate refresh.
        let (inv_resize, uni1) = sample_kawarp_keys([2560, 1440], 100, 0.05, 1, 2.007);
        assert_eq!(
            throttle.decide(base + Duration::from_millis(7), true, inv_resize, uni1),
            CacheDecision::Refresh { invalidated: true },
            "viewport resize must invalidate Kawarp cache immediately"
        );

        // 2b. Track / artwork in-place ping-pong upload (tex_a_rev bump) at +14ms -> immediate refresh.
        let (inv_track, uni2) = sample_kawarp_keys([2560, 1440], 100, 0.05, 2, 2.014);
        assert_eq!(
            throttle.decide(base + Duration::from_millis(14), true, inv_track, uni2),
            CacheDecision::Refresh { invalidated: true },
            "artwork/track upload must invalidate Kawarp cache immediately"
        );

        // 2c. Light/Dark or Preset switch (visual_sig / clear_rgba) at +21ms -> immediate refresh.
        let (inv_theme, uni3) = sample_kawarp_keys([2560, 1440], 202, 0.95, 2, 2.021);
        assert_eq!(
            throttle.decide(base + Duration::from_millis(21), true, inv_theme, uni3),
            CacheDecision::Refresh { invalidated: true },
            "theme/light-dark/preset switch must invalidate Kawarp cache immediately"
        );

        // 3. Static backdrop (identical uniforms) reuses cache even after >27ms or outside scroll.
        assert_eq!(
            throttle.decide(base + Duration::from_millis(60), false, inv_theme, uni3),
            CacheDecision::Reuse,
            "identical static Kawarp uniforms must reuse cached texture without redundant pass"
        );

        // 4. Stopping scroll (`scroll_pacing = false`) with advanced time refreshes immediately (zero stale frame).
        let (_, uni4) = sample_kawarp_keys([2560, 1440], 202, 0.95, 2, 2.028);
        assert_eq!(
            throttle.decide(base + Duration::from_millis(25), true, inv_theme, uni4),
            CacheDecision::Reuse
        );
        assert_eq!(
            throttle.decide(base + Duration::from_millis(30), false, inv_theme, uni4),
            CacheDecision::Refresh { invalidated: false },
            "scroll settle frame must refresh updated Kawarp uniforms immediately"
        );
    }

    #[test]
    fn dual_kawase_blur_throttle_caps_144hz_scroll_invalidates_immediately_and_matches_uvs() {
        let mut throttle = KawaseBlurThrottle::default();
        let mut slots: Vec<GlassCacheMeta> = Vec::new();
        let t0 = Instant::now();
        let tick_144hz = Duration::from_micros(6_944);
        let clear_dark = [0.05_f32.to_bits(); 4];

        let sidebar_key = GlassCacheKey {
            screen_px: [1920, 1080],
            vp: [0, 0, 72, 996],
            region0: [0, 0, 88, 540],
            n: 4,
            offset_bits: 1.5_f32.to_bits(),
            contained: false,
        };
        let bar_key = GlassCacheKey {
            screen_px: [1920, 1080],
            vp: [16, 982, 1888, 90],
            region0: [0, 455, 960, 540],
            n: 4,
            offset_bits: (16.0_f32 / 12.0).to_bits(),
            contained: false,
        };

        // 1. Simulate 144 frames of 144 Hz scrolling with two concurrent glass panels.
        let mut pyramid_runs_per_panel = 0_usize;
        for frame in 0..144_u32 {
            let now = t0 + tick_144hz * frame;
            throttle.begin_frame(true, 77, clear_dark, false, &mut slots);
            let mut frame_refreshed = false;
            for key in [sidebar_key, bar_key] {
                if throttle.find_reusable_slot(now, true, key, &mut slots).is_none() {
                    frame_refreshed = true;
                    if let Some(existing) = slots.iter_mut().find(|s| !s.used_this_frame && s.key == key) {
                        existing.rendered_at = now;
                        existing.used_this_frame = true;
                    } else {
                        slots.push(GlassCacheMeta {
                            key,
                            rendered_at: now,
                            used_this_frame: true,
                        });
                    }
                }
            }
            slots.retain(|s| s.used_this_frame);
            if frame_refreshed {
                pyramid_runs_per_panel += 1;
            }
            if (1..=3).contains(&frame) {
                assert!(
                    !frame_refreshed,
                    "intermediate 144 Hz scroll tick {frame} must reuse cached Dual-Kawase blur"
                );
            }
        }
        assert!(
            (35..=48).contains(&pyramid_runs_per_panel),
            "expected ~36-48 Dual-Kawase blur refreshes across 144 scroll frames, got {pyramid_runs_per_panel}"
        );
        assert_eq!(slots.len(), 2, "two distinct glass panels keep two isolated slots");

        // 2. Theme / track / Kawarp invalidation mid-scroll clears cached blur slots immediately.
        let t_mid = t0 + tick_144hz * 144 + Duration::from_millis(5);
        throttle.begin_frame(true, 78, clear_dark, false, &mut slots);
        assert!(
            slots.is_empty(),
            "visual_sig change (track/preset/theme switch) must invalidate glass blur cache immediately"
        );

        // Repopulate and test Kawarp backdrop invalidation + scroll stop cleanup.
        slots.push(GlassCacheMeta {
            key: bar_key,
            rendered_at: t_mid,
            used_this_frame: true,
        });
        throttle.begin_frame(true, 78, clear_dark, true, &mut slots);
        assert!(slots.is_empty(), "Kawarp invalidation must clear glass blur cache");

        slots.push(GlassCacheMeta {
            key: bar_key,
            rendered_at: t_mid,
            used_this_frame: true,
        });
        throttle.begin_frame(false, 78, clear_dark, false, &mut slots);
        assert!(
            slots.is_empty(),
            "leaving PaceMode::Scroll must drop transient glass cache slots for crisp settle + 0 idle VRAM"
        );

        // 3. Sub-texel UV & odd-swapchain clamp parity between pyramid level[0] and cached sub-rect slot.
        for (sw, sh, contained) in [(1920_u32, 1080_u32, false), (1161, 741, true)] {
            let plan = compute_kawase_plan(
                egui::Rect::from_min_max(egui::pos2(16.0, 640.0), egui::pos2(1140.0, 730.0)),
                full_scissor(sw as i32, sh as i32),
                18.0,
                1.0,
                1.0,
                [sw, sh],
                contained,
            )
            .expect("valid plan");
            let reg = clamped_level0_region(&plan, sw, sh).expect("non-empty level0 region");
            let (lw, lh) = pyramid_level_dims(sw, sh, 0);
            assert!(reg[2] <= lw as i32 && reg[3] <= lh as i32);

            if reg[2] == plan.level_region(0).2 && reg[3] == plan.level_region(0).3 {
                let (w0, h0) = KawasePlan::tex_size(sw as i32, sh as i32, 0);
                let pyr_src = [
                    plan.vp_left as f32 * 0.5 / w0,
                    plan.vp_top as f32 * 0.5 / h0,
                    (plan.vp_left + plan.vp_w) as f32 * 0.5 / w0,
                    (plan.vp_top + plan.vp_h) as f32 * 0.5 / h0,
                ];
                let pyr_lim = plan.u_lim(sw as i32, sh as i32, 0, contained);
                let (slot_src, slot_lim) =
                    slot_uv_src_and_lim(&plan, sw as i32, sh as i32, reg, contained);
                let rw = (reg[2] - reg[0]) as f32;
                let rh = (reg[3] - reg[1]) as f32;
                assert!(((slot_src[0] * rw + reg[0] as f32) - pyr_src[0] * w0).abs() < 1e-4);
                assert!(((slot_src[1] * rh + reg[1] as f32) - pyr_src[1] * h0).abs() < 1e-4);
                assert!(((slot_src[2] * rw + reg[0] as f32) - pyr_src[2] * w0).abs() < 1e-4);
                assert!(((slot_src[3] * rh + reg[1] as f32) - pyr_src[3] * h0).abs() < 1e-4);
                assert!(((slot_lim[0] * rw + reg[0] as f32) - pyr_lim[0] * w0).abs() < 1e-4);
                assert!(((slot_lim[1] * rh + reg[1] as f32) - pyr_lim[1] * h0).abs() < 1e-4);
                assert!(((slot_lim[2] * rw + reg[0] as f32) - pyr_lim[2] * w0).abs() < 1e-4);
                assert!(((slot_lim[3] * rh + reg[1] as f32) - pyr_lim[3] * h0).abs() < 1e-4);
            }
        }
    }
}
